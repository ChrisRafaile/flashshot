pub mod config;
pub mod ipc;

#[derive(Clone, Debug, PartialEq)]
pub struct MonitorInfo {
    pub id: String,
    pub x: i32,
    pub y: i32,
    pub pixel_width: u32,
    pub pixel_height: u32,
    pub scale_factor: f32,
}

impl MonitorInfo {
    /// Returns a finite, positive scale factor, defaulting to `1.0` for invalid values.
    pub fn normalized_scale_factor(&self) -> f32 {
        if self.scale_factor.is_finite() && self.scale_factor > 0.0 {
            self.scale_factor
        } else {
            1.0
        }
    }

    pub fn logical_size(&self) -> (f32, f32) {
        let scale = self.normalized_scale_factor();
        (
            self.pixel_width as f32 / scale,
            self.pixel_height as f32 / scale,
        )
    }

    pub fn contains_logical_point(&self, x: f32, y: f32) -> bool {
        if self.pixel_width == 0 || self.pixel_height == 0 {
            return false;
        }
        let (width, height) = self.logical_size();
        let left = self.x as f32;
        let top = self.y as f32;
        x >= left && y >= top && x < left + width && y < top + height
    }

    pub fn logical_to_pixel(&self, x: f32, y: f32) -> Option<(u32, u32)> {
        if !self.contains_logical_point(x, y) {
            return None;
        }
        let scale = self.normalized_scale_factor();
        let px = ((x - self.x as f32) * scale).floor().max(0.0) as u32;
        let py = ((y - self.y as f32) * scale).floor().max(0.0) as u32;
        Some((
            px.min(self.pixel_width.saturating_sub(1)),
            py.min(self.pixel_height.saturating_sub(1)),
        ))
    }

    pub fn pixel_to_logical(&self, px: u32, py: u32) -> Option<(f32, f32)> {
        if px >= self.pixel_width || py >= self.pixel_height {
            return None;
        }
        let scale = self.normalized_scale_factor();
        Some((
            self.x as f32 + px as f32 / scale,
            self.y as f32 + py as f32 / scale,
        ))
    }
}

/// Raw monitor geometry in OS physical virtual-desktop pixels (e.g. Windows `DEVMODEW` under `PerMonitorV2`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PhysicalMonitorRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale_factor: f32,
    pub is_primary: bool,
}

impl PhysicalMonitorRect {
    fn normalized_scale(&self) -> f32 {
        if self.scale_factor.is_finite() && self.scale_factor > 0.0 {
            self.scale_factor
        } else {
            1.0
        }
    }
}

