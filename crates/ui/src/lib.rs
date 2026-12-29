use eframe::egui;
use flashshot_core::{Annotation, CaptureRegion, Tool};
use flashshot_platform::{ClipboardBackend, MonitorCapture, SystemClipboard};
use image::{imageops, RgbaImage};

pub fn launch(monitors: Vec<MonitorCapture>) -> eframe::Result {
    let image = stitch_monitors(&monitors);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_fullscreen(true)
            .with_decorations(false),
        ..Default::default()
    };
    eframe::run_native(
        "flashshot",
        options,
        Box::new(move |_cc| Ok(Box::new(Overlay::new(image)))),
    )
}

fn stitch_monitors(monitors: &[MonitorCapture]) -> RgbaImage {
    if monitors.is_empty() {
        return RgbaImage::new(1, 1);
    }
    let scale = monitors
        .iter()
        .map(|monitor| monitor.info.scale_factor)
        .fold(1.0_f32, f32::max);
    let left = monitors
        .iter()
        .map(|m| m.info.x as f32)
        .fold(f32::INFINITY, f32::min);
    let top = monitors
        .iter()
        .map(|m| m.info.y as f32)
        .fold(f32::INFINITY, f32::min);
    let right = monitors
        .iter()
        .map(|m| m.info.x as f32 + m.info.pixel_width as f32 / m.info.scale_factor.max(1.0))
        .fold(f32::NEG_INFINITY, f32::max);
    let bottom = monitors
        .iter()
        .map(|m| m.info.y as f32 + m.info.pixel_height as f32 / m.info.scale_factor.max(1.0))
        .fold(f32::NEG_INFINITY, f32::max);
    let mut canvas = RgbaImage::new(
        ((right - left) * scale).ceil().max(1.0) as u32,
        ((bottom - top) * scale).ceil().max(1.0) as u32,
    );
    for monitor in monitors {
        let factor = scale / monitor.info.scale_factor.max(1.0);
        let x = ((monitor.info.x as f32 - left) * scale).round() as i64;
        let y = ((monitor.info.y as f32 - top) * scale).round() as i64;
        let width = (monitor.image.width() as f32 * factor).round().max(1.0) as u32;
        let height = (monitor.image.height() as f32 * factor).round().max(1.0) as u32;
        let resized = imageops::resize(
            &monitor.image,
            width,
            height,
            imageops::FilterType::Lanczos3,
        );
        imageops::overlay(&mut canvas, &resized, x, y);
    }
    canvas
}

struct Overlay {
    image: RgbaImage,
    texture: Option<egui::TextureHandle>,
    tool: Tool,
    selection: Option<CaptureRegion>,
    drag_start: Option<(f32, f32)>,
    annotations: Vec<Annotation>,
    text_input: String,
    clipboard: SystemClipboard,
    finished: bool,
    status: Option<String>,
}

impl Overlay {
    fn new(image: RgbaImage) -> Self {
        Self {
            image,
            texture: None,
            tool: Tool::Select,
            selection: None,
            drag_start: None,
            annotations: Vec::new(),
            text_input: "Text".into(),
            clipboard: SystemClipboard::default(),
            finished: false,
            status: None,
        }
    }

    fn export_image(&self) -> RgbaImage {
        let mut output = self.image.clone();
        for annotation in &self.annotations {
            match annotation {
                Annotation::Pixelate(region) => apply_pixelate(&mut output, *region),
                Annotation::Censor(region) => fill_region(&mut output, *region, [0, 0, 0, 255]),
                Annotation::Rectangle(region) => {
                    outline_region(&mut output, *region, [255, 0, 0, 255])
                }
                Annotation::Arrow { from, to } => {
                    draw_line(&mut output, *from, *to, [255, 0, 0, 255])
                }
                Annotation::Text { at, text } => draw_text(&mut output, *at, text),
            }
        }
        let Some(region) = self.selection else {
            return output;
        };
        let x = region.x.floor().max(0.0) as u32;
        let y = region.y.floor().max(0.0) as u32;
        let right = (region.x + region.width).ceil().max(0.0) as u32;
        let bottom = (region.y + region.height).ceil().max(0.0) as u32;
        let x = x.min(output.width().saturating_sub(1));
        let y = y.min(output.height().saturating_sub(1));
        let width = right.min(output.width()).saturating_sub(x).max(1);
        let height = bottom.min(output.height()).saturating_sub(y).max(1);
        imageops::crop_imm(&output, x, y, width, height).to_image()
    }

