# Duvet for desktop, in GPUI

A port of Duvet's desktop app ([duvetchat/desktop-electrobun](https://github.com/duvetchat/desktop-electrobun)) to [GPUI](https://www.gpui.rs), feature for feature, from the pinned commit `82a3030` (SYNC.md walks the commits since `4844d6f`).

- [ROADMAP.md](ROADMAP.md): what's done, in progress and to do, by phase.
- [PLAN.md](PLAN.md): the plan, file by file, with the notes on GPUI.

## Downloads

Each release publishes one download per system, whose link always gets the newest:

- **Windows** (x64): [Duvet-windows-x64.zip](https://github.com/duvetchat/releases/releases/download/desktop-gpui-stable/Duvet-windows-x64.zip), a folder `Duvet` with `Duvet.exe` and its encryption library, `native/core/win-x64/duvet_e2e_ffi.dll`.
- **macOS** (Apple silicon, macOS 14 or later): [Duvet-macos-arm64.zip](https://github.com/duvetchat/releases/releases/download/desktop-gpui-stable/Duvet-macos-arm64.zip), the app `Duvet.app`, with its library inside.
- **Linux** (x64): [Duvet-linux-x64.tar.gz](https://github.com/duvetchat/releases/releases/download/desktop-gpui-stable/Duvet-linux-x64.tar.gz), a folder `Duvet` with the executable `Duvet` and `native/core/linux-x64/libduvet_e2e_ffi.so`.

Keep the folder whole: the app loads its library from beside itself, and updates itself where it is.

On macOS the app is signed ad hoc only, as there's no Apple Developer account yet, so the first time it's opened macOS asks to allow it: in System Settings → Privacy & Security, choose Open Anyway beside Duvet. Move `Duvet.app` to Applications before opening it, or macOS runs it from a read-only copy, where it can't update itself.

```bash
cargo run            # the app, against api.duvet.chat
cargo test --workspace
```
