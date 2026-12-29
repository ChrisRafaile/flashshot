# flashshot

Flashshot is a minimal, one-shot screenshot and annotation tool for Linux (Wayland/X11) and Windows 11. It runs only when invoked and exits immediately after completing or canceling a capture, with no resident background daemon.

## Usage

```sh
flashshot            # Start capture overlay
flashshot capture    # Same as above
flashshot --help     # Show help and shortcuts
flashshot --version  # Show version
```

Drag to select a region, then use the floating toolbar for Select, Arrow, Rectangle, Text, Pixelate, Censor, color swatches/picker, Undo, Copy, Save, and Cancel.

### Keyboard shortcuts

- `Enter` or `Ctrl+C`: copy the selected region (or full desktop) to the clipboard and exit.
- `Ctrl+S`: save as `flashshot-YYYYMMDD-HHMMSS.png` in your Pictures folder (or current directory if unavailable) and exit.
- `Ctrl+Z`: undo the last annotation.
- `Esc`: cancel and exit.

## Binding to PrintScreen

### CachyOS / Linux (Wayland & X11)

Place the `flashshot-linux-x86_64` binary in `~/.local/bin/flashshot` and make it executable (`chmod +x ~/.local/bin/flashshot`).

- **KDE Plasma (Wayland/X11)**: System Settings → Keyboard → Shortcuts → Add New → Command or Script → command `~/.local/bin/flashshot`, trigger `Print`.
- **Hyprland**: add `bind = , Print, exec, ~/.local/bin/flashshot` to `~/.config/hypr/hyprland.conf`.
- **Sway**: add `bindsym Print exec ~/.local/bin/flashshot` to `~/.config/sway/config`.
- **X11 (generic)**: bind `Print` to `~/.local/bin/flashshot` in your desktop environment or `xbindkeys`.

On Wayland, screen capture uses `xdg-desktop-portal` with automatic fallback to X11. Clipboard copies spawn a short-lived internal helper only when needed so pasted images remain available after the overlay exits, then the helper terminates automatically once another app replaces the clipboard.

### Windows 11

Download `flashshot-windows-x86_64.exe` (which includes a `PerMonitorV2` DPI awareness manifest for mixed-DPI multi-monitor setups) and run it directly, or pin a shortcut / PowerToys Keyboard Manager mapping to launch it with `PrintScreen`.

## Build

Requires Rust (edition 2021+). On Linux, install the development libraries needed by winit/eframe, PipeWire, and XCap (`libxkbcommon-dev`, `libwayland-dev`, `libpipewire-0.3-dev`, `libxcb1-dev`, and `pkg-config` on Ubuntu/Debian).

```sh
cargo test --workspace
cargo clippy --workspace --all-targets
cargo build --release
```

The release profile optimizes for compact binary size and speed (`opt-level = "z"`, `lto = true`, `codegen-units = 1`, `panic = "abort"`, `strip = true`).
