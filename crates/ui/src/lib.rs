use eframe::egui;
use flashshot_core::{Annotation, CaptureRegion, Tool};
use flashshot_platform::{ClipboardBackend, MonitorCapture, SystemClipboard};
use image::{imageops, RgbaImage};

const COLOR_PRESETS: [[u8; 4]; 6] = [
    [239, 68, 68, 255],  // Red
    [234, 179, 8, 255],  // Yellow
    [34, 197, 94, 255],  // Green
    [59, 130, 246, 255], // Blue
    [255, 255, 255, 255],
    [0, 0, 0, 255],
];

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const CENSOR_COLOR: [u8; 4] = [0, 0, 0, 255];
const SELECTION_BORDER_COLOR: egui::Color32 = egui::Color32::from_rgb(96, 165, 250);
const DIM_OVERLAY_COLOR: egui::Color32 = egui::Color32::from_rgba_premultiplied(0, 0, 0, 110);
const TOOLBAR_MARGIN: f32 = 8.0;
const EDGE_PADDING: f32 = 8.0;

#[derive(Clone, Debug, PartialEq)]
struct StyledAnnotation {
    annotation: Annotation,
    color: [u8; 4],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ShortcutAction {
    Cancel,
    Copy,
    Save,
    Undo,
}

pub fn launch(monitors: Vec<MonitorCapture>) -> eframe::Result {
    // Drop raw monitor capture buffers immediately after stitching to minimize peak RAM.
    let image = stitch_monitors(monitors);
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: egui::ViewportBuilder::default()
            .with_fullscreen(true)
            .with_decorations(false)
            .with_always_on_top(),
        ..Default::default()
    };
    eframe::run_native(
        "flashshot",
        options,
        Box::new(move |_cc| Ok(Box::new(Overlay::new(image)))),
    )
}

fn stitch_monitors(mut monitors: Vec<MonitorCapture>) -> RgbaImage {
    if monitors.is_empty() {
        return RgbaImage::new(1, 1);
    }
    if monitors.len() == 1 {
        return monitors.swap_remove(0).image;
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
        if (width, height) == monitor.image.dimensions() {
            imageops::overlay(&mut canvas, &monitor.image, x, y);
        } else {
            let resized = imageops::resize(
                &monitor.image,
                width,
                height,
                imageops::FilterType::Lanczos3,
            );
            imageops::overlay(&mut canvas, &resized, x, y);
        }
    }
    canvas
}

fn selection_pixel_rect(
    selection: CaptureRegion,
    image_width: u32,
    image_height: u32,
) -> (u32, u32, u32, u32) {
    if image_width == 0 || image_height == 0 {
        return (0, 0, 0, 0);
    }
    let x = (selection.x.floor().max(0.0) as u32).min(image_width.saturating_sub(1));
    let y = (selection.y.floor().max(0.0) as u32).min(image_height.saturating_sub(1));
    let right = ((selection.x + selection.width).ceil().max(0.0) as u32).min(image_width);
    let bottom = ((selection.y + selection.height).ceil().max(0.0) as u32).min(image_height);
    let width = right.saturating_sub(x).max(1);
    let height = bottom.saturating_sub(y).max(1);
    (x, y, width, height)
}

fn format_dimensions(width: u32, height: u32) -> String {
    format!("{width}x{height}")
}

fn dimension_badge_pos(
    sel_rect: egui::Rect,
    badge_size: egui::Vec2,
    viewport: egui::Rect,
) -> egui::Pos2 {
    let max_x =
        (viewport.right() - badge_size.x - EDGE_PADDING).max(viewport.left() + EDGE_PADDING);
    let x = sel_rect.left().clamp(viewport.left() + EDGE_PADDING, max_x);
    let above_y = sel_rect.top() - badge_size.y - 6.0;
    let y = if above_y >= viewport.top() + EDGE_PADDING {
        above_y
    } else if sel_rect.bottom() + 6.0 + badge_size.y <= viewport.bottom() - EDGE_PADDING {
        sel_rect.bottom() + 6.0
    } else {
        (sel_rect.top() + 6.0).min(viewport.bottom() - badge_size.y - EDGE_PADDING)
    };
    egui::pos2(x, y)
}

