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
    pub fn logical_size(&self) -> (f32, f32) {
        let scale = self.scale_factor.max(f32::EPSILON);
        (
            self.pixel_width as f32 / scale,
            self.pixel_height as f32 / scale,
        )
    }

    pub fn contains_logical_point(&self, x: f32, y: f32) -> bool {
        let (width, height) = self.logical_size();
        let left = self.x as f32;
        let top = self.y as f32;
        x >= left && y >= top && x < left + width && y < top + height
    }

    pub fn logical_to_pixel(&self, x: f32, y: f32) -> Option<(u32, u32)> {
        if !self.contains_logical_point(x, y) {
            return None;
        }
        let scale = self.scale_factor.max(f32::EPSILON);
        Some((
            ((x - self.x as f32) * scale).floor() as u32,
            ((y - self.y as f32) * scale).floor() as u32,
        ))
    }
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
    Text { at: (f32, f32), text: String },
    Pixelate(CaptureRegion),
    Censor(CaptureRegion),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    #[default]
    Select,
    Arrow,
    Rectangle,
    Text,
    Pixelate,
    Censor,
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
}
