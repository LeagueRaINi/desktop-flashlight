//! The tray application: a hidden top-level window, the tray icon, settings hot reload, the global hotkey,
//! re-attach after Explorer restarts and the crash-loop guard.
//!
//! Everything runs on the main thread's message loop. Other threads (file watcher, console Ctrl+C) only post
//! messages to the hidden window.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result};
use flashlight_core::{Config, SharedConfig};
use flashlight_win::finder::find_desktop;
use flashlight_win::shared_config::SharedConfigWriter;
use flashlight_win::wide::{hwnd_hex, to_wide};
use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use log::{debug, error, info, warn};
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Shell::{NIN_BALLOONUSERCLICK, NIN_SELECT, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, KillTimer, MB_ICONERROR, MB_ICONINFORMATION, MB_OK,
    MSG, MessageBoxW, PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SW_SHOWNORMAL, SetTimer,
    TranslateMessage, WINDOW_STYLE, WM_APP, WM_CLOSE, WM_CONTEXTMENU, WM_DESTROY, WM_ENDSESSION, WM_TIMER, WNDCLASSW,
    WS_EX_TOOLWINDOW,
};
use windows::core::{Owned, PCWSTR, w};

use crate::autostart;
use crate::config_file::{self, FileConfig};
use crate::guard::CrashLoopGuard;
use crate::injector::{self, AttachTimeout, Injection};
use crate::tray::{self, MenuItem, Tray};

const WM_TRAY: u32 = WM_APP + 1;
const WM_CONFIG_CHANGED: u32 = WM_APP + 2;
const WM_HOTKEY_TOGGLE: u32 = WM_APP + 3;
/// `NIN_KEYSELECT` (`NIN_SELECT | NINF_KEY`): the tray icon was activated with the keyboard.
const NIN_KEYSELECT: u32 = NIN_SELECT | 1;

const TIMER_HEALTH: usize = 1;
const TIMER_RELOAD: usize = 2;
const TIMER_ATTACH_RETRY: usize = 3;
const HEALTH_MS: u32 = 5000;
/// Editors save in several steps; wait for the burst to settle before re-reading.
const RELOAD_DEBOUNCE_MS: u32 = 300;
/// After Explorer restarts, the desktop ListView appears a little after the taskbar.
const ATTACH_RETRY_MS: u32 = 500;
const ATTACH_RETRIES: u32 = 20;
/// Attach timeouts in a row that are retried quietly before giving up with a notification.
const MAX_ATTACH_TIMEOUTS: u32 = 3;

const MENU_ENABLED: u32 = 1;
const MENU_SETTINGS: u32 = 2;
const MENU_LOGS: u32 = 3;
const MENU_AUTOSTART: u32 = 4;
const MENU_EXIT: u32 = 5;

const TITLE: &str = "Desktop Flashlight";
const CLASS_NAME: PCWSTR = w!("DesktopFlashlight.Controller");

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

enum Attach {
    Attached,
    /// The desktop is not there (yet); try again later.
    NotReady,
    /// Attaching failed; don't retry until something changes.
    Failed,
}

/// What the window procedure does after the app handled a message.
enum Outcome {
    Handled,
    Default,
    /// Show the tray menu. Done outside the app borrow, because the menu runs a nested message loop.
    Menu {
        enabled: bool,
        autostart: bool,
    },
}

struct App {
    hwnd: HWND,
    taskbar_created: u32,
    config_path: PathBuf,
    file: FileConfig,
    /// The effective on/off state (config, tray, hotkey or the crash-loop guard).
    enabled: bool,
    shared: SharedConfigWriter,
    dll: PathBuf,
    injection: Option<Injection>,
    tray: Tray,
    hotkeys: Option<GlobalHotKeyManager>,
    hotkey: Option<HotKey>,
    _watcher: Option<RecommendedWatcher>,
    guard: CrashLoopGuard,
    attach_retries_left: u32,
    /// The last attach failed; no automatic retries until Explorer restarts or the user toggles.
    attach_blocked: bool,
    /// Consecutive attach timeouts; a few are retried quietly (Explorer busy at logon or after a restart).
    attach_timeouts: u32,
    /// False while the notification area refused the icon (common right at logon); retried by the health check.
    tray_added: bool,
}