fn toolbar_pos(
    sel_rect: Option<egui::Rect>,
    toolbar_size: egui::Vec2,
    viewport: egui::Rect,
) -> egui::Pos2 {
    let max_x =
        (viewport.right() - toolbar_size.x - EDGE_PADDING).max(viewport.left() + EDGE_PADDING);
    let max_y =
        (viewport.bottom() - toolbar_size.y - EDGE_PADDING).max(viewport.top() + EDGE_PADDING);
    let Some(sel) = sel_rect else {
        let x = (viewport.center().x - toolbar_size.x * 0.5)
            .clamp(viewport.left() + EDGE_PADDING, max_x);
        return egui::pos2(x, viewport.top() + 12.0);
    };
    let x = (sel.right() - toolbar_size.x).clamp(viewport.left() + EDGE_PADDING, max_x);
    let below_y = sel.bottom() + TOOLBAR_MARGIN;
    let y = if below_y <= max_y {
        below_y
    } else {
        (sel.top() - toolbar_size.y - TOOLBAR_MARGIN).clamp(viewport.top() + EDGE_PADDING, max_y)
    };
    egui::pos2(x, y)
}

fn resolve_shortcut(
    escape: bool,
    enter: bool,
    ctrl: bool,
    c: bool,
    s: bool,
    z: bool,
    wants_keyboard: bool,
) -> Option<ShortcutAction> {
    if escape {
        return Some(ShortcutAction::Cancel);
    }
    if ctrl && s {
        return Some(ShortcutAction::Save);
    }
    if wants_keyboard {
        return None;
    }
    if enter || (ctrl && c) {
        Some(ShortcutAction::Copy)
    } else if ctrl && z {
        Some(ShortcutAction::Undo)
    } else {
        None
    }
}

fn translate_annotation(annotation: &Annotation, dx: f32, dy: f32) -> Annotation {
    match annotation {
        Annotation::Arrow { from, to } => Annotation::Arrow {
            from: (from.0 + dx, from.1 + dy),
            to: (to.0 + dx, to.1 + dy),
        },
        Annotation::Rectangle(region) => Annotation::Rectangle(CaptureRegion {
            x: region.x + dx,
            y: region.y + dy,
            width: region.width,
            height: region.height,
        }),
        Annotation::Text { at, text } => Annotation::Text {
            at: (at.0 + dx, at.1 + dy),
            text: text.clone(),
        },
        Annotation::Pixelate(region) => Annotation::Pixelate(CaptureRegion {
            x: region.x + dx,
            y: region.y + dy,
            width: region.width,
            height: region.height,
        }),
        Annotation::Censor(region) => Annotation::Censor(CaptureRegion {
            x: region.x + dx,
            y: region.y + dy,
            width: region.width,
            height: region.height,
        }),
    }
}

fn render_export(
    source: &RgbaImage,
    selection: Option<CaptureRegion>,
    annotations: &[StyledAnnotation],
) -> RgbaImage {
    let (crop_x, crop_y, mut output) = match selection {
        Some(region) => {
            let (x, y, width, height) =
                selection_pixel_rect(region, source.width(), source.height());
            (
                x as f32,
                y as f32,
                imageops::crop_imm(source, x, y, width, height).to_image(),
            )
        }
        None => (0.0, 0.0, source.clone()),
    };
    apply_annotations_to_image(&mut output, annotations, (-crop_x, -crop_y));
    output
}

fn apply_annotations_to_image(
    output: &mut RgbaImage,
    annotations: &[StyledAnnotation],
    offset: (f32, f32),
) {
    for styled in annotations {
        let translated = translate_annotation(&styled.annotation, offset.0, offset.1);
        match translated {
            Annotation::Pixelate(region) => apply_pixelate(output, region),
            Annotation::Censor(region) => fill_region(output, region, CENSOR_COLOR),
            Annotation::Rectangle(region) => outline_region(output, region, styled.color, 3),
            Annotation::Arrow { from, to } => draw_arrow(output, from, to, styled.color),
            Annotation::Text { at, text } => draw_text(output, at, &text, styled.color),
        }
    }
}

struct Overlay {
    image: RgbaImage,
    texture: Option<egui::TextureHandle>,
    tool: Tool,
    active_color: [u8; 4],
    selection: Option<CaptureRegion>,
    drag_start: Option<(f32, f32)>,
    drag_current: Option<(f32, f32)>,
    annotations: Vec<StyledAnnotation>,
    text_input: String,
    clipboard: SystemClipboard,
    toolbar_size: egui::Vec2,
    finished: bool,
    status: Option<String>,
}

