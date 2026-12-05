# Usage

[← Back to README](../README.md)

## Starting

```
flashlight [--config PATH] [-v]
```

Double-click `flashlight.exe` or run it from a terminal. It runs in the notification area, without a window, until
you choose **Exit**. Only one instance runs at a time; starting a second one shows a message and exits.

- On first start it writes a commented default config to `%APPDATA%\DesktopFlashlight\config.toml`.
- `--config PATH` uses another settings file.
- Started from a terminal, it also prints its log there (`-v` for debug output). The terminal prompt returns at
  once; Ctrl+C in that terminal exits the app cleanly.

## Tray menu

Right-click (or left-click) the tray icon:

| Item | Effect |
| --- | --- |
| **Enabled** | Turns the flashlight on or off. Off fully detaches from Explorer: every icon is drawn normally and nothing of the tool runs inside Explorer. |
| **Open settings** | Opens `config.toml` in your default editor (Notepad if `.toml` has no editor). Saved changes apply immediately. |
| **Open log folder** | Opens `%LOCALAPPDATA%\DesktopFlashlight`. |
| **Start with Windows** | Adds or removes the autostart entry for your user account. |
| **Exit** | Gives every icon back and quits. |

The tooltip shows "(off)" while disabled. **Ctrl+Alt+F** (configurable) toggles Enabled from anywhere.

Problems are reported as notifications from the tray icon: invalid settings (the previous settings stay in
effect), a hotkey that is invalid or taken by another program, a failed attach, or the crash-loop guard turning the
tool off. Clicking a notification opens the log folder.

## What you should see

- Icons within the radius of the cursor fade in; the others fade out.
- Moving the cursor off the desktop (onto a window or the taskbar) fades all icons out.
- After the mouse rests for `hide_after_idle_ms` (1.5 s by default), the lit icons fade out too; moving again
  brings them back.
- While you work on the desktop, selected icons (click, Ctrl+A, Shift+arrows), the icon being renamed (F2) and
  every icon during a drag stay fully visible. Once another window is active (for example the folder you just
  opened), selected icons fade like the others; click the desktop again and they reappear.

## Stopping

| How | Result |
| --- | --- |
| Tray menu → **Exit** | Every icon is redrawn immediately |
| Logging off or shutting down | The icons are given back before the process ends |
| `flashlight.exe` killed (Task Manager) | The DLL inside Explorer notices within 2 s and restores the icons itself |

## Explorer restarts

When Explorer restarts (crash, Task Manager restart, some updates), the tray icon comes back and the flashlight
re-attaches within a few seconds. If Explorer restarts within 30 s of an attach three times in a row, Desktop
Flashlight assumes it is the cause, turns itself off and shows a notification; re-enable it from the tray menu.

## `flashlight inspect`

```
flashlight inspect
```

Read-only diagnostics, printed to the terminal it was started from; changes nothing on the desktop. Prints:

- the window handles found on the way to the desktop icons (Progman, WorkerW, `SHELLDLL_DefView`,
  `SysListView32`) and which layout your Windows build uses;
- the owning process and thread, the ListView's styles;
- every icon: index, rectangle in client and screen coordinates, size and name.

Use it when the flashlight cannot find the desktop, or to confirm the reported rectangles match where your icons
sit.

## Playground

```
playground [--radius PX] [--idle-opacity PCT] [--fade-in MS] [--fade-out MS] [--fade-fps FPS] [--idle-ms MS] [--no-fade]
```

A normal window with its own icon ListView and 40 dummy icons over a checkerboard "wallpaper". It runs exactly the
same drawing code that runs inside Explorer, but never touches Explorer, so it is the safe place to try settings.
The ListView uses the same styles as the desktop (double buffering, transparent background), and Ctrl+A works like
on the desktop. `playground --help` lists the defaults.

## Logs

| Source | Where |
| --- | --- |
| Tray app | `%LOCALAPPDATA%\DesktopFlashlight\controller.log` (rewritten on each start); also the terminal if started from one |
| Hook DLL (inside Explorer) | `%LOCALAPPDATA%\DesktopFlashlight\hook.log` and `OutputDebugString` (view with Sysinternals DebugView) |

The DLL only logs rare events (attach, detach, refused attach, errors), never per frame.
