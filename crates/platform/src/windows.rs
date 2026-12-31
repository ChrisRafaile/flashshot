use crate::{CaptureBackend, ClipboardBackend, MonitorCapture};
use flashshot_core::MonitorInfo;
use image::RgbaImage;

pub struct WindowsCapture;

fn sanitize_scale_factor(raw: f32) -> f32 {
    if raw.is_finite() && raw >= 1.0 {
        raw
    } else {
        1.0
    }
}

struct RawCapture {
    id: String,
    rect: flashshot_core::PhysicalMonitorRect,
    image: RgbaImage,
}

impl CaptureBackend for WindowsCapture {
    /// Captures all connected displays on Windows.
    ///
    /// With `PerMonitorV2` DPI awareness declared in `app.manifest`, `xcap`
    /// returns `DEVMODEW` virtual-desktop origins in physical pixels and
    /// per-monitor DPI scales from `GetDpiForMonitor`. Physical origins are
    /// normalized into logical `MonitorInfo` coordinates so mixed-DPI displays
    /// align without gaps, clipping, or offset drift.
    fn monitors(&self) -> Result<Vec<MonitorCapture>, String> {
        let mut raw_captures = Vec::new();
        for monitor in xcap::Monitor::all().map_err(|error| error.to_string())? {
            let image = monitor.capture_image().map_err(|error| error.to_string())?;
            if image.width() == 0 || image.height() == 0 {
                return Err("captured empty monitor frame".into());
            }
            let scale_factor =
                sanitize_scale_factor(monitor.scale_factor().map_err(|error| error.to_string())?);
            let rect = flashshot_core::PhysicalMonitorRect {
                x: monitor.x().map_err(|error| error.to_string())?,
                y: monitor.y().map_err(|error| error.to_string())?,
                width: monitor.width().unwrap_or_else(|_| image.width()),
                height: monitor.height().unwrap_or_else(|_| image.height()),
                scale_factor,
                is_primary: monitor.is_primary().unwrap_or(false),
            };
            let id = monitor.id().map_err(|error| error.to_string())?.to_string();
            raw_captures.push(RawCapture { id, rect, image });
        }

        let rects: Vec<flashshot_core::PhysicalMonitorRect> =
            raw_captures.iter().map(|capture| capture.rect).collect();
        let origins = flashshot_core::normalize_physical_monitors(&rects);

        Ok(raw_captures
            .into_iter()
            .zip(origins)
            .map(|(capture, (x, y))| {
                let info = MonitorInfo {
                    id: capture.id,
                    x,
                    y,
                    pixel_width: capture.image.width(),
                    pixel_height: capture.image.height(),
                    scale_factor: capture.rect.scale_factor,
                };
                MonitorCapture {
                    info,
                    image: capture.image,
                }
            })
            .collect())
    }
}

#[derive(Default)]
pub struct SystemClipboard;

impl ClipboardBackend for SystemClipboard {
    fn copy_image(&mut self, image: &RgbaImage) -> Result<(), String> {
        arboard::Clipboard::new()
            .map_err(|error| error.to_string())?
            .set_image(arboard::ImageData {
                width: image.width() as usize,
                height: image.height() as usize,
                bytes: std::borrow::Cow::Borrowed(image.as_raw()),
            })
            .map_err(|error| error.to_string())
    }
}

pub fn capture_monitors() -> Result<Vec<MonitorCapture>, String> {
    WindowsCapture.monitors()
}

#[link(name = "user32")]
extern "system" {
    fn GetSystemMetrics(index: i32) -> i32;
    fn GetCursorPos(point: *mut WinPoint) -> i32;
    fn GetWindowRect(hwnd: *mut core::ffi::c_void, rect: *mut WinRect) -> i32;
    fn SetWindowPos(
        hwnd: *mut core::ffi::c_void,
        hwnd_insert_after: *mut core::ffi::c_void,
        x: i32,
        y: i32,
        cx: i32,
        cy: i32,
        flags: u32,
    ) -> i32;
    fn SetForegroundWindow(hwnd: *mut core::ffi::c_void) -> i32;
}

#[repr(C)]
struct WinPoint {
    x: i32,
    y: i32,
}

#[repr(C)]
struct WinRect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

/// Returns `(x, y, width, height)` of the combined Win32 virtual desktop in physical pixels.
pub fn virtual_screen_bounds_px() -> Option<(i32, i32, i32, i32)> {
    const SM_XVIRTUALSCREEN: i32 = 76;
    const SM_YVIRTUALSCREEN: i32 = 77;
    const SM_CXVIRTUALSCREEN: i32 = 78;
    const SM_CYVIRTUALSCREEN: i32 = 79;

    let (x, y, w, h) = unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    };
    (w > 0 && h > 0).then_some((x, y, w, h))
}

/// Returns the current Win32 cursor position in physical virtual-desktop pixels.
pub fn cursor_position_px() -> Option<(i32, i32)> {
    let mut pt = WinPoint { x: 0, y: 0 };
    if unsafe { GetCursorPos(&mut pt) } != 0 {
        Some((pt.x, pt.y))
    } else {
        None
    }
}

/// Returns `(left, top, width, height)` of `hwnd` in physical screen pixels.
pub fn window_rect_px(hwnd: isize) -> Option<(i32, i32, i32, i32)> {
    if hwnd == 0 {
        return None;
    }
    let mut rect = WinRect {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    if unsafe { GetWindowRect(hwnd as *mut core::ffi::c_void, &mut rect) } != 0 {
        Some((
            rect.left,
            rect.top,
            rect.right - rect.left,
            rect.bottom - rect.top,
        ))
    } else {
        None
    }
}

/// Positions a borderless topmost overlay window to cover the exact physical virtual desktop.
pub fn set_window_virtual_bounds(hwnd: isize, x: i32, y: i32, width: i32, height: i32) -> bool {
    const HWND_TOPMOST: isize = -1;
    const SWP_FRAMECHANGED: u32 = 0x0020;
    const SWP_SHOWWINDOW: u32 = 0x0040;
    const SWP_NOOWNERZORDER: u32 = 0x0200;

    if hwnd == 0 || width <= 0 || height <= 0 {
        return false;
    }
    let ptr = hwnd as *mut core::ffi::c_void;
    let ok = unsafe {
        SetWindowPos(
            ptr,
            HWND_TOPMOST as *mut core::ffi::c_void,
            x,
            y,
            width,
            height,
            SWP_FRAMECHANGED | SWP_SHOWWINDOW | SWP_NOOWNERZORDER,
        ) != 0
    };
    if ok {
        unsafe {
            SetForegroundWindow(ptr);
        }
    }
    ok
}