/// Converts OS physical virtual-desktop monitor origins into logical `(x, y)` origins
/// compatible with `MonitorInfo` so mixed-DPI monitors align without gaps or overlap.
pub fn normalize_physical_monitors(monitors: &[PhysicalMonitorRect]) -> Vec<(i32, i32)> {
    const ADJACENCY_TOLERANCE: i64 = 2;

    if monitors.is_empty() {
        return Vec::new();
    }

    let anchor = monitors
        .iter()
        .position(|m| m.is_primary)
        .or_else(|| monitors.iter().position(|m| m.x == 0 && m.y == 0))
        .unwrap_or(0);

    let scales: Vec<f32> = monitors
        .iter()
        .map(PhysicalMonitorRect::normalized_scale)
        .collect();
    let log_w: Vec<f32> = monitors
        .iter()
        .zip(&scales)
        .map(|(m, &s)| m.width as f32 / s)
        .collect();
    let log_h: Vec<f32> = monitors
        .iter()
        .zip(&scales)
        .map(|(m, &s)| m.height as f32 / s)
        .collect();

    let mut placed: Vec<Option<(f32, f32)>> = vec![None; monitors.len()];
    placed[anchor] = Some((
        monitors[anchor].x as f32 / scales[anchor],
        monitors[anchor].y as f32 / scales[anchor],
    ));

    let mut queue = std::collections::VecDeque::new();
    queue.push_back(anchor);

    let align_x = |curr: usize, next: usize, curr_x: f32| -> f32 {
        let curr_left = monitors[curr].x as i64;
        let curr_right = curr_left + monitors[curr].width as i64;
        let next_left = monitors[next].x as i64;
        let next_right = next_left + monitors[next].width as i64;
        if (next_left - curr_left).abs() <= ADJACENCY_TOLERANCE {
            curr_x
        } else if (next_right - curr_right).abs() <= ADJACENCY_TOLERANCE {
            curr_x + log_w[curr] - log_w[next]
        } else {
            curr_x + (next_left - curr_left) as f32 / scales[curr]
        }
    };

    let align_y = |curr: usize, next: usize, curr_y: f32| -> f32 {
        let curr_top = monitors[curr].y as i64;
        let curr_bottom = curr_top + monitors[curr].height as i64;
        let next_top = monitors[next].y as i64;
        let next_bottom = next_top + monitors[next].height as i64;
        if (next_top - curr_top).abs() <= ADJACENCY_TOLERANCE {
            curr_y
        } else if (next_bottom - curr_bottom).abs() <= ADJACENCY_TOLERANCE {
            curr_y + log_h[curr] - log_h[next]
        } else {
            curr_y + (next_top - curr_top) as f32 / scales[curr]
        }
    };

    while let Some(curr) = queue.pop_front() {
        let Some((curr_x, curr_y)) = placed[curr] else {
            continue;
        };
        let curr_left = monitors[curr].x as i64;
        let curr_right = curr_left + monitors[curr].width as i64;
        let curr_top = monitors[curr].y as i64;
        let curr_bottom = curr_top + monitors[curr].height as i64;

        for next in 0..monitors.len() {
            if placed[next].is_some() {
                continue;
            }
            let next_left = monitors[next].x as i64;
            let next_right = next_left + monitors[next].width as i64;
            let next_top = monitors[next].y as i64;
            let next_bottom = next_top + monitors[next].height as i64;

            let v_overlap = next_top < curr_bottom && next_bottom > curr_top;
            let h_overlap = next_left < curr_right && next_right > curr_left;

            let pos = if (next_right - curr_left).abs() <= ADJACENCY_TOLERANCE && v_overlap {
                Some((curr_x - log_w[next], align_y(curr, next, curr_y)))
            } else if (next_left - curr_right).abs() <= ADJACENCY_TOLERANCE && v_overlap {
                Some((curr_x + log_w[curr], align_y(curr, next, curr_y)))
            } else if (next_bottom - curr_top).abs() <= ADJACENCY_TOLERANCE && h_overlap {
                Some((align_x(curr, next, curr_x), curr_y - log_h[next]))
            } else if (next_top - curr_bottom).abs() <= ADJACENCY_TOLERANCE && h_overlap {
                Some((align_x(curr, next, curr_x), curr_y + log_h[curr]))
            } else {
                None
            };

            if let Some(coords) = pos {
                placed[next] = Some(coords);
                queue.push_back(next);
            }
        }
    }

    let (anchor_x, anchor_y) = placed[anchor].unwrap_or((0.0, 0.0));
    placed
        .into_iter()
        .enumerate()
        .map(|(i, pos)| {
            let (x, y) = pos.unwrap_or_else(|| {
                (
                    anchor_x
                        + (monitors[i].x as i64 - monitors[anchor].x as i64) as f32
                            / scales[anchor],
                    anchor_y
                        + (monitors[i].y as i64 - monitors[anchor].y as i64) as f32
                            / scales[anchor],
                )
            });
            (x.round() as i32, y.round() as i32)
        })
        .collect()
}

/// Logical and canvas-pixel bounding box spanning a set of monitors.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VirtualBounds {
    pub min_x: f32,
    pub min_y: f32,
    pub max_x: f32,
    pub max_y: f32,
    pub max_scale: f32,
}