impl Overlay {
    fn new(image: RgbaImage) -> Self {
        Self {
            image,
            texture: None,
            tool: Tool::Select,
            active_color: COLOR_PRESETS[0],
            selection: None,
            drag_start: None,
            drag_current: None,
            annotations: Vec::new(),
            text_input: "Text".into(),
            clipboard: SystemClipboard,
            toolbar_size: egui::vec2(520.0, 38.0),
            finished: false,
            status: None,
        }
    }

    fn export_image(&self) -> RgbaImage {
        render_export(&self.image, self.selection, &self.annotations)
    }

    fn undo(&mut self) -> bool {
        self.annotations.pop().is_some()
    }

    fn release_resources(&mut self) {
        self.texture = None;
        self.image = RgbaImage::new(0, 0);
        self.annotations.clear();
        self.annotations.shrink_to_fit();
        self.drag_start = None;
        self.drag_current = None;
        self.finished = true;
    }

    fn cancel(&mut self, ctx: &egui::Context) {
        self.release_resources();
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    fn finish(&mut self, ctx: &egui::Context, save: bool) {
        let exported = self.export_image();
        let result = if save {
            let output_path = default_output_path();
            exported
                .save(&output_path)
                .map_err(|error| format!("Save failed: {error}"))
                .map(|()| format!("Saved {}", output_path.display()))
        } else {
            self.clipboard
                .copy_image(&exported)
                .map_err(|error| format!("Copy failed: {error}"))
                .map(|()| "Copied selection".into())
        };
        drop(exported);
        match result {
            Ok(msg) => {
                self.status = Some(msg);
                self.release_resources();
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Err(error) => {
                self.status = Some(error);
            }
        }
    }

    fn image_point(&self, pos: egui::Pos2, rect: egui::Rect) -> (f32, f32) {
        if rect.width() <= 0.0 || rect.height() <= 0.0 {
            return (0.0, 0.0);
        }
        let x = ((pos.x - rect.left()) / rect.width() * self.image.width() as f32)
            .clamp(0.0, self.image.width() as f32);
        let y = ((pos.y - rect.top()) / rect.height() * self.image.height() as f32)
            .clamp(0.0, self.image.height() as f32);
        (x, y)
    }

    fn image_to_screen(&self, point: (f32, f32), rect: egui::Rect) -> egui::Pos2 {
        let width = self.image.width().max(1) as f32;
        let height = self.image.height().max(1) as f32;
        egui::pos2(
            rect.left() + point.0 / width * rect.width(),
            rect.top() + point.1 / height * rect.height(),
        )
    }

    fn region_to_screen(&self, region: CaptureRegion, rect: egui::Rect) -> egui::Rect {
        let min = self.image_to_screen((region.x, region.y), rect);
        let max = self.image_to_screen((region.x + region.width, region.y + region.height), rect);
        egui::Rect::from_min_max(min, max)
    }

    fn active_selection_preview(&self) -> Option<CaptureRegion> {
        if self.tool == Tool::Select {
            if let (Some(start), Some(current)) = (self.drag_start, self.drag_current) {
                return Some(CaptureRegion::from_points(start, current));
            }
        }
        self.selection
    }

    fn active_annotation_preview(&self) -> Option<StyledAnnotation> {
        let (Some(start), Some(current)) = (self.drag_start, self.drag_current) else {
            return None;
        };
        let region = CaptureRegion::from_points(start, current);
        let annotation = match self.tool {
            Tool::Select => return None,
            Tool::Arrow => Annotation::Arrow {
                from: start,
                to: current,
            },
            Tool::Rectangle => Annotation::Rectangle(region),
            Tool::Text => Annotation::Text {
                at: start,
                text: self.text_input.clone(),
            },
            Tool::Pixelate => Annotation::Pixelate(region),
            Tool::Censor => Annotation::Censor(region),
        };
        Some(StyledAnnotation {
            annotation,
            color: self.active_color,
        })
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let wants_keyboard = ctx.egui_wants_keyboard_input();
        let action = ctx.input(|input| {
            let ctrl = input.modifiers.ctrl || input.modifiers.command;
            resolve_shortcut(
                input.key_pressed(egui::Key::Escape),
                input.key_pressed(egui::Key::Enter),
                ctrl,
                input.key_pressed(egui::Key::C),
                input.key_pressed(egui::Key::S),
                input.key_pressed(egui::Key::Z),
                wants_keyboard,
            )
        });
        match action {
            Some(ShortcutAction::Cancel) => self.cancel(ctx),
            Some(ShortcutAction::Copy) => self.finish(ctx, false),
            Some(ShortcutAction::Save) => self.finish(ctx, true),
            Some(ShortcutAction::Undo) => {
                self.undo();
            }
            None => {}
        }
    }

    fn render_toolbar(
        &mut self,
        ctx: &egui::Context,
        viewport: egui::Rect,
        sel_screen_rect: Option<egui::Rect>,
    ) {
        let pos = toolbar_pos(sel_screen_rect, self.toolbar_size, viewport);
        let area = egui::Area::new(egui::Id::unique("flashshot_floating_toolbar"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(egui::Color32::from_rgba_unmultiplied(24, 24, 28, 232))
                    .stroke(egui::Stroke::new(
                        1.0,
                        egui::Color32::from_rgba_unmultiplied(255, 255, 255, 42),
                    ))
                    .corner_radius(egui::CornerRadius::same(8))
                    .inner_margin(egui::Margin::symmetric(8, 5))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(5.0, 0.0);
                        ui.horizontal(|ui| {
                            for (tool, label) in [
                                (Tool::Select, "Select"),
                                (Tool::Arrow, "Arrow"),
                                (Tool::Rectangle, "Rect"),
                                (Tool::Text, "Text"),
                                (Tool::Pixelate, "Pixel"),
                                (Tool::Censor, "Censor"),
                            ] {
                                let selected = self.tool == tool;
                                if ui.selectable_label(selected, label).clicked() {
                                    self.tool = tool;
                                }
                            }

                            if self.tool == Tool::Text {
                                ui.separator();
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.text_input)
                                        .desired_width(92.0)
                                        .hint_text("Label"),
                                );
                            }

                            ui.separator();

                            for preset in COLOR_PRESETS {
                                let swatch = egui::Color32::from_rgba_unmultiplied(
                                    preset[0], preset[1], preset[2], preset[3],
                                );
                                let is_active = self.active_color == preset;
                                let (rect, resp) = ui.allocate_exact_size(
                                    egui::vec2(16.0, 16.0),
                                    egui::Sense::click(),
                                );
                                ui.painter().circle_filled(rect.center(), 6.5, swatch);
                                if is_active {
                                    ui.painter().circle_stroke(
                                        rect.center(),
                                        8.0,
                                        egui::Stroke::new(1.5, egui::Color32::WHITE),
                                    );
                                }
                                if resp.clicked() {
                                    self.active_color = preset;
                                }
                            }
                            let mut picker = egui::Color32::from_rgba_unmultiplied(
                                self.active_color[0],
                                self.active_color[1],
                                self.active_color[2],
                                self.active_color[3],
                            );
                            if ui.color_edit_button_srgba(&mut picker).changed() {
                                self.active_color = picker.to_srgba_unmultiplied();
                            }

                            ui.separator();

                            let can_undo = !self.annotations.is_empty();
                            if ui
                                .add_enabled(can_undo, egui::Button::new("Undo"))
                                .on_hover_text("Ctrl+Z")
                                .clicked()
                            {
                                self.undo();
                            }

                            ui.separator();

                            if ui.button("Copy").on_hover_text("Enter / Ctrl+C").clicked() {
                                self.finish(ctx, false);
                            }
                            if ui.button("Save").on_hover_text("Ctrl+S").clicked() {
                                self.finish(ctx, true);
                            }
                            if ui.button("Esc").on_hover_text("Cancel").clicked() {
                                self.cancel(ctx);
                            }

                            if let Some(status) = &self.status {
                                ui.separator();
                                ui.colored_label(egui::Color32::LIGHT_RED, status);
                            }
                        });
                    });
            });
        let measured = area.response.rect.size();
        if measured.x > 0.0 && measured.y > 0.0 {
            self.toolbar_size = measured;
        }
    }
}

