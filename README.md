# flashshot

Flashshot is a minimal screenshot and annotation tool for Linux (Wayland/X11) and Windows 11. It works both as a one-shot CLI/overlay and as a lightweight resident system-tray app that frees all GPU/image buffers between captures.

## Usage

```sh
flashshot                          # Capture (wakes tray via IPC if running, else one-shot overlay)
flashshot capture --lang es        # Start overlay in Spanish (or --lang en)
flashshot tray                     # Run resident system tray (also --tray / --daemon)
flashshot tray --hotkey Ctrl+Shift+S # Run tray with a custom global hotkey
flashshot --enable-autostart       # Start tray automatically on login
flashshot --disable-autostart      # Remove autostart entry
flashshot full --clipboard         # Capture full desktop to clipboard (one-shot, no UI)
flashshot delay 3 --output out.png # Wait 3 seconds, then capture full desktop
flashshot region 0,0,1280,720      # Capture a specific pixel region
flashshot list-monitors --json     # Print detected displays as JSON
flashshot --help                   # Show help and shortcuts
flashshot --version                # Show version
```

Drag to select a region and adjust any of the 8 corner/edge handles before exporting. Under the **Select** tool, drag existing annotations to reposition them. The draggable vertical glassmorphism toolbar provides vector icons for Select, Pen, Arrow, Rectangle, Ellipse, Highlighter, Text, Blur, Pixelate, Censor, Step counter, Color loupe, 3 stroke-size presets (`S / M / L`), multicolor color ring + RGBA picker, Undo/Redo, Pin, Copy, Save, Copy Path, Language (`ES`/`EN`), and Cancel.

### Keyboard shortcuts

- `Enter` or `Ctrl+C`: copy the selected region (or full desktop) to the clipboard and close the overlay.
- `Ctrl+S`: save as `flashshot-YYYYMMDD-HHMMSS.png` in your Pictures folder (or current directory if unavailable) and close the overlay.
- `Ctrl+Shift+C`: save timestamped PNG and copy its absolute file path to the clipboard.
- `H` or `Shift+C`: copy the hovered pixel color (`#RRGGBB`) from the 4× magnifier.
- `P`: pin the cropped capture in a minimal always-on-top borderless window (`Esc` closes it).
- `Ctrl+Z`: undo the last annotation.
- `Ctrl+Y` or `Ctrl+Shift+Z`: redo an undone annotation.
- `Esc`: cancel and close the overlay.

## Resident tray mode & global hotkeys

Start `flashshot tray` to keep the custom Flashshot icon in your system tray (with localized ES/EN menu: **New capture**, **Full screen**, **Hotkey / Settings**, and **Quit**). Only **Quit** exits the tray process; completing or canceling a capture closes the overlay and releases all textures, RGBA buffers, and annotations.

Configuration is stored in `config.toml`:

- Linux: `$XDG_CONFIG_HOME/flashshot/config.toml` (or `~/.config/flashshot/config.toml`)
- Windows: `%APPDATA%\flashshot\config.toml`

Example (`PrintScreen`, `Delete`/`Del`, `Insert`/`Ins`, `F1`–`F12`, letters, digits, and modifiers `Ctrl`/`Shift`/`Alt`/`Super`):

```toml
hotkey = "PrintScreen"
lang = "es"
```

### Single instance & IPC

When `flashshot tray` is running, invoking `flashshot` or `flashshot capture` sends a lightweight message over local IPC (Unix socket `/run/user/$UID/flashshot.sock` on Linux, loopback TCP port recorded in `%TEMP%\flashshot-ipc.port` on Windows) to trigger a capture instantly without starting a second resident process.

### CachyOS / Linux (Wayland & X11)

Place `flashshot-linux-x86_64` in `~/.local/bin/flashshot` and make it executable (`chmod +x ~/.local/bin/flashshot`). Optionally install `flashshot.svg` into `~/.local/share/icons/hicolor/scalable/apps/flashshot.svg` and `flashshot.desktop` into `~/.local/share/applications/`.

- **X11**: `flashshot tray` registers the global hotkey natively.
- **Wayland**: compositors restrict global key grabs, so bind `Print` to `~/.local/bin/flashshot capture` (wakes the running tray immediately via IPC):
  - **KDE Plasma**: System Settings → Keyboard → Shortcuts → Add New → Command or Script → `~/.local/bin/flashshot capture`, trigger `Print`.
  - **Hyprland**: `bind = , Print, exec, ~/.local/bin/flashshot capture`
  - **Sway**: `bindsym Print exec ~/.local/bin/flashshot capture`
- **Autostart**: run `flashshot --enable-autostart` to write `~/.config/autostart/flashshot.desktop` (remove with `--disable-autostart`).

### Windows 11

Download `flashshot-windows-x86_64.exe` (embeds a custom icon and a `PerMonitorV2` DPI awareness manifest for mixed-DPI multi-monitor setups). Multi-monitor captures open a borderless virtual overlay sized to the combined bounding box across displays. By default, Windows prefers `DX12` with `GL` fallback and `LowPower` adapter selection to stay stable on hybrid laptops; override with `WGPU_BACKEND` (e.g. `dx12`, `gl`, `vulkan`) if needed. Run `flashshot-windows-x86_64.exe tray` to keep it in the notification area with native global hotkey registration and Win32 message pumping, and run `flashshot-windows-x86_64.exe --enable-autostart` to register it under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.

## Automation and scripting

Zero-UI commands (`full`, `delay`, `region`) stay strictly one-shot and support structured output flags:

```sh
flashshot full --json                              # Emit JSON metadata on stdout
flashshot region 100,100,800,600 --stdout > r.png  # Stream raw PNG bytes to stdout
flashshot full --print-path                        # Save PNG and print only its path
```

`flashshot mcp-stdio` runs a lightweight JSON-RPC 2.0 server over `stdin`/`stdout` exposing `capture_full`, `capture_region`, and `list_monitors` for scripting clients, exiting immediately when `stdin` closes.

## Build

Requires Rust (edition 2021+). On Linux, install the development libraries needed by winit/eframe, PipeWire, and XCap (`libxkbcommon-dev`, `libwayland-dev`, `libpipewire-0.3-dev`, `libxcb1-dev`, and `pkg-config` on Ubuntu/Debian). The Linux tray uses `ksni` (StatusNotifierItem over D-Bus) with no GTK dependency.

```sh
cargo test --workspace
cargo clippy --workspace --all-targets
cargo build --release
```

The release profile optimizes for compact binary size and speed (`opt-level = "z"`, `lto = true`, `codegen-units = 1`, `panic = "abort"`, `strip = true`).
