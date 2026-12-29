# flashshot

Flashshot is a minimal, one-shot screenshot and annotation app for Linux (Wayland/X11) and Windows. It starts only when requested and exits after a capture, with no resident background process.

## Usage

Run `flashshot` or `flashshot capture` to open the fullscreen capture overlay. Drag to select a region, then use the toolbar to choose selection, arrow, rectangle, text, pixelate, or censor tools.

- `Enter` or `Ctrl+C`: copy the selected region (or the full desktop) and exit.
- `Ctrl+S`: save the selected region (or full desktop) as `flashshot.png` in the current directory and exit.
- `Esc`: cancel and exit.

Linux Wayland screen capture is provided through the desktop's XDG ScreenCast portal; the portal may ask you to select/authorize a display. X11 capture is supported as a fallback. Windows capture uses XCap and supports monitor enumeration and DPI-scaled displays.

## Build

Install Rust 2021 or newer. On Linux, install the system development libraries required by winit/eframe, PipeWire, and XCap (`libxkbcommon-dev`, `libwayland-dev`, `libpipewire-0.3-dev`, and `pkg-config` on Ubuntu).

```sh
cargo check --workspace
cargo test --workspace
cargo build --release
```

The release profile optimizes for a compact binary. CI builds and tests on Ubuntu and Windows and publishes the release executable as a downloadable artifact.
