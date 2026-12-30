use crate::{CaptureBackend, ClipboardBackend, MonitorCapture};
use arboard::{Clipboard, ImageData, SetExtLinux};
use ashpd::desktop::screenshot::Screenshot;
use flashshot_core::MonitorInfo;
use image::RgbaImage;
use std::borrow::Cow;
use std::ffi::OsStr;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Internal argument used to spawn a short-lived Wayland clipboard owner
/// process that exits automatically once another client replaces the clipboard.
pub const SERVE_CLIPBOARD_ARG: &str = "--serve-clipboard";

/// Bounded duration to keep the X11 selection alive before handing off to
/// `CLIPBOARD_MANAGER` on drop, avoiding indefinite hangs in one-shot mode.
const X11_CLIPBOARD_HOLD_DURATION: Duration = Duration::from_millis(500);
const CLIPBOARD_HEADER_LEN: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SessionKind {
    Wayland,
    X11,
    Unknown,
}

impl SessionKind {
    pub(crate) fn from_env(wayland_display: Option<&OsStr>, display: Option<&OsStr>) -> Self {
        let has_wayland = wayland_display.is_some_and(|value| !value.is_empty());
        let has_x11 = display.is_some_and(|value| !value.is_empty());

        if has_wayland {
            Self::Wayland
        } else if has_x11 {
            Self::X11
        } else {
            Self::Unknown
        }
    }

    pub(crate) fn detect() -> Self {
        Self::from_env(
            std::env::var_os("WAYLAND_DISPLAY").as_deref(),
            std::env::var_os("DISPLAY").as_deref(),
        )
    }
}

pub struct LinuxCapture;

impl CaptureBackend for LinuxCapture {
    fn monitors(&self) -> Result<Vec<MonitorCapture>, String> {
        capture_for_session(
            SessionKind::detect(),
            capture_with_portal,
            capture_with_xcap,
        )
    }
}

fn capture_for_session<P, X>(
    session: SessionKind,
    portal_capture: P,
    xcap_capture: X,
) -> Result<Vec<MonitorCapture>, String>
where
    P: FnOnce() -> Result<Vec<MonitorCapture>, String>,
    X: FnOnce() -> Result<Vec<MonitorCapture>, String>,
{
    match session {
        SessionKind::Wayland => match portal_capture() {
            Ok(monitors) if !monitors.is_empty() => Ok(monitors),
            Ok(_) => xcap_capture().map_err(|fallback_err| {
                format!(
                    "xdg-desktop-portal capture returned no monitors; X11 fallback failed: {fallback_err}"
                )
            }),
            Err(portal_err) => xcap_capture().map_err(|fallback_err| {
                format!(
                    "xdg-desktop-portal capture failed ({portal_err}); X11 fallback failed: {fallback_err}"
                )
            }),
        },
        SessionKind::X11 => xcap_capture(),
        SessionKind::Unknown => Err(
            "no display server detected (neither WAYLAND_DISPLAY nor DISPLAY is set)".into(),
        ),
    }
}

fn capture_with_portal() -> Result<Vec<MonitorCapture>, String> {
    let response = pollster::block_on(async {
        Screenshot::request()
            .interactive(false)
            .modal(false)
            .send()
            .await
            .map_err(|error| format!("portal request failed: {error}"))?
            .response()
            .map_err(|error| format!("portal response failed: {error}"))
    })?;

    let path = portal_uri_to_path(response.uri().as_str())?;
    let image = image::open(&path)
        .map_err(|error| {
            format!(
                "failed to read portal screenshot {}: {error}",
                path.display()
            )
        })?
        .to_rgba8();

    let info = MonitorInfo {
        id: "portal".into(),
        x: 0,
        y: 0,
        pixel_width: image.width(),
        pixel_height: image.height(),
        scale_factor: 1.0,
    };

    Ok(vec![MonitorCapture { info, image }])
}

fn capture_with_xcap() -> Result<Vec<MonitorCapture>, String> {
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

fn portal_uri_to_path(uri: &str) -> Result<PathBuf, String> {
    let raw_path = uri
        .strip_prefix("file://")
        .ok_or_else(|| format!("unsupported screenshot URI scheme: {uri}"))?;

    if raw_path.is_empty() {
        return Err("screenshot URI has an empty path".into());
    }

    let decoded = percent_decode(raw_path)?;
    Ok(PathBuf::from(decoded))
}

fn percent_decode(input: &str) -> Result<String, String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return Err(format!("truncated percent-encoding in URI: {input}"));
            }
            let hi = decode_hex_digit(bytes[i + 1])
                .ok_or_else(|| format!("invalid percent-encoding in URI: {input}"))?;
            let lo = decode_hex_digit(bytes[i + 2])
                .ok_or_else(|| format!("invalid percent-encoding in URI: {input}"))?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }

    String::from_utf8(out).map_err(|error| format!("invalid UTF-8 in screenshot URI path: {error}"))
}