/// Runs the tray app until Exit. The caller holds the single-instance lock (see [`single_instance`]).
pub fn run(config_path: Option<PathBuf>, console: bool) -> Result<()> {
    let config_path = match config_path {
        Some(p) => p,
        None => config_file::default_path()?,
    };
    let file = config_file::load_or_create(&config_path)?;
    let dll = injector::prepare_dll()?;
    let shared = SharedConfigWriter::create().context("creating the shared config mapping")?;
    let hwnd = create_window()?;
    if console {
        crate::console::close_on_ctrl_c(hwnd);
    }

    let app = App::new(hwnd, config_path, file, shared, dll);
    APP.with(|cell| *cell.borrow_mut() = Some(app));
    with_app(App::start);

    let mut msg = MSG::default();
    // SAFETY: standard message loop.
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
        // SAFETY: `msg` was filled by GetMessageW.
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}

impl App {
    fn new(hwnd: HWND, config_path: PathBuf, file: FileConfig, shared: SharedConfigWriter, dll: PathBuf) -> Self {
        // SAFETY: static name.
        let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
        let hotkeys = GlobalHotKeyManager::new()
            .inspect_err(|e| warn!("global hotkeys unavailable: {e}"))
            .ok();
        let raw = hwnd.0 as isize;
        GlobalHotKeyEvent::set_event_handler(Some(move |e: GlobalHotKeyEvent| {
            if e.state() == HotKeyState::Pressed {
                post(raw, WM_HOTKEY_TOGGLE);
            }
        }));
        let watcher = watch_config(raw, &config_path);
        Self {
            hwnd,
            taskbar_created,
            enabled: file.enabled,
            config_path,
            file,
            shared,
            dll,
            injection: None,
            tray: Tray::new(hwnd, WM_TRAY),
            hotkeys,
            hotkey: None,
            _watcher: watcher,
            guard: CrashLoopGuard::default(),
            attach_retries_left: 0,
            attach_blocked: false,
            attach_timeouts: 0,
            tray_added: false,
        }
    }

    fn start(&mut self) {
        self.update_tip();
        self.tray_added = self.tray.add();
        if !self.tray_added {
            warn!("adding the tray icon failed; retrying every {} s", HEALTH_MS / 1000);
        }
        let hotkey = self.file.hotkey.clone();
        self.register_hotkey(&hotkey);
        // SAFETY: our own window; periodic timer.
        unsafe { SetTimer(Some(self.hwnd), TIMER_HEALTH, HEALTH_MS, None) };
        if self.should_attach() {
            self.start_attach_retries();
        }
        info!("Running; config {}", self.config_path.display());
    }

    fn handle(&mut self, msg: u32, wp: WPARAM, lp: LPARAM) -> Outcome {
        match msg {
            m if m == self.taskbar_created && m != 0 => self.on_taskbar_created(),
            WM_TRAY => match (lp.0 & 0xFFFF) as u32 {
                WM_CONTEXTMENU | NIN_SELECT | NIN_KEYSELECT => {
                    return Outcome::Menu {
                        enabled: self.enabled,
                        autostart: autostart::is_enabled(),
                    };
                }
                NIN_BALLOONUSERCLICK => open_logs(),
                _ => {}
            },
            WM_CONFIG_CHANGED => {
                // SAFETY: our own window; restarting the timer debounces bursts of change events.
                unsafe { SetTimer(Some(self.hwnd), TIMER_RELOAD, RELOAD_DEBOUNCE_MS, None) };
            }
            WM_HOTKEY_TOGGLE => self.set_enabled(!self.enabled),
            WM_TIMER => match wp.0 {
                TIMER_HEALTH => self.health_check(),
                TIMER_RELOAD => {
                    self.kill_timer(TIMER_RELOAD);
                    self.reload();
                }
                TIMER_ATTACH_RETRY => self.attach_retry(),
                _ => return Outcome::Default,
            },
            // Logoff or shutdown: give the icons back before the process is ended.
            WM_ENDSESSION if wp.0 != 0 => {
                self.injection = None;
                self.tray.remove();
            }
            _ => return Outcome::Default,
        }
        Outcome::Handled
    }

    fn on_menu(&mut self, id: u32) {
        match id {
            MENU_ENABLED => self.set_enabled(!self.enabled),
            MENU_SETTINGS => open_file(&self.config_path),
            MENU_LOGS => open_logs(),
            MENU_AUTOSTART => {
                let on = !autostart::is_enabled();
                match autostart::set(on) {
                    Ok(()) => info!("Start with Windows: {on}"),
                    Err(e) => {
                        error!("{e:#}");
                        self.tray.notify(TITLE, &format!("Could not change autostart: {e:#}"));
                    }
                }
            }
            // WM_CLOSE → DestroyWindow → WM_DESTROY, which detaches outside any borrow of the app.
            MENU_EXIT => post(self.hwnd.0 as isize, WM_CLOSE),
            _ => {}
        }
    }