impl VirtualBounds {
    pub fn from_monitors(monitors: &[MonitorInfo]) -> Option<Self> {
        if monitors.is_empty() {
            return None;
        }
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        let mut max_scale = 1.0_f32;

        for monitor in monitors {
            let scale = monitor.normalized_scale_factor();
            let (lw, lh) = monitor.logical_size();
            let left = monitor.x as f32;
            let top = monitor.y as f32;
            min_x = min_x.min(left);
            min_y = min_y.min(top);
            max_x = max_x.max(left + lw);
            max_y = max_y.max(top + lh);
            max_scale = max_scale.max(scale);
        }

        Some(Self {
            min_x,
            min_y,
            max_x,
            max_y,
            max_scale,
        })
    }

    pub fn logical_width(&self) -> f32 {
        (self.max_x - self.min_x).max(0.0)
    }

    pub fn logical_height(&self) -> f32 {
        (self.max_y - self.min_y).max(0.0)
    }

    pub fn canvas_size(&self) -> (u32, u32) {
        (
            (self.logical_width() * self.max_scale).ceil().max(1.0) as u32,
            (self.logical_height() * self.max_scale).ceil().max(1.0) as u32,
        )
    }

    pub fn contains_logical_point(&self, x: f32, y: f32) -> bool {
        x >= self.min_x && y >= self.min_y && x < self.max_x && y < self.max_y
    }

    pub fn logical_to_canvas(&self, x: f32, y: f32) -> (f32, f32) {
        (
            (x - self.min_x) * self.max_scale,
            (y - self.min_y) * self.max_scale,
        )
    }

    pub fn canvas_to_logical(&self, cx: f32, cy: f32) -> (f32, f32) {
        (
            self.min_x + cx / self.max_scale,
            self.min_y + cy / self.max_scale,
        )
    }

    /// Computes destination pixel bounds for `monitor` inside a canvas sized by `canvas_size()`.
    /// Uses rounded edges so adjacent mixed-DPI monitors meet without drift or gaps.
    pub fn monitor_canvas_rect(&self, monitor: &MonitorInfo) -> CaptureRegion {
        let (lw, lh) = monitor.logical_size();
        let left_px = ((monitor.x as f32 - self.min_x) * self.max_scale).round();
        let top_px = ((monitor.y as f32 - self.min_y) * self.max_scale).round();
        let right_px = ((monitor.x as f32 + lw - self.min_x) * self.max_scale).round();
        let bottom_px = ((monitor.y as f32 + lh - self.min_y) * self.max_scale).round();
        CaptureRegion {
            x: left_px,
            y: top_px,
            width: (right_px - left_px).max(1.0),
            height: (bottom_px - top_px).max(1.0),
        }
    }
}

