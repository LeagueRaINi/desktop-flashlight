# Safety and recovery

[← Back to README](../README.md)

The hook DLL runs inside `explorer.exe`. A crash there takes down the taskbar, Start menu and desktop, so the code
follows a few strict rules. The guiding principle is **fail visible**: when anything is uncertain, draw every icon
normally. A bug should never leave you with icons you cannot get back.

## Recovery

If icons stay hidden or Explorer misbehaves:

1. Task Manager → find **Windows Explorer** → **Restart**, or
2. run `taskkill /f /im explorer.exe && start explorer.exe`.

Restarting Explorer removes every trace of the tool from Explorer's memory.

## What happens when…

| Event | Result |
| --- | --- |
| You choose **Exit**, turn the flashlight off, or log off / shut down | The controller sends DETACH; every icon is redrawn immediately |
| `flashlight.exe` is killed or crashes | The DLL's watchdog sees the process gone within 2 s and detaches itself |
| The desktop ListView is destroyed | The DLL detaches on `WM_NCDESTROY` |
| A bug panics inside the DLL | The panic is caught, logged to `hook.log`, and the DLL switches to pass-through: every icon is drawn normally until Explorer restarts |
| Anything is uncertain (unknown icon, failed query, unexpected window class) | That icon is drawn normally |
| The DLL cannot open the controller process or pin itself | It refuses to attach |
| Explorer restarts within 30 s of an attach three times in a row | The tray app assumes it is the cause, stops attaching and shows a notification until you re-enable it |

## Rules the DLL follows

- **No panic may cross into Explorer.** Every callback from Windows runs inside `catch_unwind`; the release profile
  keeps `panic = "unwind"` so panics can be caught at all.
- **`DllMain` does nothing.** All setup happens on the first ATTACH message, outside the loader lock.
- **Never block Explorer's UI thread.** No network, no waiting on locks, no messages to other processes. The only
  file access is appending a line to `hook.log` on rare events.
- **Every attach has a detach**, triggered by the controller, the watchdog or window destruction.
- **The DLL pins itself** in memory when it attaches. Unhooking can then never unload code that a subclass still
  points at, even if the controller dies. After detach the DLL stays loaded but inert until Explorer restarts;
  that is why each build is loaded under a content-hashed file name.
- **One thread only.** The hook targets the desktop ListView's thread, not the whole system.
- **No privilege escalation, minimal persistence.** Nothing runs as administrator. The only registry write is the
  opt-in **Start with Windows** entry under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.

## Antivirus

`flashlight_hook.dll` is unsigned and gets loaded into Explorer through a Windows hook, a pattern that antivirus
products sometimes flag. Microsoft Defender's behaviour has **not been tested yet**. If your antivirus blocks or
quarantines the DLL, you can add an exclusion for `%LOCALAPPDATA%\DesktopFlashlight\bin`; only do that for a DLL
you built yourself.
