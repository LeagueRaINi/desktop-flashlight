# Known limitations

[← Back to README](../README.md)

- Icons appear only after the mouse moves over the desktop. After Win+D, for example, the desktop shows without
  icons until you move the mouse.
- Fade state is kept per icon position in the list. When icons are re-sorted, a fade can briefly continue on the
  wrong icon until the next update.
- With several monitors at different scaling, the radius follows the monitor under the cursor; icons on the
  neighbouring monitor near the border use that same radius.
- After changing display scaling, the radius adapts on the next mouse move.
- `flashlight_hook.dll` is unsigned; some antivirus products may flag it (see
  [Safety and recovery](safety-and-recovery.md#antivirus)).

## Out of scope

ARM64 builds, code signing, an installer, a graphical settings window (the TOML file is opened in your editor),
hiding icon labels separately from icons, and any change to the wallpaper itself.

Found a problem? Please open an issue with the output of `flashlight inspect` and the logs from
`%LOCALAPPDATA%\DesktopFlashlight`.