    // ---- attach / detach ----------------------------------------------------------------------------------

    fn should_attach(&self) -> bool {
        self.enabled && !self.guard.is_tripped() && !self.attach_blocked && self.injection.is_none()
    }

    fn try_attach(&mut self) -> Attach {
        let desktop = match find_desktop() {
            Ok(d) => d,
            Err(e) => {
                debug!("{e}");
                return Attach::NotReady;
            }
        };
        let lv = desktop.listview;
        injector::detach_previous(lv);
        self.shared.write(&self.shared_config());
        // Count every attempt, not only successful ones: a crash during attach must reach the crash-loop guard.
        self.guard.injected(Instant::now());
        match injector::inject(lv, &self.dll) {
            Ok(injection) => {
                self.injection = Some(injection);
                self.attach_timeouts = 0;
                info!("Attached to desktop ListView {}", hwnd_hex(lv));
                Attach::Attached
            }
            Err(e) if e.is::<AttachTimeout>() && self.attach_timeouts + 1 < MAX_ATTACH_TIMEOUTS => {
                self.attach_timeouts += 1;
                warn!("{e:#}; retrying");
                Attach::NotReady
            }
            Err(e) => {
                error!("Attach failed: {e:#}");
                self.attach_blocked = true;
                self.attach_timeouts = 0;
                self.tray.notify(
                    TITLE,
                    &format!("Could not attach to the desktop; icons stay visible. {e:#}"),
                );
                Attach::Failed
            }
        }
    }

    fn start_attach_retries(&mut self) {
        self.attach_retries_left = ATTACH_RETRIES;
        // SAFETY: our own window; the first attempt runs on the first tick.
        unsafe { SetTimer(Some(self.hwnd), TIMER_ATTACH_RETRY, ATTACH_RETRY_MS, None) };
    }

    fn attach_retry(&mut self) {
        if !self.should_attach() {
            self.kill_timer(TIMER_ATTACH_RETRY);
            return;
        }
        match self.try_attach() {
            Attach::NotReady if self.attach_retries_left > 1 => self.attach_retries_left -= 1,
            Attach::NotReady => {
                // The 5 s health check keeps trying.
                warn!("Desktop not found yet; will keep checking every {} s", HEALTH_MS / 1000);
                self.kill_timer(TIMER_ATTACH_RETRY);
            }
            Attach::Attached | Attach::Failed => self.kill_timer(TIMER_ATTACH_RETRY),
        }
    }

    fn health_check(&mut self) {
        if !self.tray_added {
            self.tray_added = self.tray.add();
        }
        match &self.injection {
            Some(inj) if !inj.window_exists() => {
                info!("Desktop ListView is gone; Explorer restarted");
                self.explorer_restarted();
            }
            Some(inj) if !inj.is_attached() => {
                warn!("The flashlight in Explorer detached itself; attaching again");
                self.injection = None;
                if let Attach::NotReady = self.try_attach() {
                    self.start_attach_retries();
                }
            }
            Some(_) => {}
            None if self.should_attach() => {
                if let Attach::NotReady = self.try_attach() {
                    debug!("Desktop not found; next check in {} s", HEALTH_MS / 1000);
                }
            }
            None => {}
        }
    }

    fn on_taskbar_created(&mut self) {
        self.tray_added = self.tray.add();
        match &self.injection {
            // The taskbar was recreated but our desktop survived (for example, a display change).
            Some(inj) if inj.window_exists() && inj.is_attached() => {}
            // Also when not attached: an attach attempt may have crashed Explorer before it reported success.
            _ => self.explorer_restarted(),
        }
    }

    fn explorer_restarted(&mut self) {
        // The hook and subclasses died with the old Explorer; dropping only releases our side.
        self.injection = None;
        if self.guard.explorer_restarted(Instant::now()) {
            self.enabled = false;
            self.update_tip();
            let log = flashlight_win::log::hook_log_path()
                .map(|p| p.display().to_string())
                .unwrap_or_default();
            error!("Explorer restarted 3 times shortly after attaching; turning off. See {log}");
            self.tray.notify(
                TITLE,
                &format!(
                    "Explorer restarted 3 times right after Desktop Flashlight attached, so it turned itself off. \
                     Click to open the logs ({log}). Re-enable from the tray menu."
                ),
            );
            return;
        }
        self.attach_blocked = false;
        self.attach_timeouts = 0;
        if self.should_attach() {
            self.start_attach_retries();
        }
    }

