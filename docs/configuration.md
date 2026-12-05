# Configuration

[← Back to README](../README.md)

Settings live in `%APPDATA%\DesktopFlashlight\config.toml`. Desktop Flashlight creates the file with commented
defaults on first start; `flashlight --config PATH` reads another file. Open it from the tray menu (**Open
settings**); **changes apply as soon as you save**.

## Settings

| Key | Default | Range | Meaning |
| --- | --- | --- | --- |
| `enabled` | `true` | | Whether the flashlight is on at start. The tray menu and the hotkey toggle it at runtime; changing this value in the file applies it immediately |
| `radius` | `160` | 0–10000 | Icons whose bounds come within this many pixels of the cursor are drawn |
| `idle_opacity` | `0` | 0–100 | Opacity of icons away from the cursor, in percent |
| `fade` | `true` | | Fade between states; `false` switches hard on/off and ignores `idle_opacity` |
| `fade_in_ms` | `120` | 0–60000 | Duration of a full fade-in; `0` is instant |
| `fade_out_ms` | `400` | 0–60000 | Duration of a full fade-out; `0` is instant |
| `fade_fps` | `60` | 10–100 | Frames per second while icons fade |
| `hide_after_idle_ms` | `1500` | 0–60000 | Fade lit icons out after the mouse rests this long; `0` keeps them lit |
| `always_show_selected` | `true` | | Selected icons are always drawn while the desktop is the active window |
| `hotkey` | `"Ctrl+Alt+F"` | | Global hotkey that toggles the flashlight; `""` disables it |

Missing keys use their defaults. Values outside the range are clamped. **Unknown keys are an error**, so a typo like
`raduis` is reported instead of being silently ignored. If a saved file has an error, a notification says so and
the previous settings stay in effect.

`hotkey` is modifiers joined by `+` and one key: modifiers `Ctrl`, `Alt`, `Shift`, `Super` (the Windows key); keys
such as `A`–`Z`, `0`–`9`, `F1`–`F24`, `Space`, `Home`, `End`. Examples: `"Ctrl+Alt+F"`, `"Ctrl+Shift+F12"`. If
another program already uses the combination, a notification says so.

Notes:

- `radius` is measured from the cursor to the nearest edge of an icon (icon plus label), so large icons light up as
  soon as the cursor reaches their edge. It is in **logical pixels**: on a monitor at 150 % scaling, `160` covers
  240 physical pixels. With several monitors, the scaling of the monitor under the cursor applies, so the
  flashlight looks the same size on each.
- Icons being renamed and every icon during a drag are always drawn, regardless of settings.
- `fade_fps` only matters while a fade runs. `30` halves how often fading icons are redrawn, at the cost of
  slightly less smooth fades; in practice the difference in CPU use is small. Nothing runs at all while the mouse
  is still.

## Examples

Dim instead of hide, keep lit icons visible while the mouse rests:

```toml
idle_opacity = 25
hide_after_idle_ms = 0
```

Hard on/off, no animation (lowest CPU while moving):

```toml
fade = false
```

Larger flashlight, slower fade-out, lighter on Explorer:

```toml
radius = 260
fade_out_ms = 800
fade_fps = 30
```
