use crate::{CaptureBackend, ClipboardBackend, MonitorCapture};
use flashshot_core::MonitorInfo;
use image::RgbaImage;

pub struct WindowsCapture;

impl CaptureBackend for WindowsCapture {
    fn monitors(&self) -> Result<Vec<MonitorCapture>, String> {
        xcap::Monitor::all()
            .map_err(|error| error.to_string())?
            .into_iter()
            .map(|monitor| {
                let image = monitor.capture_image().map_err(|error| error.to_string())?;
                let info = MonitorInfo {
                    id: monitor.id().map_err(|error| error.to_string())?.to_string(),
                    x: monitor.x().map_err(|error| error.to_string())?,
                    y: monitor.y().map_err(|error| error.to_string())?,
                    pixel_width: image.width(),
                    pixel_height: image.height(),
                    scale_factor: monitor
                        .scale_factor()
                        .map_err(|error| error.to_string())?
                        .max(1.0),
                };
                Ok(MonitorCapture { info, image })
            })
            .collect()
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