    fn finish(&mut self, ctx: &egui::Context, save: bool) {
        if save {
            match self.export_image().save("flashshot.png") {
                Ok(()) => self.status = Some("Saved flashshot.png".into()),
                Err(error) => self.status = Some(format!("Save failed: {error}")),
            }
        } else {
            match self.clipboard.copy_image(&self.export_image()) {
                Ok(()) => self.status = Some("Copied selection".into()),
                Err(error) => self.status = Some(format!("Copy failed: {error}")),
            }
        }
        self.finished = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    fn image_point(&self, pos: egui::Pos2, rect: egui::Rect) -> (f32, f32) {
        let x = ((pos.x - rect.left()) / rect.width() * self.image.width() as f32)
            .clamp(0.0, self.image.width() as f32);
        let y = ((pos.y - rect.top()) / rect.height() * self.image.height() as f32)
            .clamp(0.0, self.image.height() as f32);
        (x, y)
    }
}

impl eframe::App for Overlay {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if self.finished {
            return;
        }
        ctx.input(|input| {
            if input.key_pressed(egui::Key::Escape) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else if input.key_pressed(egui::Key::Enter) {
                self.finish(&ctx, false);
            } else if input.modifiers.ctrl && input.key_pressed(egui::Key::C) {
                self.finish(&ctx, false);
            } else if input.modifiers.ctrl && input.key_pressed(egui::Key::S) {
                self.finish(&ctx, true);
            }
        });

        ui.horizontal(|ui| {
            ui.label("Flashshot");
            ui.text_edit_singleline(&mut self.text_input);
            for (tool, label) in [
                (Tool::Select, "Select"),
                (Tool::Arrow, "Arrow"),
                (Tool::Rectangle, "Rectangle"),
                (Tool::Text, "Text"),
                (Tool::Pixelate, "Pixelate"),
                (Tool::Censor, "Censor"),
            ] {
                if ui.selectable_label(self.tool == tool, label).clicked() {
                    self.tool = tool;
                }
            }
            if ui.button("Copy / Enter").clicked() {
                self.finish(&ctx, false);
            }
            if ui.button("Save / Ctrl+S").clicked() {
                self.finish(&ctx, true);
            }
            if ui.button("Cancel / Esc").clicked() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            if let Some(status) = &self.status {
                ui.label(status);
            }
        });