/// Maps a logical virtual-desktop coordinate to `(monitor_index, pixel_x, pixel_y)`.
pub fn map_logical_to_monitor_pixel(
    monitors: &[MonitorInfo],
    x: f32,
    y: f32,
) -> Option<(usize, u32, u32)> {
    monitors.iter().enumerate().find_map(|(index, monitor)| {
        monitor
            .logical_to_pixel(x, y)
            .map(|(px, py)| (index, px, py))
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CaptureRegion {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl CaptureRegion {
    pub fn from_points(start: (f32, f32), end: (f32, f32)) -> Self {
        Self {
            x: start.0.min(end.0),
            y: start.1.min(end.1),
            width: (end.0 - start.0).abs(),
            height: (end.1 - start.1).abs(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Annotation {
    Arrow { from: (f32, f32), to: (f32, f32) },
    Rectangle(CaptureRegion),
    Ellipse(CaptureRegion),
    Text { at: (f32, f32), text: String },
    Pen { points: Vec<(f32, f32)> },
    Highlighter { points: Vec<(f32, f32)> },
    Step { at: (f32, f32), number: u32 },
    Pixelate(CaptureRegion),
    Blur(CaptureRegion),
    Censor(CaptureRegion),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    #[default]
    Select,
    Arrow,
    Rectangle,
    Ellipse,
    Text,
    Pen,
    Highlighter,
    Step,
    Pixelate,
    Blur,
    Censor,
}

/// Axis-aligned pixel rectangle parsed from `x,y,w,h`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelRegion {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// Parses a region string in `x,y,w,h` format.
///
/// `x` and `y` may be negative integers; `w` and `h` must be strictly positive.
pub fn parse_region(input: &str) -> Result<PixelRegion, String> {
    let parts: Vec<&str> = input.split(',').map(str::trim).collect();
    if parts.len() != 4 {
        return Err(format!("invalid region '{input}': expected x,y,w,h"));
    }
    let x = parts[0]
        .parse::<i32>()
        .map_err(|_| format!("invalid region x coordinate '{}'", parts[0]))?;
    let y = parts[1]
        .parse::<i32>()
        .map_err(|_| format!("invalid region y coordinate '{}'", parts[1]))?;
    let width = parts[2]
        .parse::<u32>()
        .map_err(|_| format!("invalid region width '{}'", parts[2]))?;
    let height = parts[3]
        .parse::<u32>()
        .map_err(|_| format!("invalid region height '{}'", parts[3]))?;
    if width == 0 || height == 0 {
        return Err("region width and height must be greater than zero".into());
    }
    Ok(PixelRegion {
        x,
        y,
        width,
        height,
    })
}

/// Crops an RGBA8 pixel buffer to the intersection of `region` with `[0..src_width, 0..src_height]`.
pub fn crop_rgba(
    src_width: u32,
    src_height: u32,
    src: &[u8],
    region: PixelRegion,
) -> Result<(u32, u32, Vec<u8>), String> {
    let expected = (src_width as usize)
        .checked_mul(src_height as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| "source image dimensions overflow".to_string())?;
    if src.len() < expected {
        return Err("source RGBA buffer is smaller than declared dimensions".into());
    }

    let x0 = region.x.max(0) as i64;
    let y0 = region.y.max(0) as i64;
    let x1 = (region.x as i64 + region.width as i64).min(src_width as i64);
    let y1 = (region.y as i64 + region.height as i64).min(src_height as i64);
    if x1 <= x0 || y1 <= y0 {
        return Err("region does not intersect the captured desktop".into());
    }

    let out_w = (x1 - x0) as u32;
    let out_h = (y1 - y0) as u32;
    let row_bytes = (out_w as usize) * 4;
    let src_stride = (src_width as usize) * 4;
    let mut out = vec![0u8; row_bytes * (out_h as usize)];

    for row in 0..out_h as usize {
        let src_start = ((y0 as usize) + row) * src_stride + (x0 as usize) * 4;
        let dst_start = row * row_bytes;
        out[dst_start..dst_start + row_bytes]
            .copy_from_slice(&src[src_start..src_start + row_bytes]);
    }

    Ok((out_w, out_h, out))
}

/// Escapes a string for safe embedding inside a JSON double-quoted string.
pub fn json_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out
}

fn format_json_float(value: f32) -> String {
    if value.is_finite() {
        let s = format!("{value:.4}");
        let trimmed = s.trim_end_matches('0').trim_end_matches('.');
        if trimmed.is_empty() || trimmed == "-0" {
            "0".into()
        } else {
            trimmed.into()
        }
    } else {
        "1".into()
    }
}

/// Formats structured JSON metadata for a completed capture.
pub fn format_capture_json(
    path: Option<&str>,
    width: u32,
    height: u32,
    scale_factor: f32,
    clipboard: bool,
) -> String {
    let path_json = match path {
        Some(p) => format!("\"{}\"", json_escape(p)),
        None => "null".into(),
    };
    format!(
        "{{\"path\":{path_json},\"width\":{width},\"height\":{height},\"format\":\"png\",\"scale_factor\":{},\"clipboard\":{clipboard}}}",
        format_json_float(scale_factor)
    )
}

/// Formats a JSON array describing connected monitors.
pub fn format_monitors_json(monitors: &[MonitorInfo]) -> String {
    let mut out = String::from("[");
    for (idx, m) in monitors.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        let scale = m.normalized_scale_factor();
        let (lw, lh) = m.logical_size();
        out.push_str(&format!(
            "{{\"id\":\"{}\",\"x\":{},\"y\":{},\"pixel_width\":{},\"pixel_height\":{},\"logical_width\":{},\"logical_height\":{},\"scale_factor\":{}}}",
            json_escape(&m.id),
            m.x,
            m.y,
            m.pixel_width,
            m.pixel_height,
            format_json_float(lw),
            format_json_float(lh),
            format_json_float(scale)
        ));
    }
    out.push(']');
    out
}

/// Encodes an RGBA8 pixel buffer as a valid PNG image using pure `std`.
pub fn encode_png_rgba(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 {
        return Err("cannot encode empty image".into());
    }
    let row_bytes = (width as usize)
        .checked_mul(4)
        .ok_or_else(|| "image width overflows".to_string())?;
    let expected = row_bytes
        .checked_mul(height as usize)
        .ok_or_else(|| "image dimensions overflow".to_string())?;
    if rgba.len() < expected {
        return Err("RGBA buffer is smaller than declared dimensions".into());
    }

    // Build filtered scanlines (filter type 0 = None).
    let raw_len = (row_bytes + 1) * (height as usize);
    let mut raw = Vec::with_capacity(raw_len);
    for y in 0..height as usize {
        raw.push(0u8);
        let start = y * row_bytes;
        raw.extend_from_slice(&rgba[start..start + row_bytes]);
    }

    // Wrap raw scanlines in a zlib stream with stored DEFLATE blocks (RFC 1950/1951).
    let adler = adler32(&raw);
    let num_blocks = raw.len().div_ceil(65535);
    let mut zlib = Vec::with_capacity(2 + raw.len() + num_blocks * 5 + 4);
    zlib.push(0x78); // CMF: DEFLATE, 32K window
    zlib.push(0x01); // FLG: no dict, check bits valid

    let mut offset = 0usize;
    while offset < raw.len() {
        let end = (offset + 65535).min(raw.len());
        let chunk = &raw[offset..end];
        let is_final = end == raw.len();
        let len = chunk.len() as u16;
        let nlen = !len;
        zlib.push(if is_final { 0x01 } else { 0x00 });
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&nlen.to_le_bytes());
        zlib.extend_from_slice(chunk);
        offset = end;
    }
    zlib.extend_from_slice(&adler.to_be_bytes());

    let mut png = Vec::with_capacity(8 + 25 + 12 + zlib.len() + 12);
    png.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);

    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr[8] = 8; // bit depth
    ihdr[9] = 6; // color type RGBA
    ihdr[10] = 0; // compression method
    ihdr[11] = 0; // filter method
    ihdr[12] = 0; // interlace method
    write_png_chunk(&mut png, b"IHDR", &ihdr);
    write_png_chunk(&mut png, b"IDAT", &zlib);
    write_png_chunk(&mut png, b"IEND", &[]);
    Ok(png)
}

fn write_png_chunk(out: &mut Vec<u8>, chunk_type: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(chunk_type);
    out.extend_from_slice(data);
    let mut crc = 0xffff_ffff_u32;
    crc = crc32_update(crc, chunk_type);
    crc = crc32_update(crc, data);
    out.extend_from_slice(&(!crc).to_be_bytes());
}

fn crc32_update(mut crc: u32, data: &[u8]) -> u32 {
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ 0xedb8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    crc
}

fn adler32(data: &[u8]) -> u32 {
    const MOD_ADLER: u32 = 65521;
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for &byte in data {
        a = (a + byte as u32) % MOD_ADLER;
        b = (b + a) % MOD_ADLER;
    }
    (b << 16) | a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_logical_coordinates_using_monitor_scale() {
        let monitor = MonitorInfo {
            id: "secondary".into(),
            x: -1280,
            y: 0,
            pixel_width: 2560,
            pixel_height: 1440,
            scale_factor: 2.0,
        };
        assert_eq!(monitor.logical_size(), (1280.0, 720.0));
        assert_eq!(monitor.logical_to_pixel(-640.0, 360.0), Some((1280, 720)));
        assert_eq!(monitor.logical_to_pixel(0.0, 10.0), None);
        assert_eq!(monitor.pixel_to_logical(1280, 720), Some((-640.0, 360.0)));
        assert_eq!(monitor.pixel_to_logical(2560, 0), None);
    }

    #[test]
    fn sanitizes_invalid_scale_factors() {
        for bad in [0.0_f32, -1.5, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let monitor = MonitorInfo {
                id: "bad".into(),
                x: 0,
                y: 0,
                pixel_width: 1920,
                pixel_height: 1080,
                scale_factor: bad,
            };
            assert_eq!(monitor.normalized_scale_factor(), 1.0);
            assert_eq!(monitor.logical_size(), (1920.0, 1080.0));
        }
    }

    #[test]
    fn normalizes_zephyrus_duo_stacked_mixed_dpi_layout() {
        // Primary 2560x1600 @ 150%, ScreenPad Plus 3840x1100 @ 200% directly below.
        let raw = vec![
            PhysicalMonitorRect {
                x: 0,
                y: 0,
                width: 2560,
                height: 1600,
                scale_factor: 1.5,
                is_primary: true,
            },
            PhysicalMonitorRect {
                x: 0,
                y: 1600,
                width: 3840,
                height: 1100,
                scale_factor: 2.0,
                is_primary: false,
            },
        ];

        let origins = normalize_physical_monitors(&raw);
        assert_eq!(origins, vec![(0, 0), (0, 1067)]);

        let monitors: Vec<MonitorInfo> = raw
            .iter()
            .zip(origins)
            .enumerate()
            .map(|(i, (r, (x, y)))| MonitorInfo {
                id: format!("m{i}"),
                x,
                y,
                pixel_width: r.width,
                pixel_height: r.height,
                scale_factor: r.scale_factor,
            })
            .collect();

        let bounds = VirtualBounds::from_monitors(&monitors).expect("bounds");
        assert_eq!(bounds.max_scale, 2.0);
        assert_eq!(bounds.min_x, 0.0);
        assert_eq!(bounds.min_y, 0.0);

        let primary_rect = bounds.monitor_canvas_rect(&monitors[0]);
        let secondary_rect = bounds.monitor_canvas_rect(&monitors[1]);
        let (canvas_w, canvas_h) = bounds.canvas_size();

        assert_eq!(primary_rect.x, 0.0);
        assert_eq!(primary_rect.y, 0.0);
        assert_eq!(secondary_rect.x, 0.0);
        // No overlap or clipping on the bottom edge of the unified canvas.
        assert!(secondary_rect.y >= primary_rect.y + primary_rect.height - 1.0);
        assert!(secondary_rect.x + secondary_rect.width <= canvas_w as f32);
        assert!(secondary_rect.y + secondary_rect.height <= canvas_h as f32);
    }

    #[test]
    fn normalizes_negative_x_and_y_offsets_across_mixed_dpis() {
        let raw = vec![
            PhysicalMonitorRect {
                x: -1920,
                y: 0,
                width: 1920,
                height: 1080,
                scale_factor: 1.0,
                is_primary: false,
            },
            PhysicalMonitorRect {
                x: 0,
                y: 0,
                width: 2560,
                height: 1600,
                scale_factor: 1.5,
                is_primary: true,
            },
            PhysicalMonitorRect {
                x: 0,
                y: -1440,
                width: 2560,
                height: 1440,
                scale_factor: 1.25,
                is_primary: false,
            },
        ];

        let origins = normalize_physical_monitors(&raw);
        // Left monitor ends exactly at x=0; top monitor ends exactly at y=0.
        assert_eq!(origins, vec![(-1920, 0), (0, 0), (0, -1152)]);

        let monitors: Vec<MonitorInfo> = raw
            .iter()
            .zip(origins)
            .enumerate()
            .map(|(i, (r, (x, y)))| MonitorInfo {
                id: format!("m{i}"),
                x,
                y,
                pixel_width: r.width,
                pixel_height: r.height,
                scale_factor: r.scale_factor,
            })
            .collect();

        let bounds = VirtualBounds::from_monitors(&monitors).expect("bounds");
        assert_eq!(bounds.min_x, -1920.0);
        assert_eq!(bounds.min_y, -1152.0);
        assert_eq!(bounds.max_scale, 1.5);

        // Verify left/primary and top/primary share exact canvas edges.
        let left_rect = bounds.monitor_canvas_rect(&monitors[0]);
        let primary_rect = bounds.monitor_canvas_rect(&monitors[1]);
        let top_rect = bounds.monitor_canvas_rect(&monitors[2]);
        assert_eq!(left_rect.x + left_rect.width, primary_rect.x);
        assert_eq!(top_rect.y + top_rect.height, primary_rect.y);

        // Round-trip logical <-> canvas coordinates.
        let (cx, cy) = bounds.logical_to_canvas(-960.0, -576.0);
        let (lx, ly) = bounds.canvas_to_logical(cx, cy);
        assert!((lx - (-960.0)).abs() < 1e-3);
        assert!((ly - (-576.0)).abs() < 1e-3);
    }

    #[test]
    fn maps_points_across_mixed_dpi_monitors_without_out_of_bounds_pixels() {
        let monitors = vec![
            MonitorInfo {
                id: "left-125".into(),
                x: -1536,
                y: 0,
                pixel_width: 1920,
                pixel_height: 1080,
                scale_factor: 1.25,
            },
            MonitorInfo {
                id: "primary-175".into(),
                x: 0,
                y: 0,
                pixel_width: 2560,
                pixel_height: 1600,
                scale_factor: 1.75,
            },
        ];

        assert_eq!(
            map_logical_to_monitor_pixel(&monitors, -1536.0, 0.0),
            Some((0, 0, 0))
        );
        assert_eq!(
            map_logical_to_monitor_pixel(&monitors, -0.001, 863.999),
            Some((0, 1919, 1079))
        );
        assert_eq!(
            map_logical_to_monitor_pixel(&monitors, 0.0, 0.0),
            Some((1, 0, 0))
        );

        let (lw, lh) = monitors[1].logical_size();
        let (idx, px, py) =
            map_logical_to_monitor_pixel(&monitors, lw - 0.001, lh - 0.001).expect("inside");
        assert_eq!(idx, 1);
        assert!(px < monitors[1].pixel_width);
        assert!(py < monitors[1].pixel_height);
    }

    #[test]
    fn virtual_bounds_returns_none_for_empty_monitor_list() {
        assert_eq!(VirtualBounds::from_monitors(&[]), None);
        assert!(normalize_physical_monitors(&[]).is_empty());
    }

    #[test]
    fn region_normalizes_drag_in_either_direction() {
        assert_eq!(
            CaptureRegion::from_points((80.0, 50.0), (10.0, 20.0)),
            CaptureRegion {
                x: 10.0,
                y: 20.0,
                width: 70.0,
                height: 30.0,
            }
        );
    }

    #[test]
    fn parses_valid_and_rejects_invalid_pixel_regions() {
        assert_eq!(
            parse_region("10,20,300,200"),
            Ok(PixelRegion {
                x: 10,
                y: 20,
                width: 300,
                height: 200,
            })
        );
        assert_eq!(
            parse_region(" -100 , 0 , 640 , 480 "),
            Ok(PixelRegion {
                x: -100,
                y: 0,
                width: 640,
                height: 480,
            })
        );
        assert!(parse_region("0,0,0,100").is_err());
        assert!(parse_region("0,0,100,0").is_err());
        assert!(parse_region("0,0,-10,100").is_err());
        assert!(parse_region("0,0,100").is_err());
        assert!(parse_region("a,b,c,d").is_err());
    }

    #[test]
    fn crops_rgba_and_clamps_negative_origins() {
        // 2x2 image: [R, G; B, W]
        let src = vec![
            255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
        ];
        let (w, h, cropped) = crop_rgba(
            2,
            2,
            &src,
            PixelRegion {
                x: 1,
                y: 0,
                width: 1,
                height: 2,
            },
        )
        .expect("crop");
        assert_eq!((w, h), (1, 2));
        assert_eq!(cropped, vec![0, 255, 0, 255, 255, 255, 255, 255]);

        let (cw, ch, clamped) = crop_rgba(
            2,
            2,
            &src,
            PixelRegion {
                x: -1,
                y: -1,
                width: 2,
                height: 2,
            },
        )
        .expect("clamped crop");
        assert_eq!((cw, ch), (1, 1));
        assert_eq!(clamped, vec![255, 0, 0, 255]);

        assert!(crop_rgba(
            2,
            2,
            &src,
            PixelRegion {
                x: 10,
                y: 10,
                width: 5,
                height: 5,
            }
        )
        .is_err());
    }

    #[test]
    fn escapes_and_formats_capture_and_monitor_json() {
        assert_eq!(
            json_escape("C:\\Users\\a\"b\n\t\x01"),
            "C:\\\\Users\\\\a\\\"b\\n\\t\\u0001"
        );
        assert_eq!(
            format_capture_json(Some("/tmp/a\"b.png"), 1920, 1080, 1.5, true),
            "{\"path\":\"/tmp/a\\\"b.png\",\"width\":1920,\"height\":1080,\"format\":\"png\",\"scale_factor\":1.5,\"clipboard\":true}"
        );
        assert_eq!(
            format_capture_json(None, 800, 600, 1.0, false),
            "{\"path\":null,\"width\":800,\"height\":600,\"format\":\"png\",\"scale_factor\":1,\"clipboard\":false}"
        );
        let json = format_monitors_json(&[MonitorInfo {
            id: "DP-1".into(),
            x: 0,
            y: 0,
            pixel_width: 2560,
            pixel_height: 1600,
            scale_factor: 2.0,
        }]);
        assert!(json.contains("\"id\":\"DP-1\""));
        assert!(json.contains("\"logical_width\":1280"));
        assert!(json.contains("\"logical_height\":800"));
        assert!(json.contains("\"scale_factor\":2"));
    }

    #[test]
    fn encodes_valid_png_signature_and_chunks() {
        let rgba = [255, 0, 0, 255, 0, 255, 0, 255];
        let png = encode_png_rgba(2, 1, &rgba).expect("png");
        assert_eq!(&png[0..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
        assert_eq!(&png[12..16], b"IHDR");
        assert_eq!(&png[png.len() - 8..png.len() - 4], b"IEND");
        assert!(encode_png_rgba(0, 1, &rgba).is_err());
        assert!(encode_png_rgba(2, 2, &rgba).is_err());
    }

    #[test]
    fn computes_virtual_bounds_for_asymmetric_stacked_monitors() {
        let monitors = [
            MonitorInfo {
                id: "primary".into(),
                x: 0,
                y: 0,
                pixel_width: 2560,
                pixel_height: 1600,
                scale_factor: 1.5,
            },
            MonitorInfo {
                id: "screenpad".into(),
                x: 0,
                y: 1067,
                pixel_width: 3840,
                pixel_height: 1100,
                scale_factor: 1.5,
            },
        ];
        let bounds = VirtualBounds::from_monitors(&monitors).expect("bounds");
        assert_eq!(bounds.min_x, 0.0);
        assert_eq!(bounds.min_y, 0.0);
        assert!((bounds.logical_width() - 2560.0).abs() < 0.5);
        assert!((bounds.logical_height() - 1800.33).abs() < 0.5);
        assert_eq!(bounds.max_scale, 1.5);
        let (cw, ch) = bounds.canvas_size();
        assert_eq!(cw, 3840);
        assert!((ch as i32 - 2700).abs() <= 1);
    }
}
