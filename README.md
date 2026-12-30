# flashshot

Flashshot is a minimal, one-shot screenshot and annotation tool for Linux (Wayland/X11) and Windows 11. It runs only when invoked and exits immediately after completing or canceling a capture, with no resident background daemon.

## Usage

```sh
flashshot                          # Start interactive capture overlay
flashshot capture --lang es        # Start overlay in Spanish (or --lang en)
flashshot full --clipboard         # Capture full desktop to clipboard (no UI)
flashshot delay 3 --output out.png # Wait 3 seconds, then capture full desktop
flashshot region 0,0,1280,720      # Capture a specific pixel region
flashshot list-monitors --json     # Print detected displays as JSON
flashshot --help                   # Show help and shortcuts
flashshot --version                # Show version
```

Drag to select a region and adjust any of the 8 corner/edge handles before exporting. Under the **Select** tool, drag existing annotations to reposition them. Use the floating toolbar for Select, Arrow, Rectangle, Ellipse, Pen, Highlighter, Text, Step counter, Pixelate, Blur, Censor, thickness/intensity slider, color swatches/picker, Undo/Redo, Pin, Copy, Copy Path, Save, Language (`ES`/`EN`), and Cancel.

### Keyboard shortcuts

- `Enter` or `Ctrl+C`: copy the selected region (or full desktop) to the clipboard and exit.
- `Ctrl+S`: save as `flashshot-YYYYMMDD-HHMMSS.png` in your Pictures folder (or current directory if unavailable) and exit.
- `Ctrl+Shift+C`: save timestamped PNG and copy its absolute file path to the clipboard.
- `H` or `Shift+C`: copy the hovered pixel color (`#RRGGBB`) from the 4× magnifier.
- `P`: pin the cropped capture in a minimal always-on-top borderless window (`Esc` closes it).
- `Ctrl+Z`: undo the last annotation.
- `Ctrl+Y` or `Ctrl+Shift+Z`: redo an undone annotation.
- `Esc`: cancel and exit.

## Automation and scripting

Zero-UI commands (`full`, `delay`, `region`) support structured output flags:

```sh
flashshot full --json                              # Emit JSON metadata on stdout
flashshot region 100,100,800,600 --stdout > r.png  # Stream raw PNG bytes to stdout
flashshot full --print-path                        # Save PNG and print only its path
```

Example JSON metadata:

```json
{"path":"/home/user/Pictures/flashshot-20261230-031500.png","width":2560,"height":1600,"format":"png","scale_factor":1.5,"clipboard":false}
```

### `mcp-stdio`

`flashshot mcp-stdio` runs a lightweight JSON-RPC 2.0 server over `stdin`/`stdout` exposing `capture_full`, `capture_region`, and `list_monitors` for scripting clients. It starts only when invoked and exits immediately when `stdin` closes.

## Binding to PrintScreen

### CachyOS / Linux (Wayland & X11)

Place `flashshot-linux-x86_64` in `~/.local/bin/flashshot` and make it executable (`chmod +x ~/.local/bin/flashshot`). Optionally install `flashshot.svg` into `~/.local/share/icons/hicolor/scalable/apps/flashshot.svg` and `flashshot.desktop` into `~/.local/share/applications/`.

- **KDE Plasma (Wayland/X11)**: System Settings → Keyboard → Shortcuts → Add New → Command or Script → command `~/.local/bin/flashshot`, trigger `Print`.
- **Hyprland**: add `bind = , Print, exec, ~/.local/bin/flashshot` to `~/.config/hypr/hyprland.conf`.
- **Sway**: add `bindsym Print exec ~/.local/bin/flashshot` to `~/.config/sway/config`.
- **X11 (generic)**: bind `Print` to `~/.local/bin/flashshot` in your desktop environment or `xbindkeys`.

On Wayland, screen capture uses `xdg-desktop-portal` with automatic fallback to X11. Clipboard copies spawn a short-lived internal helper only when needed so pasted images remain available after the overlay exits, then the helper terminates automatically once another app replaces the clipboard.

### Windows 11

Download `flashshot-windows-x86_64.exe` (which embeds a custom icon and a `PerMonitorV2` DPI awareness manifest for mixed-DPI multi-monitor setups) and run it directly, or bind a shortcut to `PrintScreen`.

## Build

Requires Rust (edition 2021+). On Linux, install the development libraries needed by winit/eframe, PipeWire, and XCap (`libxkbcommon-dev`, `libwayland-dev`, `libpipewire-0.3-dev`, `libxcb1-dev`, and `pkg-config` on Ubuntu/Debian).

```sh
cargo test --workspace
cargo clippy --workspace --all-targets
cargo build --release
```

The release profile optimizes for compact binary size and speed (`opt-level = "z"`, `lto = true`, `codegen-units = 1`, `panic = "abort"`, `strip = true`).
