//! `flashlight.exe`: the Desktop Flashlight controller.
//!
//! A GUI-subsystem program: started from Explorer or at logon it runs in the notification area without a console
//! window. Started from a terminal, it attaches to that terminal for `--help`, `inspect` and log output.

#![windows_subsystem = "windows"]

mod app;
mod autostart;
mod config_file;
mod console;
mod guard;
mod injector;
mod inspect;
mod tray;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use simplelog::{ColorChoice, CombinedLogger, LevelFilter, SharedLogger, TermLogger, TerminalMode, WriteLogger};

/// Desktop Flashlight: shows desktop icons only near the mouse cursor.
///
/// Without a command it runs in the notification area until you choose Exit from its menu.
#[derive(Parser)]
#[command(name = "flashlight", version)]
struct Cli {
    /// Settings file [default: %APPDATA%\DesktopFlashlight\config.toml, created on first start]
    #[arg(long, value_name = "PATH")]
    config: Option<PathBuf>,
    /// Debug logging
    #[arg(short, long, global = true)]
    verbose: bool,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Print the desktop window tree and every icon's rect; changes nothing
    Inspect,
}

/// Logs to the terminal (when started from one) and, for the tray app, to `%LOCALAPPDATA%\DesktopFlashlight\controller.log`.
fn init_logging(verbose: bool, console: bool, to_file: bool) {
    let level = if verbose { LevelFilter::Debug } else { LevelFilter::Info };
    let mut loggers: Vec<Box<dyn SharedLogger>> = Vec::new();
    if console {
        loggers.push(TermLogger::new(
            level,
            simplelog::Config::default(),
            TerminalMode::Stderr,
            ColorChoice::Auto,
        ));
    }
    if to_file
        && let Some(dir) = flashlight_win::log::data_dir()
        && std::fs::create_dir_all(&dir).is_ok()
        && let Ok(file) = std::fs::File::create(dir.join("controller.log"))
    {
        loggers.push(WriteLogger::new(level, simplelog::Config::default(), file));
    }
    let _ = CombinedLogger::init(loggers);
}

fn main() -> ExitCode {
    let console = console::attach_parent();
    let cli = Cli::parse();
    let tray_mode = cli.command.is_none();

    // Before logging starts, so a second launch cannot truncate the running instance's log.
    let _instance = if tray_mode {
        match app::single_instance() {
            Ok(Some(lock)) => Some(lock),
            Ok(None) => {
                app::message_box(
                    "Desktop Flashlight is already running. Look for its icon in the notification area.",
                    false,
                );
                return ExitCode::SUCCESS;
            }
            Err(e) => {
                app::message_box(&format!("Desktop Flashlight could not start.\n\n{e:#}"), true);
                return ExitCode::FAILURE;
            }
        }
    } else {
        None
    };
    init_logging(cli.verbose, console, tray_mode);

    let result = match cli.command {
        Some(Command::Inspect) => inspect::run(),
        None => app::run(cli.config, console),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            log::error!("{e:#}");
            if tray_mode {
                app::message_box(&format!("Desktop Flashlight could not start.\n\n{e:#}"), true);
            }
            ExitCode::FAILURE
        }
    }
}
