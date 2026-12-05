# Installation

[← Back to README](../README.md)

There is no installer. Download a prebuilt zip or build from source.

## Download

Each [release](https://github.com/LeagueRaINi/desktop-flashlight/releases) has a zip with `flashlight.exe`,
`flashlight_hook.dll` and `playground.exe`. Extract it to any folder you keep (for example
`%LOCALAPPDATA%\Programs\DesktopFlashlight`) and run `flashlight.exe`. Keep the DLL next to the exe. The files are
unsigned, so Windows SmartScreen may ask for confirmation on first start (**More info** → **Run anyway**).

## Requirements

- Windows 10 or 11, **x64**. Explorer is a 64-bit process and the hook DLL must match; ARM64 is not supported.
- No administrator rights. Everything runs as your user.
- To build from source: Rust **1.91 or newer** with the MSVC toolchain (`x86_64-pc-windows-msvc`), which needs the
  Visual Studio Build Tools ("Desktop development with C++").

## Build

```
cargo build --workspace --release
```

`target\release` then contains:

| File | Purpose |
| --- | --- |
| `flashlight.exe` | The controller you start |
| `flashlight_hook.dll` | Loaded into Explorer by the controller; must stay next to `flashlight.exe` |
| `playground.exe` | Test window with dummy icons; never touches Explorer |

Build the whole workspace: `flashlight.exe` refuses to start if `flashlight_hook.dll` is missing next to it.

## Files on disk

| Path | Written by | Contents |
| --- | --- | --- |
| `%APPDATA%\DesktopFlashlight\config.toml` | `flashlight.exe` (first start) | Your settings; see [Configuration](configuration.md) |
| `%LOCALAPPDATA%\DesktopFlashlight\bin\flashlight_hook-<hash>.dll` | `flashlight.exe` | Copy of the DLL that Explorer loads, named by content hash |
| `%LOCALAPPDATA%\DesktopFlashlight\controller.log` | `flashlight.exe` | Tray app log, rewritten on each start |
| `%LOCALAPPDATA%\DesktopFlashlight\hook.log` | The DLL inside Explorer | Attach, detach and error events |

The DLL is copied because Explorer keeps a loaded DLL locked until it restarts. A content-named copy lets a rebuilt
DLL load fresh while an older copy is still held; older copies are deleted on the next start when possible.

**Registry:** only when you tick **Start with Windows**, a value named `DesktopFlashlight` is written under
`HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Run`, containing the quoted path of `flashlight.exe`.
Unticking removes it. If you move `flashlight.exe`, tick it again so the entry points at the new location.

## Uninstall

1. Untick **Start with Windows** in the tray menu (or delete the `DesktopFlashlight` value from the Run key above).
2. Tray menu → **Exit**.
3. Restart Explorer (Task Manager → **Windows Explorer** → **Restart**) so no DLL copy is held.
4. Delete `%APPDATA%\DesktopFlashlight`, `%LOCALAPPDATA%\DesktopFlashlight` and the build output.
