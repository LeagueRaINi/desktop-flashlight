# Development

[← Back to README](../README.md)

## Workspace layout

```
desktop-flashlight/
  Cargo.toml              workspace; release profile keeps panic = "unwind"
  crates/
    core/                 flashlight-core: config, geometry, target alpha, fade state machine, shared-memory layout.
                          Pure Rust, no Win32; builds and tests on any OS.
    win/                  flashlight-win: desktop finder, ListView queries, custom-draw handler, blend snapshot,
                          the engine (subclasses, timers, attach/detach), shared-memory access, logging.
    hook/                 flashlight-hook: flashlight_hook.dll. DllMain and the WH_GETMESSAGE hook procedure.
    controller/           flashlight-controller: flashlight.exe. CLI, config file, inspect, injection.
    playground/           playground.exe: test window driven by the same engine as the DLL.
  assets/icon/            app icon sources and renders (see assets/icon/README.md)
  docs/                   this documentation
```

The engine in `crates/win` is shared by the DLL and the playground, so the playground exercises exactly the code
that runs inside Explorer.

## Checks

```
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test -p flashlight-core -p flashlight-controller
cargo build --workspace --release
```

`flashlight-core` holds the unit tests for the logic (radius test, target alpha, idle detection, fade timing,
shared-memory layout); `flashlight-controller` tests config-file parsing and the crash-loop guard.

CI (`.github/workflows/ci.yml`) runs all of the above on `windows-latest`, and `cargo test -p flashlight-core` on
`ubuntu-latest` to keep the core crate platform-independent.

## Testing approach

1. **Unit tests** for everything in `crates/core`.
2. **Playground** for drawing behaviour: radius, fading, idle, selection, without touching Explorer.
3. **Explorer**, last: `flashlight.exe`, with the recovery steps from
   [Safety and recovery](safety-and-recovery.md) at hand.

Rules for changes to code that runs inside Explorer (`crates/win`, `crates/hook`):

- Never hold a `RefCell` borrow of the session while calling into the ListView, `DefSubclassProc` or
  `UpdateWindow`; those calls re-enter the subclass procedures.
- Wrap new Windows callbacks in the existing `guard` (`catch_unwind`) pattern.
- Keep per-frame work proportional to the number of icons, and remember that every ListView query is a full message
  dispatch.
- Anything uncertain must draw the icon.

## Assets

The app icon is in `assets/icon/`: SVG sources, rendered PNGs, `flashlight.ico` and a preview. Its README has the
exact commands to regenerate them.