        let available = ui.available_size();
        let (response, painter) = ui.allocate_painter(available, egui::Sense::click_and_drag());
        let rect = response.rect;
        if self.texture.is_none() {
            let color = egui::ColorImage::from_rgba_unmultiplied(
                [self.image.width() as usize, self.image.height() as usize],
                self.image.as_raw(),
            );
            self.texture = Some(ctx.load_texture("capture", color, egui::TextureOptions::LINEAR));
        }
        if let Some(texture) = &self.texture {
            painter.image(
                texture.id(),
                rect,
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
        }

        if response.drag_started() {
            self.drag_start = response
                .interact_pointer_pos()
                .map(|pos| self.image_point(pos, rect));
        }
        if response.drag_stopped() {
            if let (Some(start), Some(pos)) =
                (self.drag_start.take(), response.interact_pointer_pos())
            {
                let end = self.image_point(pos, rect);
                let region = CaptureRegion::from_points(start, end);
                match self.tool {
                    Tool::Select => self.selection = Some(region),
                    Tool::Arrow => self.annotations.push(Annotation::Arrow {
                        from: start,
                        to: end,
                    }),
                    Tool::Rectangle => self.annotations.push(Annotation::Rectangle(region)),
                    Tool::Text => self.annotations.push(Annotation::Text {
                        at: start,
                        text: self.text_input.clone(),
                    }),
                    Tool::Pixelate => self.annotations.push(Annotation::Pixelate(region)),
                    Tool::Censor => self.annotations.push(Annotation::Censor(region)),
                }
            }
        }

        if let Some(selection) = self.selection {
            let min = egui::pos2(
                rect.left() + selection.x / self.image.width() as f32 * rect.width(),
                rect.top() + selection.y / self.image.height() as f32 * rect.height(),
            );
            let max = egui::pos2(
                rect.left()
                    + (selection.x + selection.width) / self.image.width() as f32 * rect.width(),
                rect.top()
                    + (selection.y + selection.height) / self.image.height() as f32 * rect.height(),
            );
            painter.rect_stroke(
                egui::Rect::from_min_max(min, max),
                0.0,
                egui::Stroke::new(2.0, egui::Color32::LIGHT_BLUE),
                egui::StrokeKind::Inside,
            );
        }
        for annotation in &self.annotations {
            paint_annotation(&painter, rect, &self.image, annotation);
        }
    }
}

fn paint_annotation(
    painter: &egui::Painter,
    rect: egui::Rect,
    image: &RgbaImage,
    annotation: &Annotation,
) {
    let point = |(x, y): (f32, f32)| {
        egui::pos2(
            rect.left() + x / image.width() as f32 * rect.width(),
            rect.top() + y / image.height() as f32 * rect.height(),
        )
    };
    let box_rect = |region: &CaptureRegion| {
        egui::Rect::from_min_max(
            point((region.x, region.y)),
            point((region.x + region.width, region.y + region.height)),
        )
    };
    match annotation {
        Annotation::Arrow { from, to } => {
            painter.arrow(
                point(*from),
                point(*to) - point(*from),
                egui::Stroke::new(3.0, egui::Color32::RED),
            );
        }
        Annotation::Rectangle(region) => {
            painter.rect_stroke(
                box_rect(region),
                0.0,
                egui::Stroke::new(3.0, egui::Color32::RED),
                egui::StrokeKind::Inside,
            );
        }
        Annotation::Text { at, text } => {
            painter.text(
                point(*at),
                egui::Align2::LEFT_TOP,
                text,
                egui::FontId::proportional(24.0),
                egui::Color32::RED,
            );
        }
        Annotation::Pixelate(region) => {
            painter.rect_filled(
                box_rect(region),
                0.0,
                egui::Color32::from_rgba_unmultiplied(80, 80, 80, 190),
            );
        }
        Annotation::Censor(region) => {
            painter.rect_filled(box_rect(region), 0.0, egui::Color32::BLACK);
        }
    }
}

fn apply_pixelate(image: &mut RgbaImage, region: CaptureRegion) {
    let x = region.x.max(0.0) as u32;
    let y = region.y.max(0.0) as u32;
    let width = (region.width as u32).min(image.width().saturating_sub(x));
    let height = (region.height as u32).min(image.height().saturating_sub(y));
    if width == 0 || height == 0 {
        return;
    }
    let crop = imageops::crop_imm(image, x, y, width, height).to_image();
    let tiny = imageops::resize(
        &crop,
        (width / 12).max(1),
        (height / 12).max(1),
        imageops::FilterType::Nearest,
    );
    let mosaic = imageops::resize(&tiny, width, height, imageops::FilterType::Nearest);
    imageops::replace(image, &mosaic, x as i64, y as i64);
}

fn fill_region(image: &mut RgbaImage, region: CaptureRegion, color: [u8; 4]) {
    let x = (region.x.floor().max(0.0) as u32).min(image.width());
    let y = (region.y.floor().max(0.0) as u32).min(image.height());
    let right = ((region.x + region.width).ceil().max(0.0) as u32).min(image.width());
    let bottom = ((region.y + region.height).ceil().max(0.0) as u32).min(image.height());
    for py in y..bottom {
        for px in x..right {
            image.put_pixel(px, py, image::Rgba(color));
        }
    }
}

fn draw_text(image: &mut RgbaImage, at: (f32, f32), text: &str) {
    const SCALE: f32 = 3.0;
    for (index, character) in text.chars().enumerate() {
        let rows = glyph(character.to_ascii_uppercase());
        let origin_x = at.0 + index as f32 * 18.0;
        for (row, bits) in rows.into_iter().enumerate() {
            for column in 0..5 {
                if bits & (1 << (4 - column)) != 0 {
                    fill_region(
                        image,
                        CaptureRegion {
                            x: origin_x + column as f32 * SCALE,
                            y: at.1 + row as f32 * SCALE,
                            width: SCALE,
                            height: SCALE,
                        },
                        [255, 0, 0, 255],
                    );
                }
            }
        }
    }
}

fn glyph(character: char) -> [u8; 7] {
    match character {
        'A' => [14, 17, 17, 31, 17, 17, 17],
        'B' => [30, 17, 17, 30, 17, 17, 30],
        'C' => [14, 17, 16, 16, 16, 17, 14],
        'D' => [30, 17, 17, 17, 17, 17, 30],
        'E' => [31, 16, 16, 30, 16, 16, 31],
        'F' => [31, 16, 16, 30, 16, 16, 16],
        'G' => [14, 17, 16, 23, 17, 17, 15],
        'H' => [17, 17, 17, 31, 17, 17, 17],
        'I' => [14, 4, 4, 4, 4, 4, 14],
        'J' => [7, 2, 2, 2, 18, 18, 12],
        'K' => [17, 18, 20, 24, 20, 18, 17],
        'L' => [16, 16, 16, 16, 16, 16, 31],
        'M' => [17, 27, 21, 21, 17, 17, 17],
        'N' => [17, 25, 21, 19, 17, 17, 17],
        'O' => [14, 17, 17, 17, 17, 17, 14],
        'P' => [30, 17, 17, 30, 16, 16, 16],
        'Q' => [14, 17, 17, 17, 21, 18, 13],
        'R' => [30, 17, 17, 30, 20, 18, 17],
        'S' => [15, 16, 16, 14, 1, 1, 30],
        'T' => [31, 4, 4, 4, 4, 4, 4],
        'U' => [17, 17, 17, 17, 17, 17, 14],
        'V' => [17, 17, 17, 17, 17, 10, 4],
        'W' => [17, 17, 17, 21, 21, 21, 10],
        'X' => [17, 17, 10, 4, 10, 17, 17],
        'Y' => [17, 17, 10, 4, 4, 4, 4],
        'Z' => [31, 1, 2, 4, 8, 16, 31],
        '0' => [14, 17, 19, 21, 25, 17, 14],
        '1' => [4, 12, 4, 4, 4, 4, 14],
        '2' => [14, 17, 1, 2, 4, 8, 31],
        '3' => [30, 1, 1, 14, 1, 1, 30],
        '4' => [2, 6, 10, 18, 31, 2, 2],
        '5' => [31, 16, 16, 30, 1, 1, 30],
        '6' => [14, 16, 16, 30, 17, 17, 14],
        '7' => [31, 1, 2, 4, 8, 8, 8],
        '8' => [14, 17, 17, 14, 17, 17, 14],
        '9' => [14, 17, 17, 15, 1, 1, 14],
        '-' => [0, 0, 0, 31, 0, 0, 0],
        '.' => [0, 0, 0, 0, 0, 12, 12],
        ' ' => [0; 7],
        _ => [14, 17, 1, 2, 4, 0, 4],
    }
}

fn outline_region(image: &mut RgbaImage, region: CaptureRegion, color: [u8; 4]) {
    let x0 = region.x;
    let y0 = region.y;
    let x1 = region.x + region.width;
    let y1 = region.y + region.height;
    draw_line(image, (x0, y0), (x1, y0), color);
    draw_line(image, (x1, y0), (x1, y1), color);
    draw_line(image, (x1, y1), (x0, y1), color);
    draw_line(image, (x0, y1), (x0, y0), color);
}

fn draw_line(image: &mut RgbaImage, start: (f32, f32), end: (f32, f32), color: [u8; 4]) {
    let (mut x0, mut y0) = (start.0.round() as i32, start.1.round() as i32);
    let (x1, y1) = (end.0.round() as i32, end.1.round() as i32);
    let dx = (x1 - x0).abs();
    let sx = if x0 < x1 { 1 } else { -1 };
    let dy = -(y1 - y0).abs();
    let sy = if y0 < y1 { 1 } else { -1 };
    let mut error = dx + dy;
    loop {
        if x0 >= 0 && y0 >= 0 && x0 < image.width() as i32 && y0 < image.height() as i32 {
            image.put_pixel(x0 as u32, y0 as u32, image::Rgba(color));
        }
        if x0 == x1 && y0 == y1 {
            break;
        }
        let doubled = 2 * error;
        if doubled >= dy {
            error += dy;
            x0 += sx;
        }
        if doubled <= dx {
            error += dx;
            y0 += sy;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flashshot_core::MonitorInfo;

    #[test]
    fn stitches_monitors_with_different_scales_and_origins() {
        let monitors = vec![
            MonitorCapture {
                info: MonitorInfo {
                    id: "left".into(),
                    x: -2,
                    y: 0,
                    pixel_width: 2,
                    pixel_height: 2,
                    scale_factor: 1.0,
                },
                image: RgbaImage::from_pixel(2, 2, image::Rgba([255, 0, 0, 255])),
            },
            MonitorCapture {
                info: MonitorInfo {
                    id: "right".into(),
                    x: 0,
                    y: 0,
                    pixel_width: 4,
                    pixel_height: 4,
                    scale_factor: 2.0,
                },
                image: RgbaImage::from_pixel(4, 4, image::Rgba([0, 0, 255, 255])),
            },
        ];
        let desktop = stitch_monitors(&monitors);
        assert_eq!(desktop.dimensions(), (8, 4));
        assert_eq!(*desktop.get_pixel(0, 0), image::Rgba([255, 0, 0, 255]));
        assert_eq!(*desktop.get_pixel(7, 3), image::Rgba([0, 0, 255, 255]));
    }

    #[test]
    fn censor_replaces_every_pixel_in_region() {
        let mut image = RgbaImage::from_pixel(4, 4, image::Rgba([255, 255, 255, 255]));
        fill_region(
            &mut image,
            CaptureRegion {
                x: 1.0,
                y: 1.0,
                width: 2.0,
                height: 2.0,
            },
            [0, 0, 0, 255],
        );
        assert_eq!(*image.get_pixel(2, 2), image::Rgba([0, 0, 0, 255]));
        assert_eq!(*image.get_pixel(0, 0), image::Rgba([255, 255, 255, 255]));
    }

    #[test]
    fn text_annotation_is_present_in_export_pixels() {
        let mut image = RgbaImage::from_pixel(32, 24, image::Rgba([255, 255, 255, 255]));
        draw_text(&mut image, (0.0, 0.0), "A");
        assert_eq!(*image.get_pixel(6, 0), image::Rgba([255, 0, 0, 255]));
        assert_eq!(*image.get_pixel(0, 0), image::Rgba([255, 255, 255, 255]));
    }
}