impl eframe::App for Overlay {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if self.finished {
            return;
        }
        self.handle_shortcuts(&ctx);
        if self.finished {
            return;
        }

        let rect = ui.max_rect();
        let response = ui.allocate_rect(rect, egui::Sense::click_and_drag());
        let painter = ui.painter_at(rect);

        if response.hovered() || response.dragged() {
            ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
        }

        if self.texture.is_none() && self.image.width() > 0 && self.image.height() > 0 {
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
            if let Some(pos) = response.interact_pointer_pos() {
                let pt = self.image_point(pos, rect);
                self.drag_start = Some(pt);
                self.drag_current = Some(pt);
            }
        }
        if response.dragged() {
            if let Some(pos) = response.interact_pointer_pos() {
                self.drag_current = Some(self.image_point(pos, rect));
            }
        }
        if response.drag_stopped() {
            if let (Some(start), Some(pos)) =
                (self.drag_start.take(), response.interact_pointer_pos())
            {
                let end = self.image_point(pos, rect);
                self.drag_current = None;
                let region = CaptureRegion::from_points(start, end);
                match self.tool {
                    Tool::Select => {
                        if region.width >= 1.0 && region.height >= 1.0 {
                            self.selection = Some(region);
                        }
                    }
                    Tool::Arrow => self.annotations.push(StyledAnnotation {
                        annotation: Annotation::Arrow {
                            from: start,
                            to: end,
                        },
                        color: self.active_color,
                    }),
                    Tool::Rectangle => self.annotations.push(StyledAnnotation {
                        annotation: Annotation::Rectangle(region),
                        color: self.active_color,
                    }),
                    Tool::Text => self.annotations.push(StyledAnnotation {
                        annotation: Annotation::Text {
                            at: start,
                            text: self.text_input.clone(),
                        },
                        color: self.active_color,
                    }),
                    Tool::Pixelate => self.annotations.push(StyledAnnotation {
                        annotation: Annotation::Pixelate(region),
                        color: self.active_color,
                    }),
                    Tool::Censor => self.annotations.push(StyledAnnotation {
                        annotation: Annotation::Censor(region),
                        color: self.active_color,
                    }),
                }
            } else {
                self.drag_current = None;
            }
        }