fn decode_hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn validate_clipboard_image(image: &RgbaImage) -> Result<(), String> {
    if image.width() == 0 || image.height() == 0 {
        return Err("cannot copy empty image to clipboard".into());
    }
    Ok(())
}

fn encode_clipboard_payload(image: &RgbaImage) -> Vec<u8> {
    let raw = image.as_raw();
    let mut payload = Vec::with_capacity(CLIPBOARD_HEADER_LEN + raw.len());
    payload.extend_from_slice(&image.width().to_le_bytes());
    payload.extend_from_slice(&image.height().to_le_bytes());
    payload.extend_from_slice(raw);
    payload
}

fn decode_clipboard_payload(payload: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    if payload.len() < CLIPBOARD_HEADER_LEN {
        return Err("clipboard payload header is truncated".into());
    }
    let width = u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]);
    let height = u32::from_le_bytes([payload[4], payload[5], payload[6], payload[7]]);
    if width == 0 || height == 0 {
        return Err("cannot serve empty image to clipboard".into());
    }
    let expected_len = (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or_else(|| "clipboard image dimensions overflow".to_string())?;
    let bytes = &payload[CLIPBOARD_HEADER_LEN..];
    if bytes.len() != expected_len {
        return Err(format!(
            "clipboard payload size mismatch: expected {expected_len} bytes, got {}",
            bytes.len()
        ));
    }
    Ok((width, height, bytes.to_vec()))
}

fn spawn_wayland_clipboard_helper(image: &RgbaImage) -> Result<(), String> {
    let exe =
        std::env::current_exe().map_err(|error| format!("failed to locate executable: {error}"))?;
    let payload = encode_clipboard_payload(image);
    let mut child = Command::new(exe)
        .arg(SERVE_CLIPBOARD_ARG)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("failed to spawn clipboard helper: {error}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(&payload)
            .map_err(|error| format!("failed to send image to clipboard helper: {error}"))?;
        drop(stdin);
    } else {
        return Err("clipboard helper stdin unavailable".into());
    }
    Ok(())
}

/// Serves an RGBA image received on stdin to the Wayland clipboard until
/// another client takes ownership, then exits automatically.
pub fn serve_clipboard_from_stdin() -> Result<(), String> {
    let mut payload = Vec::new();
    std::io::stdin()
        .read_to_end(&mut payload)
        .map_err(|error| format!("failed to read clipboard payload: {error}"))?;
    let (width, height, bytes) = decode_clipboard_payload(&payload)?;

    let mut clipboard =
        Clipboard::new().map_err(|error| format!("failed to open clipboard: {error}"))?;
    let data = ImageData {
        width: width as usize,
        height: height as usize,
        bytes: Cow::Owned(bytes),
    };

    // Blocks until another clipboard owner replaces this offer, then exits cleanly.
    clipboard
        .set()
        .wait()
        .image(data)
        .map_err(|error| format!("failed to serve image to Wayland clipboard: {error}"))
}

#[derive(Default)]
pub struct SystemClipboard;

impl ClipboardBackend for SystemClipboard {
    fn copy_image(&mut self, image: &RgbaImage) -> Result<(), String> {
        validate_clipboard_image(image)?;

        let session = SessionKind::detect();
        if session == SessionKind::Unknown {
            return Err(
                "no display server detected (neither WAYLAND_DISPLAY nor DISPLAY is set)".into(),
            );
        }

        // On Wayland, spawn a short-lived helper process that owns the offer
        // via wl-clipboard-rs (wayland-data-control) until another app claims
        // the clipboard, falling back to an inline set if spawning fails.
        // On X11, hold the selection briefly before Drop triggers the
        // CLIPBOARD_MANAGER SAVE_TARGETS handover.
        match session {
            SessionKind::Wayland => {
                if spawn_wayland_clipboard_helper(image).is_ok() {
                    return Ok(());
                }
                let mut clipboard = Clipboard::new()
                    .map_err(|error| format!("failed to open clipboard: {error}"))?;
                let data = ImageData {
                    width: image.width() as usize,
                    height: image.height() as usize,
                    bytes: Cow::Borrowed(image.as_raw()),
                };
                clipboard
                    .set()
                    .image(data)
                    .map_err(|error| format!("failed to copy image to Wayland clipboard: {error}"))
            }
            SessionKind::X11 => {
                let mut clipboard = Clipboard::new()
                    .map_err(|error| format!("failed to open clipboard: {error}"))?;
                let data = ImageData {
                    width: image.width() as usize,
                    height: image.height() as usize,
                    bytes: Cow::Borrowed(image.as_raw()),
                };
                clipboard
                    .set()
                    .wait_until(Instant::now() + X11_CLIPBOARD_HOLD_DURATION)
                    .image(data)
                    .map_err(|error| format!("failed to copy image to X11 clipboard: {error}"))
            }
            SessionKind::Unknown => unreachable!("handled above"),
        }
    }