    fn set_enabled(&mut self, on: bool) {
        self.enabled = on;
        if on {
            self.guard.reset();
            self.attach_blocked = false;
            self.attach_timeouts = 0;
            if self.should_attach() && matches!(self.try_attach(), Attach::NotReady) {
                self.start_attach_retries();
            }
        } else {
            self.injection = None;
        }
        info!("Enabled: {on}");
        self.update_tip();
    }

    // ---- settings -----------------------------------------------------------------------------------------

    fn reload(&mut self) {
        let parsed = std::fs::read_to_string(&self.config_path)
            .context("reading the settings")
            .and_then(|text| FileConfig::parse(&text));
        let new = match parsed {
            Ok(c) => c,
            Err(e) => {
                warn!("Settings not applied: {e:#}");
                self.tray.notify(
                    TITLE,
                    &format!("config.toml has an error; keeping the previous settings. {e:#}"),
                );
                return;
            }
        };
        if new == self.file {
            return;
        }
        if new.hotkey != self.file.hotkey {
            self.register_hotkey(&new.hotkey);
        }
        let enabled_changed = new.enabled != self.file.enabled;
        self.file = new;
        info!("Settings reloaded");
        if enabled_changed {
            self.set_enabled(self.file.enabled);
        }
        // Push the other settings too; also right after a fresh attach this is harmless.
        if let Some(inj) = &self.injection {
            self.shared.write(&self.shared_config());
            inj.reload();
        }
    }

    fn register_hotkey(&mut self, text: &str) {
        let Some(manager) = &self.hotkeys else { return };
        if let Some(old) = self.hotkey.take() {
            let _ = manager.unregister(old);
        }
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        let result = text
            .parse::<HotKey>()
            .map_err(|e| format!("\"{text}\" is not a valid hotkey: {e}"))
            .and_then(|hk| {
                manager
                    .register(hk)
                    .map(|()| hk)
                    .map_err(|e| format!("hotkey \"{text}\" is unavailable (used by another program?): {e}"))
            });
        match result {
            Ok(hk) => {
                info!("Hotkey: {text}");
                self.hotkey = Some(hk);
            }
            Err(msg) => {
                warn!("{msg}");
                self.tray.notify(TITLE, &msg);
            }
        }
    }

    /// The settings for the hook. `enabled` is the runtime state (tray, hotkey, guard), not the file's value: the
    /// flashlight only attaches while enabled, so an attached hook must never be told it is disabled.
    fn shared_config(&self) -> SharedConfig {
        let config = Config {
            enabled: self.enabled,
            ..self.file.core()
        };
        SharedConfig::new(&config, std::process::id())
    }

    // ---- helpers ------------------------------------------------------------------------------------------

    fn update_tip(&mut self) {
        let tip = if self.enabled {
            TITLE.to_owned()
        } else {
            format!("{TITLE} (off)")
        };
        self.tray.set_tip(&tip);
    }

    fn kill_timer(&self, id: usize) {
        // SAFETY: our own window and timer.
        let _ = unsafe { KillTimer(Some(self.hwnd), id) };
    }

    /// Exit: give the icons back and remove the tray icon.
    fn shutdown(mut self) {
        self.injection = None;
        self.tray.remove();
        if let (Some(manager), Some(hk)) = (&self.hotkeys, self.hotkey.take()) {
            let _ = manager.unregister(hk);
        }
        info!("Exited");
        crate::console::shutdown_complete();
    }
}

