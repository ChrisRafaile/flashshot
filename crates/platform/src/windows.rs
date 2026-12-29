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