        let active_selection = self.active_selection_preview();
        let sel_screen_rect = active_selection.map(|sel| self.region_to_screen(sel, rect));

        if let Some(sel_rect) = sel_screen_rect {
            paint_dimmed_surround(&painter, rect, sel_rect);
            painter.rect_stroke(
                sel_rect,
                0.0,
                egui::Stroke::new(2.0, SELECTION_BORDER_COLOR),
                egui::StrokeKind::Inside,
            );
        } else {
            painter.rect_filled(rect, 0.0, DIM_OVERLAY_COLOR);
        }

        for styled in &self.annotations {
            paint_annotation(&painter, rect, &self.image, styled);
        }
        if let Some(preview) = self.active_annotation_preview() {
            paint_annotation(&painter, rect, &self.image, &preview);
        }

        if let (Some(selection), Some(sel_rect)) = (active_selection, sel_screen_rect) {
            let (_, _, w, h) =
                selection_pixel_rect(selection, self.image.width(), self.image.height());
            let label = format_dimensions(w, h);
            let font = egui::FontId::monospace(12.0);
            let galley = painter.layout_no_wrap(label, font, egui::Color32::WHITE);
            let padding = egui::vec2(6.0, 3.0);
            let badge_size = galley.size() + padding * 2.0;
            let badge_min = dimension_badge_pos(sel_rect, badge_size, rect);
            let badge_rect = egui::Rect::from_min_size(badge_min, badge_size);
            painter.rect_filled(
                badge_rect,
                4.0,
                egui::Color32::from_rgba_unmultiplied(24, 24, 28, 224),
            );
            painter.galley(badge_min + padding, galley, egui::Color32::WHITE);
        }

        self.render_toolbar(&ctx, rect, sel_screen_rect);
    }
}

fn paint_dimmed_surround(painter: &egui::Painter, viewport: egui::Rect, sel: egui::Rect) {
    let top = egui::Rect::from_min_max(viewport.min, egui::pos2(viewport.right(), sel.top()));
    let bottom = egui::Rect::from_min_max(egui::pos2(viewport.left(), sel.bottom()), viewport.max);
    let left = egui::Rect::from_min_max(
        egui::pos2(viewport.left(), sel.top()),
        egui::pos2(sel.left(), sel.bottom()),
    );
    let right = egui::Rect::from_min_max(
        egui::pos2(sel.right(), sel.top()),
        egui::pos2(viewport.right(), sel.bottom()),
    );
    for strip in [top, bottom, left, right] {
        if strip.width() > 0.0 && strip.height() > 0.0 {
            painter.rect_filled(strip, 0.0, DIM_OVERLAY_COLOR);
        }
    }
}