/// Runs `f` on the app unless it is missing or already borrowed (a re-entrant message).
fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|cell| cell.try_borrow_mut().ok()?.as_mut().map(f))
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_DESTROY {
        if let Some(app) = APP.with(|cell| cell.try_borrow_mut().ok().and_then(|mut a| a.take())) {
            app.shutdown();
        }
        // SAFETY: no preconditions.
        unsafe { PostQuitMessage(0) };
        return LRESULT(0);
    }
    match with_app(|app| app.handle(msg, wp, lp)) {
        Some(Outcome::Handled) => LRESULT(0),
        Some(Outcome::Menu { enabled, autostart }) => {
            let items = [
                MenuItem::Item {
                    id: MENU_ENABLED,
                    text: "Enabled",
                    checked: enabled,
                },
                MenuItem::Item {
                    id: MENU_SETTINGS,
                    text: "Open settings",
                    checked: false,
                },
                MenuItem::Item {
                    id: MENU_LOGS,
                    text: "Open log folder",
                    checked: false,
                },
                MenuItem::Separator,
                MenuItem::Item {
                    id: MENU_AUTOSTART,
                    text: "Start with Windows",
                    checked: autostart,
                },
                MenuItem::Separator,
                MenuItem::Item {
                    id: MENU_EXIT,
                    text: "Exit",
                    checked: false,
                },
            ];
            if let Some(id) = tray::show_menu(hwnd, &items) {
                with_app(|app| app.on_menu(id));
            }
            LRESULT(0)
        }
        // SAFETY: default handling with our own arguments.
        Some(Outcome::Default) | None => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

fn create_window() -> Result<HWND> {
    // SAFETY: standard class registration and hidden top-level window creation. The window must be top-level (not
    // message-only) to receive the TaskbarCreated broadcast.
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            lpszClassName: CLASS_NAME,
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return Err(windows::core::Error::from_thread()).context("RegisterClassW");
        }
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            CLASS_NAME,
            w!("Desktop Flashlight"),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        )
        .context("CreateWindowExW")
    }
}

/// Holds the single-instance mutex, or `None` if another instance owns it.
pub fn single_instance() -> Result<Option<Owned<HANDLE>>> {
    // SAFETY: named mutex in the session namespace; the handle is owned below.
    unsafe {
        let handle = CreateMutexW(None, false, w!("Local\\DesktopFlashlight.Controller.v1")).context("CreateMutexW")?;
        let already_running = GetLastError() == ERROR_ALREADY_EXISTS;
        let handle = Owned::new(handle);
        Ok((!already_running).then_some(handle))
    }
}

/// Watches the settings file's folder (editors often replace the file) and posts WM_CONFIG_CHANGED.
fn watch_config(hwnd: isize, path: &Path) -> Option<RecommendedWatcher> {
    let dir = path.parent()?;
    let name = path.file_name()?.to_owned();
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        if let Ok(event) = event
            && event.paths.iter().any(|p| p.file_name() == Some(name.as_os_str()))
        {
            post(hwnd, WM_CONFIG_CHANGED);
        }
    })
    .inspect_err(|e| warn!("settings hot reload unavailable: {e}"))
    .ok()?;
    watcher
        .watch(dir, RecursiveMode::NonRecursive)
        .inspect_err(|e| warn!("settings hot reload unavailable: {e}"))
        .ok()?;
    Some(watcher)
}

/// Posts a parameterless message to the app window from any thread.
fn post(hwnd: isize, msg: u32) {
    // SAFETY: posting to a window handle; harmless if the window is already gone.
    let _ = unsafe { PostMessageW(Some(HWND(hwnd as *mut _)), msg, WPARAM(0), LPARAM(0)) };
}

/// Opens a file or folder with its default handler; files fall back to Notepad if no handler is registered.
fn open_file(path: &Path) {
    let target = to_wide(&path.to_string_lossy());
    // SAFETY: NUL-terminated strings that outlive the calls.
    unsafe {
        let r = ShellExecuteW(None, w!("open"), PCWSTR(target.as_ptr()), None, None, SW_SHOWNORMAL);
        if r.0 as isize <= 32 && path.is_file() {
            ShellExecuteW(
                None,
                w!("open"),
                w!("notepad.exe"),
                PCWSTR(target.as_ptr()),
                None,
                SW_SHOWNORMAL,
            );
        }
    }
}

fn open_logs() {
    if let Some(dir) = flashlight_win::log::data_dir() {
        open_file(&dir);
    }
}

/// Shows a message box; used for startup errors, when there may be no console.
pub fn message_box(text: &str, is_error: bool) {
    let text = to_wide(text);
    let title = to_wide(TITLE);
    let style = MB_OK | if is_error { MB_ICONERROR } else { MB_ICONINFORMATION };
    // SAFETY: NUL-terminated strings that outlive the call.
    unsafe { MessageBoxW(None, PCWSTR(text.as_ptr()), PCWSTR(title.as_ptr()), style) };
}
