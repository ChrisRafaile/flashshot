use flashshot_core::MonitorInfo;
use image::RgbaImage;

pub struct MonitorCapture {
    pub info: MonitorInfo,
    pub image: RgbaImage,
}

pub trait CaptureBackend {
    fn monitors(&self) -> Result<Vec<MonitorCapture>, String>;
}

pub trait ClipboardBackend {
    fn copy_image(&mut self, image: &RgbaImage) -> Result<(), String>;

    fn copy_text(&mut self, _text: &str) -> Result<(), String> {
        Err("text clipboard is not supported on this backend".into())
    }
}

/// Converts packed BGRA pixel bytes into RGBA in place, preserving alpha.
pub fn bgra_to_rgba(bytes: &mut [u8]) {
    for pixel in bytes.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
}

pub mod autostart;
pub mod hotkey;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "linux")]
pub use linux::{
    capture_monitors, serve_clipboard_from_stdin, SystemClipboard, SERVE_CLIPBOARD_ARG,
};
#[cfg(target_os = "windows")]
pub use windows::{capture_monitors, SystemClipboard};

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn capture_monitors() -> Result<Vec<MonitorCapture>, String> {
    Err("screen capture is currently supported on Linux and Windows".into())
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub struct SystemClipboard;

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
impl ClipboardBackend for SystemClipboard {
    fn copy_image(&mut self, _image: &RgbaImage) -> Result<(), String> {
        Err("clipboard support is currently available on Linux and Windows".into())
    }
}