fn paint_annotation(
    painter: &egui::Painter,
    rect: egui::Rect,
    image: &RgbaImage,
    styled: &StyledAnnotation,
) {
    let width = image.width().max(1) as f32;
    let height = image.height().max(1) as f32;
    let point = |(x, y): (f32, f32)| {
        egui::pos2(
            rect.left() + x / width * rect.width(),
            rect.top() + y / height * rect.height(),
        )
    };
    let box_rect = |region: &CaptureRegion| {
        egui::Rect::from_min_max(
            point((region.x, region.y)),
            point((region.x + region.width, region.y + region.height)),
        )
    };
    let color = egui::Color32::from_rgba_unmultiplied(
        styled.color[0],
        styled.color[1],
        styled.color[2],
        styled.color[3],
    );
    match &styled.annotation {
        Annotation::Arrow { from, to } => {
            painter.arrow(
                point(*from),
                point(*to) - point(*from),
                egui::Stroke::new(3.0, color),
            );
        }
        Annotation::Rectangle(region) => {
            painter.rect_stroke(
                box_rect(region),
                0.0,
                egui::Stroke::new(3.0, color),
                egui::StrokeKind::Inside,
            );
        }
        Annotation::Text { at, text } => {
            painter.text(
                point(*at),
                egui::Align2::LEFT_TOP,
                text,
                egui::FontId::proportional(24.0),
                color,
            );
        }
        Annotation::Pixelate(region) => {
            let r = box_rect(region);
            painter.rect_filled(
                r,
                0.0,
                egui::Color32::from_rgba_unmultiplied(80, 80, 80, 190),
            );
            painter.rect_stroke(
                r,
                0.0,
                egui::Stroke::new(
                    1.0,
                    egui::Color32::from_rgba_unmultiplied(255, 255, 255, 120),
                ),
                egui::StrokeKind::Inside,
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

fn draw_text(image: &mut RgbaImage, at: (f32, f32), text: &str, color: [u8; 4]) {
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
                        color,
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

fn outline_region(image: &mut RgbaImage, region: CaptureRegion, color: [u8; 4], thickness: i32) {
    let x0 = region.x;
    let y0 = region.y;
    let x1 = region.x + region.width;
    let y1 = region.y + region.height;
    draw_thick_line(image, (x0, y0), (x1, y0), color, thickness);
    draw_thick_line(image, (x1, y0), (x1, y1), color, thickness);
    draw_thick_line(image, (x1, y1), (x0, y1), color, thickness);
    draw_thick_line(image, (x0, y1), (x0, y0), color, thickness);
}

fn draw_arrow(image: &mut RgbaImage, from: (f32, f32), to: (f32, f32), color: [u8; 4]) {
    draw_thick_line(image, from, to, color, 3);
    let dx = to.0 - from.0;
    let dy = to.1 - from.1;
    let len = (dx * dx + dy * dy).sqrt();
    if len < 1.0 {
        return;
    }
    let ux = dx / len;
    let uy = dy / len;
    let head_len = 14.0_f32.min(len * 0.45);
    let wing = head_len * 0.5;
    let base_x = to.0 - ux * head_len;
    let base_y = to.1 - uy * head_len;
    let left = (base_x - uy * wing, base_y + ux * wing);
    let right = (base_x + uy * wing, base_y - ux * wing);
    draw_thick_line(image, to, left, color, 3);
    draw_thick_line(image, to, right, color, 3);
}

fn draw_thick_line(
    image: &mut RgbaImage,
    start: (f32, f32),
    end: (f32, f32),
    color: [u8; 4],
    thickness: i32,
) {
    let radius = (thickness - 1) / 2;
    let (mut x0, mut y0) = (start.0.round() as i32, start.1.round() as i32);
    let (x1, y1) = (end.0.round() as i32, end.1.round() as i32);
    let dx = (x1 - x0).abs();
    let sx = if x0 < x1 { 1 } else { -1 };
    let dy = -(y1 - y0).abs();
    let sy = if y0 < y1 { 1 } else { -1 };
    let mut error = dx + dy;
    let img_w = image.width() as i32;
    let img_h = image.height() as i32;
    loop {
        for oy in -radius..=radius {
            for ox in -radius..=radius {
                let px = x0 + ox;
                let py = y0 + oy;
                if px >= 0 && py >= 0 && px < img_w && py < img_h {
                    image.put_pixel(px as u32, py as u32, image::Rgba(color));
                }
            }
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

fn format_timestamp_utc(unix_secs: u64) -> String {
    let days = (unix_secs / 86_400) as i64;
    let secs_of_day = unix_secs % 86_400;
    let hour = secs_of_day / 3_600;
    let minute = (secs_of_day % 3_600) / 60;
    let second = secs_of_day % 60;

    // Howard Hinnant's civil-from-days algorithm (Gregorian calendar).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    if month <= 2 {
        year += 1;
    }

    format!("{year:04}{month:02}{day:02}-{hour:02}{minute:02}{second:02}")
}

fn resolve_pictures_dir() -> PathBuf {
    #[cfg(target_os = "linux")]
    {
        if let Some(dir) = std::env::var_os("XDG_PICTURES_DIR") {
            let path = PathBuf::from(dir);
            if !path.as_os_str().is_empty() && path.is_dir() {
                return path;
            }
        }
        if let Some(home) = std::env::var_os("HOME") {
            let pictures = PathBuf::from(home).join("Pictures");
            if pictures.is_dir() {
                return pictures;
            }
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(profile) = std::env::var_os("USERPROFILE") {
            let pictures = PathBuf::from(profile).join("Pictures");
            if pictures.is_dir() {
                return pictures;
            }
        }
    }
    PathBuf::from(".")
}

fn unique_output_path(dir: &Path, stem: &str) -> PathBuf {
    let candidate = dir.join(format!("{stem}.png"));
    if !candidate.exists() {
        return candidate;
    }
    for index in 1.. {
        let next = dir.join(format!("{stem}-{index}.png"));
        if !next.exists() {
            return next;
        }
    }
    candidate
}

fn default_output_path() -> PathBuf {
    let unix_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let stem = format!("flashshot-{}", format_timestamp_utc(unix_secs));
    unique_output_path(&resolve_pictures_dir(), &stem)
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
        let desktop = stitch_monitors(monitors);
        assert_eq!(desktop.dimensions(), (8, 4));
        assert_eq!(*desktop.get_pixel(0, 0), image::Rgba([255, 0, 0, 255]));
        assert_eq!(*desktop.get_pixel(7, 3), image::Rgba([0, 0, 255, 255]));
    }

    #[test]
    fn single_monitor_returns_image_without_resize() {
        let monitors = vec![MonitorCapture {
            info: MonitorInfo {
                id: "primary".into(),
                x: 0,
                y: 0,
                pixel_width: 3,
                pixel_height: 2,
                scale_factor: 1.5,
            },
            image: RgbaImage::from_pixel(3, 2, image::Rgba([10, 20, 30, 255])),
        }];
        let stitched = stitch_monitors(monitors);
        assert_eq!(stitched.dimensions(), (3, 2));
        assert_eq!(*stitched.get_pixel(1, 1), image::Rgba([10, 20, 30, 255]));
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
            CENSOR_COLOR,
        );
        assert_eq!(*image.get_pixel(2, 2), image::Rgba([0, 0, 0, 255]));
        assert_eq!(*image.get_pixel(0, 0), image::Rgba([255, 255, 255, 255]));
    }

    #[test]
    fn text_annotation_uses_selected_color() {
        let mut image = RgbaImage::from_pixel(32, 24, image::Rgba([255, 255, 255, 255]));
        let green = [34, 197, 94, 255];
        draw_text(&mut image, (0.0, 0.0), "A", green);
        assert_eq!(*image.get_pixel(6, 0), image::Rgba(green));
        assert_eq!(*image.get_pixel(0, 0), image::Rgba([255, 255, 255, 255]));
    }

    #[test]
    fn selection_pixel_rect_clamps_and_formats_dimensions() {
        let region = CaptureRegion {
            x: -5.0,
            y: 10.2,
            width: 200.4,
            height: 50.0,
        };
        let (x, y, w, h) = selection_pixel_rect(region, 100, 80);
        assert_eq!((x, y, w, h), (0, 10, 100, 51));
        assert_eq!(format_dimensions(w, h), "100x51");
    }

    #[test]
    fn export_crops_and_translates_colored_annotations() {
        let source = RgbaImage::from_pixel(100, 100, image::Rgba([255, 255, 255, 255]));
        let blue = [59, 130, 246, 255];
        let annotations = vec![StyledAnnotation {
            annotation: Annotation::Arrow {
                from: (20.0, 30.0),
                to: (60.0, 30.0),
            },
            color: blue,
        }];
        let exported = render_export(
            &source,
            Some(CaptureRegion {
                x: 10.0,
                y: 20.0,
                width: 60.0,
                height: 30.0,
            }),
            &annotations,
        );
        assert_eq!(exported.dimensions(), (60, 30));
        // Shaft midpoint: (40, 30) - (10, 20) = (30, 10)
        assert_eq!(*exported.get_pixel(30, 10), image::Rgba(blue));
        // Arrowhead wing should also be drawn near tip (50, 10)
        assert_eq!(*exported.get_pixel(50, 10), image::Rgba(blue));
        let has_wing_pixel =
            (35..50).any(|px| (3..9).any(|py| *exported.get_pixel(px, py) == image::Rgba(blue)));
        assert!(has_wing_pixel, "expected arrowhead wing pixels above shaft");
    }

    #[test]
    fn toolbar_flips_above_selection_when_near_bottom_edge() {
        let viewport = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1280.0, 720.0));
        let toolbar_size = egui::vec2(480.0, 36.0);
        let bottom_sel =
            egui::Rect::from_min_max(egui::pos2(400.0, 500.0), egui::pos2(900.0, 710.0));
        let pos = toolbar_pos(Some(bottom_sel), toolbar_size, viewport);
        assert!(pos.y + toolbar_size.y <= bottom_sel.top());
    }

    #[test]
    fn shortcut_resolution_covers_all_bindings_and_text_guard() {
        assert_eq!(
            resolve_shortcut(true, false, false, false, false, false, true),
            Some(ShortcutAction::Cancel)
        );
        assert_eq!(
            resolve_shortcut(false, true, false, false, false, false, false),
            Some(ShortcutAction::Copy)
        );
        assert_eq!(
            resolve_shortcut(false, false, true, true, false, false, false),
            Some(ShortcutAction::Copy)
        );
        assert_eq!(
            resolve_shortcut(false, false, true, false, true, false, true),
            Some(ShortcutAction::Save)
        );
        assert_eq!(
            resolve_shortcut(false, false, true, false, false, true, false),
            Some(ShortcutAction::Undo)
        );
        assert_eq!(
            resolve_shortcut(false, false, true, true, false, false, true),
            None
        );
        assert_eq!(
            resolve_shortcut(false, false, true, false, false, true, true),
            None
        );
    }

    #[test]
    fn undo_pops_last_annotation() {
        let mut overlay = Overlay::new(RgbaImage::new(10, 10));
        assert!(!overlay.undo());
        overlay.annotations.push(StyledAnnotation {
            annotation: Annotation::Censor(CaptureRegion {
                x: 0.0,
                y: 0.0,
                width: 4.0,
                height: 4.0,
            }),
            color: CENSOR_COLOR,
        });
        assert_eq!(overlay.annotations.len(), 1);
        assert!(overlay.undo());
        assert!(overlay.annotations.is_empty());
    }

    #[test]
    fn formats_utc_timestamps_accurately() {
        assert_eq!(format_timestamp_utc(0), "19700101-000000");
        assert_eq!(format_timestamp_utc(1_709_251_199), "20240229-235959");
        assert_eq!(format_timestamp_utc(1_798_587_061), "20261229-233101");
    }

    #[test]
    fn unique_output_path_appends_suffix_on_collision() {
        let dir = std::env::temp_dir().join(format!("flashshot-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");

        let first = unique_output_path(&dir, "flashshot-20261229-233101");
        assert_eq!(first, dir.join("flashshot-20261229-233101.png"));
        std::fs::write(&first, b"").expect("create collision file");

        let second = unique_output_path(&dir, "flashshot-20261229-233101");
        assert_eq!(second, dir.join("flashshot-20261229-233101-1.png"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
