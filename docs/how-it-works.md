# How it works

[← Back to README](../README.md)

Two processes cooperate. `flashlight.exe` is a small tray app; `flashlight_hook.dll` runs inside Explorer on the
desktop's UI thread and decides, icon by icon, whether and how Explorer draws it. Nothing is drawn on top of the
desktop, so clicks, drag and drop and live wallpapers work unchanged.

```mermaid
flowchart LR
    subgraph C[flashlight.exe]
        cfg[config.toml] --> ctl[controller]
    end
    subgraph E[explorer.exe, desktop UI thread]
        hook[flashlight_hook.dll] --> lv[desktop ListView]
        hook --> dv[SHELLDLL_DefView]
    end
    ctl -- "shared memory: settings" --> hook
    ctl -- "ATTACH / DETACH / RELOAD messages" --> lv
    ctl -- "SetWindowsHookEx (one thread)" --> hook
```

## Finding the desktop

The desktop icons are a `SysListView32` named `FolderView` inside a `SHELLDLL_DefView`. Where that DefView lives
differs between Windows builds, so the finder tries each known layout in order and checks class names at every step:

1. directly under `Progman`;
2. under a top-level `WorkerW`;
3. under a `WorkerW` child of `Progman` (Windows 11 24H2 and later).

If none matches, it fails with the name of the step instead of guessing. `flashlight inspect` shows which layout
was found.

## Getting into Explorer

When the flashlight is enabled, `flashlight.exe`:

1. copies the DLL to `%LOCALAPPDATA%\DesktopFlashlight\bin\flashlight_hook-<first 12 hex of SHA-256>.dll`;
2. sends DETACH to the ListView, in case an earlier run left a flashlight attached;
3. writes the settings and its own process ID to the named shared memory `Local\DesktopFlashlight.Config.v1`;
4. installs a `WH_GETMESSAGE` hook on **only the desktop ListView's thread** (`SetWindowsHookExW`), which makes
   Windows load the DLL into Explorer;
5. posts the registered ATTACH message to the ListView and waits until the ListView carries the
   `DesktopFlashlight.Attached` window property.

When the hook procedure sees ATTACH, the DLL checks the window classes, pins itself in memory, reads the settings,
opens the controller process for a liveness watchdog and subclasses the ListView and its parent
(`SetWindowSubclass`). It uses documented APIs only: no remote threads, no code patching.

Three registered window messages make up the protocol: `DesktopFlashlight.Attach.v1`, `.Detach.v1` and
`.Reload.v1`.

## Deciding what is drawn

The ListView asks its parent how to draw each icon (`NM_CUSTOMDRAW`). The DLL answers per icon:

| Icon alpha | Answer |
| --- | --- |
| 0 (hidden) | `CDRF_SKIPDEFAULT`: Explorer does not draw it; the wallpaper shows |
| 255 (lit) | Explorer draws it normally |
| in between (fading) | Explorer draws it, then the DLL blends the background back over it (below) |

An icon's target alpha is 255 when its bounds lie within `radius` of the cursor (and the mouse has not been idle
for `hide_after_idle_ms`), or when it is forced visible: selected, being renamed, or any icon during a drag.
Otherwise it is `idle_opacity`. Explorer's own drawing is always called for icons that are drawn, so its own
effects (selection highlight, cut items, hover) keep working.

## Fading

The ListView has no per-icon opacity, so the DLL fakes it:

1. Before Explorer draws a fading icon, the wallpaper behind it is already in the drawing surface; the DLL copies
   that rectangle (plus a 4 px margin for label shadows) into a cached memory bitmap.
2. Explorer draws the icon.
3. The DLL blends the saved background back over it with opacity `255 − alpha`, giving
   `icon × alpha + background × (1 − alpha)`.

Each icon has a current and a target alpha. A timer steps all fades by the real elapsed time at `fade_fps`
(60 per second by default) and repaints only icons whose visible alpha changed.

## Timing and CPU use

All work is driven by events on Explorer's desktop thread; there is no polling:

| Situation | Work |
| --- | --- |
| Mouse over another window or a game | None; the desktop receives no mouse messages |
| Mouse still on the desktop, no fade running | None; the animation timer is stopped |
| Mouse moving over the desktop | At most one recomputation per frame, however fast the mouse reports |
| Icons fading | Explorer repaints the fading icons at `fade_fps` |
| Always (inside Explorer) | A 2-second check that `flashlight.exe` is still running, and one number comparison per message the desktop thread receives |
| Always (tray app) | A 5-second check that the desktop is still attached; otherwise idle in its message loop |

Measured in the playground (40 icons): one recomputation costs about 70 µs, because each ListView query costs
about 1.4 µs of message dispatch. Capped at one per frame, that is under half a percent of one CPU core while
moving, regardless of the mouse's polling rate. On a real desktop, moving the mouse quickly back and forth over the
icons cost Explorer about 5 % CPU with the flashlight and about 4.3 % without it: most of that is Explorer's own
hover highlighting.

## Stopping

DETACH (sent by the controller on exit, or triggered by the watchdog when the controller dies) kills the timers,
removes both subclasses and the property, and repaints every icon. The DLL then stays loaded but inert until
Explorer restarts; see [Safety and recovery](safety-and-recovery.md) for why.

## The tray app

`flashlight.exe` is a GUI-subsystem program with a hidden top-level window and a message loop; everything runs on
its main thread.

- **Tray icon:** `Shell_NotifyIconW`, with the app icon embedded in the executable. Notifications use the same icon.
- **Settings hot reload:** a file watcher (`notify`) watches the settings folder and posts a message to the window;
  after a 300 ms pause in changes, the file is parsed. Valid settings go to the shared memory and the DLL gets
  RELOAD; an invalid file is reported and ignored.
- **Hotkey:** registered with `global-hotkey` on the same thread; a press toggles Enabled.
- **Enabled / disabled:** enabling attaches; disabling detaches and unhooks completely, so nothing of the tool runs
  inside Explorer while off.
- **Explorer restarts:** the window receives the `TaskbarCreated` broadcast when the taskbar comes back. If the old
  desktop is gone, the tray icon is re-added and attaching is retried every 500 ms until the new desktop appears.
  A 5-second health check catches the case where the broadcast is missed.
- **Crash-loop guard:** if Explorer restarts within 30 s of an attach three times in a row, the app stops attaching,
  shows a notification pointing to the logs, and waits until you re-enable it.
- **Single instance:** a named mutex `Local\DesktopFlashlight.Controller.v1`.
- **Autostart:** an opt-in value under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
