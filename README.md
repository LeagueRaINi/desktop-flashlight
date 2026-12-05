<p align="center"><img src="assets/icon/png/icon-128.png" alt="Desktop Flashlight icon" width="96"></p>

# Desktop Flashlight

Hides your Windows desktop icons and reveals only the ones near the mouse cursor, like a flashlight. Made for OLED
monitors: a mostly empty desktop to avoid burn-in, without toggling icons by hand.

<p align="center"><img src="assets/preview/preview.gif" alt="Icons fading in near the cursor on a dark desktop" width="960"></p>

- Icons near the cursor fade in, the rest fade out; after the mouse rests for a moment, the lit ones fade out too.
- The real desktop keeps working: double-click, right-click menu, rename, drag and drop, Ctrl+A, Win+D. Selected
  icons and the icon being renamed stay visible while you work on the desktop.
- No overlay window and no polling: work happens only while the mouse moves over the desktop or a fade runs.
- Lives in the notification area: on/off toggle, global hotkey (Ctrl+Alt+F), optional start with Windows.
- Settings in a small TOML file, applied as soon as you save it.
- Re-attaches by itself after Explorer restarts, and turns itself off if Explorer keeps crashing right after it
  attaches.
- The radius is in logical pixels, so it looks the same on monitors with different scaling.

Windows 10/11, x64.

## Quick start

Download the zip from the [latest release](https://github.com/LeagueRaINi/desktop-flashlight/releases/latest),
extract it anywhere and run `flashlight.exe`. Or build it yourself:

```
cargo build --workspace --release
target\release\flashlight.exe
```

Desktop Flashlight starts in the notification area (no window). Move the mouse over the desktop. Right-click the
tray icon for **Enabled**, **Open settings**, **Open log folder**, **Start with Windows** and **Exit**; **Exit**
brings every icon back immediately.

> **If icons ever stay hidden:** Task Manager → **Windows Explorer** → **Restart**, or run
> `taskkill /f /im explorer.exe && start explorer.exe`. See [Safety and recovery](docs/safety-and-recovery.md).

## Documentation

| Document | Contents |
| --- | --- |
| [Installation](docs/installation.md) | Requirements, building, files on disk, uninstalling |
| [Usage](docs/usage.md) | The tray app and its menu, hotkey, Explorer restarts, `flashlight inspect`, the playground, logs |
| [Configuration](docs/configuration.md) | Every setting in `config.toml`, with examples |
| [How it works](docs/how-it-works.md) | Architecture, injection, drawing, fading, performance |
| [Safety and recovery](docs/safety-and-recovery.md) | What protects Explorer, what happens when things fail, antivirus |
| [Development](docs/development.md) | Workspace layout, checks, CI, testing approach, assets |
| [Known limitations](docs/limitations.md) | Current limitations, what is out of scope, reporting problems |

## License

[MIT](LICENSE)