    fn copy_text(&mut self, text: &str) -> Result<(), String> {
        validate_clipboard_text(text)?;

        let session = SessionKind::detect();
        if session == SessionKind::Unknown {
            return Err(
                "no display server detected (neither WAYLAND_DISPLAY nor DISPLAY is set)".into(),
            );
        }

        let mut clipboard =
            Clipboard::new().map_err(|error| format!("failed to open clipboard: {error}"))?;
        match session {
            SessionKind::Wayland => clipboard
                .set()
                .text(text.to_owned())
                .map_err(|error| format!("failed to copy text to Wayland clipboard: {error}")),
            SessionKind::X11 => clipboard
                .set()
                .wait_until(Instant::now() + X11_CLIPBOARD_HOLD_DURATION)
                .text(text.to_owned())
                .map_err(|error| format!("failed to copy text to X11 clipboard: {error}")),
            SessionKind::Unknown => unreachable!("handled above"),
        }
    }
}

fn validate_clipboard_text(text: &str) -> Result<(), String> {
    if text.is_empty() {
        return Err("cannot copy empty text to clipboard".into());
    }
    Ok(())
}

pub fn capture_monitors() -> Result<Vec<MonitorCapture>, String> {
    LinuxCapture.monitors()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dummy_capture(id: &str) -> MonitorCapture {
        MonitorCapture {
            info: MonitorInfo {
                id: id.into(),
                x: 0,
                y: 0,
                pixel_width: 2,
                pixel_height: 2,
                scale_factor: 1.0,
            },
            image: RgbaImage::new(2, 2),
        }
    }

    #[test]
    fn detects_wayland_when_wayland_display_is_set() {
        let session = SessionKind::from_env(Some(OsStr::new("wayland-0")), None);
        assert_eq!(session, SessionKind::Wayland);
    }

    #[test]
    fn prefers_wayland_when_both_env_vars_are_set() {
        let session = SessionKind::from_env(Some(OsStr::new("wayland-0")), Some(OsStr::new(":0")));
        assert_eq!(session, SessionKind::Wayland);
    }

    #[test]
    fn detects_x11_when_only_display_is_set() {
        let session = SessionKind::from_env(None, Some(OsStr::new(":0")));
        assert_eq!(session, SessionKind::X11);
    }

    #[test]
    fn ignores_empty_env_var_values() {
        assert_eq!(
            SessionKind::from_env(Some(OsStr::new("")), Some(OsStr::new(":0"))),
            SessionKind::X11
        );
        assert_eq!(
            SessionKind::from_env(Some(OsStr::new("")), Some(OsStr::new(""))),
            SessionKind::Unknown
        );
        assert_eq!(SessionKind::from_env(None, None), SessionKind::Unknown);
    }

    #[test]
    fn wayland_capture_prefers_portal_when_it_succeeds() {
        let mut fallback_called = false;
        let result = capture_for_session(
            SessionKind::Wayland,
            || Ok(vec![dummy_capture("portal")]),
            || {
                fallback_called = true;
                Ok(vec![dummy_capture("x11")])
            },
        )
        .expect("portal capture should succeed");

        assert!(!fallback_called);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].info.id, "portal");
    }

    #[test]
    fn wayland_capture_falls_back_to_x11_on_portal_error() {
        let result = capture_for_session(
            SessionKind::Wayland,
            || Err("portal unavailable".into()),
            || Ok(vec![dummy_capture("x11")]),
        )
        .expect("x11 fallback should succeed");

        assert_eq!(result.len(), 1);
        assert_eq!(result[0].info.id, "x11");
    }

    #[test]
    fn wayland_capture_falls_back_when_portal_returns_empty() {
        let result = capture_for_session(
            SessionKind::Wayland,
            || Ok(vec![]),
            || Ok(vec![dummy_capture("x11")]),
        )
        .expect("x11 fallback should succeed");

        assert_eq!(result[0].info.id, "x11");
    }

    #[test]
    fn wayland_capture_reports_both_errors_when_portal_and_fallback_fail() {
        let err = capture_for_session(
            SessionKind::Wayland,
            || Err("permission denied".into()),
            || Err("no X display".into()),
        )
        .err()
        .expect("both backends failing should return Err");

        assert!(err.contains("permission denied"));
        assert!(err.contains("no X display"));
    }

    #[test]
    fn x11_capture_skips_portal() {
        let mut portal_called = false;
        let result = capture_for_session(
            SessionKind::X11,
            || {
                portal_called = true;
                Ok(vec![dummy_capture("portal")])
            },
            || Ok(vec![dummy_capture("x11")]),
        )
        .expect("x11 capture should succeed");

        assert!(!portal_called);
        assert_eq!(result[0].info.id, "x11");
    }

    #[test]
    fn unknown_session_returns_error_without_calling_backends() {
        let mut portal_called = false;
        let mut xcap_called = false;
        let err = capture_for_session(
            SessionKind::Unknown,
            || {
                portal_called = true;
                Ok(vec![])
            },
            || {
                xcap_called = true;
                Ok(vec![])
            },
        )
        .err()
        .expect("unknown session should fail");

        assert!(!portal_called);
        assert!(!xcap_called);
        assert!(err.contains("WAYLAND_DISPLAY"));
        assert!(err.contains("DISPLAY"));
    }

    #[test]
    fn parses_file_uri_with_percent_encoding() {
        let path = portal_uri_to_path("file:///tmp/my%20shot%231.png").expect("valid uri");
        assert_eq!(path, PathBuf::from("/tmp/my shot#1.png"));
    }

    #[test]
    fn rejects_non_file_or_malformed_uris() {
        assert!(portal_uri_to_path("https://example.com/shot.png").is_err());
        assert!(portal_uri_to_path("file://").is_err());
        assert!(portal_uri_to_path("file:///tmp/%2").is_err());
        assert!(portal_uri_to_path("file:///tmp/%ZZ.png").is_err());
    }

    #[test]
    fn rejects_empty_clipboard_images() {
        assert!(validate_clipboard_image(&RgbaImage::new(0, 0)).is_err());
        assert!(validate_clipboard_image(&RgbaImage::new(0, 10)).is_err());
        assert!(validate_clipboard_image(&RgbaImage::new(10, 0)).is_err());
        assert!(validate_clipboard_image(&RgbaImage::new(4, 4)).is_ok());
    }

    #[test]
    fn roundtrips_clipboard_payload() {
        let mut image = RgbaImage::new(2, 1);
        image.put_pixel(0, 0, image::Rgba([10, 20, 30, 255]));
        image.put_pixel(1, 0, image::Rgba([40, 50, 60, 200]));

        let encoded = encode_clipboard_payload(&image);
        let (width, height, bytes) = decode_clipboard_payload(&encoded).expect("valid payload");

        assert_eq!(width, 2);
        assert_eq!(height, 1);
        assert_eq!(bytes, image.as_raw().as_slice());
    }

    #[test]
    fn rejects_invalid_clipboard_payloads() {
        assert!(decode_clipboard_payload(&[]).is_err());
        assert!(decode_clipboard_payload(&[1, 0, 0, 0]).is_err());

        let mut empty_dim = Vec::new();
        empty_dim.extend_from_slice(&0u32.to_le_bytes());
        empty_dim.extend_from_slice(&2u32.to_le_bytes());
        assert!(decode_clipboard_payload(&empty_dim).is_err());

        let mut wrong_len = Vec::new();
        wrong_len.extend_from_slice(&2u32.to_le_bytes());
        wrong_len.extend_from_slice(&2u32.to_le_bytes());
        wrong_len.extend_from_slice(&[0u8; 4]);
        assert!(decode_clipboard_payload(&wrong_len).is_err());
    }

    #[test]
    fn converts_bgra_to_rgba_and_preserves_alpha() {
        let mut bytes = [
            10, 20, 200, 255, // B=10, G=20, R=200, A=255
            0, 128, 255, 64, // B=0, G=128, R=255, A=64
        ];
        crate::bgra_to_rgba(&mut bytes);
        assert_eq!(bytes, [200, 20, 10, 255, 255, 128, 0, 64]);
    }

    #[test]
    fn bgra_to_rgba_leaves_trailing_bytes_untouched() {
        let mut bytes = [1, 2, 3, 4, 9, 8];
        crate::bgra_to_rgba(&mut bytes);
        assert_eq!(bytes, [3, 2, 1, 4, 9, 8]);
    }

    #[test]
    fn validates_clipboard_text() {
        assert!(validate_clipboard_text("").is_err());
        assert!(validate_clipboard_text("/tmp/flashshot.png").is_ok());
        assert!(validate_clipboard_text("#22d3ee").is_ok());
    }
}
