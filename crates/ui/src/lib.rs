pub mod i18n;
pub mod tray;

pub use i18n::{strings, Lang};

use eframe::egui;
use flashshot_core::{Annotation, CaptureRegion, Tool};
use flashshot_platform::{ClipboardBackend, MonitorCapture, SystemClipboard};
use image::{imageops, RgbaImage};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const COLOR_PRESETS: [[u8; 4]; 6] = [
    [239, 68, 68, 255],  // Red
    [234, 179, 8, 255],  // Yellow
    [34, 197, 94, 255],  // Green
    [59, 130, 246, 255], // Blue
    [255, 255, 255, 255],
    [0, 0, 0, 255],
];

const CENSOR_COLOR: [u8; 4] = [0, 0, 0, 255];
const HIGHLIGHTER_ALPHA: u8 = 96;
const SELECTION_BORDER_COLOR: egui::Color32 = egui::Color32::from_rgb(96, 165, 250);
const DIM_OVERLAY_COLOR: egui::Color32 = egui::Color32::from_rgba_premultiplied(0, 0, 0, 110);
const TOOLBAR_MARGIN: f32 = 8.0;
const EDGE_PADDING: f32 = 8.0;
const HANDLE_SIZE: f32 = 7.0;
const HANDLE_HIT_RADIUS_PX: f32 = 10.0;
const ANNOTATION_HIT_TOLERANCE_PX: f32 = 8.0;
const LOUPE_GRID: i32 = 15;
const LOUPE_ZOOM: f32 = 4.0;
const DEFAULT_THICKNESS: f32 = 3.0;
const MIN_THICKNESS: f32 = 1.0;
const MAX_THICKNESS: f32 = 24.0;
const THICKNESS_PRESETS: [f32; 3] = [2.0, 5.0, 10.0];
const FREEHAND_MIN_DIST_SQ: f32 = 2.25;
const ACCENT_CYAN: egui::Color32 = egui::Color32::from_rgb(56, 189, 248);
const ACCENT_CYAN_SOFT: egui::Color32 = egui::Color32::from_rgba_premultiplied(9, 31, 41, 42);
const GLASS_BG: egui::Color32 = egui::Color32::from_rgba_premultiplied(20, 20, 24, 215);
const GLASS_BORDER: egui::Color32 = egui::Color32::from_rgba_premultiplied(40, 40, 40, 40);
const GLASS_DIVIDER: egui::Color32 = egui::Color32::from_rgba_premultiplied(28, 28, 28, 28);
const ICON_IDLE: egui::Color32 = egui::Color32::from_rgba_premultiplied(210, 210, 216, 235);
const ICON_MUTED: egui::Color32 = egui::Color32::from_rgba_premultiplied(76, 76, 82, 150);
const CAPSULE_BTN_SIZE: f32 = 28.0;
const ICON_STROKE: f32 = 1.6;

#[derive(Clone, Copy, Debug, PartialEq)]
enum OverlayViewport {
    Fullscreen,
    Virtual {
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    },
}

fn compute_overlay_viewport(monitors: &[MonitorCapture]) -> OverlayViewport {
    if monitors.len() <= 1 {
        return OverlayViewport::Fullscreen;
    }
    let infos: Vec<flashshot_core::MonitorInfo> = monitors.iter().map(|m| m.info.clone()).collect();
    let Some(bounds) = flashshot_core::VirtualBounds::from_monitors(&infos) else {
        return OverlayViewport::Fullscreen;
    };
    OverlayViewport::Virtual {
        x: bounds.min_x,
        y: bounds.min_y,
        width: (bounds.max_x - bounds.min_x).max(1.0),
        height: (bounds.max_y - bounds.min_y).max(1.0),
    }
}

fn preferred_wgpu_backends(env_override: Option<eframe::wgpu::Backends>) -> eframe::wgpu::Backends {
    if let Some(backends) = env_override {
        return backends;
    }
    #[cfg(target_os = "windows")]
    {
        // Prefer DX12 with GL fallback on Windows to avoid staging-buffer panics
        // on low-VRAM integrated GPUs running on battery.
        eframe::wgpu::Backends::DX12 | eframe::wgpu::Backends::GL
    }
    #[cfg(not(target_os = "windows"))]
    {
        eframe::wgpu::Backends::PRIMARY | eframe::wgpu::Backends::GL
    }
}

fn build_wgpu_options() -> eframe::WgpuConfiguration {
    use eframe::wgpu;

    let mut setup = eframe::egui_wgpu::WgpuSetupCreateNew::without_display_handle();
    setup.instance_descriptor.backends = preferred_wgpu_backends(wgpu::Backends::from_env());
    setup.power_preference =
        wgpu::PowerPreference::from_env().unwrap_or(wgpu::PowerPreference::LowPower);
    setup.device_descriptor = std::sync::Arc::new(|adapter| {
        let base_limits = if adapter.get_info().backend == wgpu::Backend::Gl {
            wgpu::Limits::downlevel_webgl2_defaults()
        } else {
            wgpu::Limits::default()
        };
        let max_dim = adapter.limits().max_texture_dimension_2d.min(8192);
        wgpu::DeviceDescriptor {
            label: Some("flashshot wgpu device"),
            required_limits: wgpu::Limits {
                max_texture_dimension_2d: max_dim,
                ..base_limits
            },
            ..Default::default()
        }
    });

    eframe::WgpuConfiguration {
        surface: eframe::SurfaceConfig::LOW_LATENCY,
        wgpu_setup: eframe::egui_wgpu::WgpuSetup::CreateNew(setup),
        ..Default::default()
    }
}

#[derive(Clone, Debug, PartialEq)]
struct StyledAnnotation {
    annotation: Annotation,
    color: [u8; 4],
    thickness: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ResizeHandle {
    TopLeft,
    Top,
    TopRight,
    Right,
    BottomRight,
    Bottom,
    BottomLeft,
    Left,
}

#[derive(Clone, Debug, PartialEq)]
enum DragMode {
    NewSelection { start: (f32, f32) },
    ResizeSelection { handle: ResizeHandle },
    MoveAnnotation { index: usize, last_pt: (f32, f32) },
    DrawAnnotation { start: (f32, f32) },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ShortcutAction {
    Cancel,
    Copy,
    CopyPath,
    CopyColor,
    Pin,
    Save,
    Undo,
    Redo,
}

pub fn launch(monitors: Vec<MonitorCapture>) -> eframe::Result {
    launch_with_lang(monitors, Lang::detect())
}

fn load_window_icon() -> Option<egui::IconData> {
    let bytes = include_bytes!("../../../assets/flashshot.png");
    let decoded = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .ok()?
        .into_rgba8();
    let (width, height) = decoded.dimensions();
    Some(egui::IconData {
        rgba: decoded.into_raw(),
        width,
        height,
    })
}

pub fn launch_with_lang(monitors: Vec<MonitorCapture>, lang: Lang) -> eframe::Result {
    let is_multi_monitor = monitors.len() > 1;
    let overlay_viewport = compute_overlay_viewport(&monitors);
    let win_virtual_bounds = if is_multi_monitor {
        flashshot_platform::virtual_screen_bounds_px()
    } else {
        None
    };
    let cursor_px = if is_multi_monitor {
        flashshot_platform::cursor_position_px()
    } else {
        None
    };
    // Drop raw monitor capture buffers immediately after stitching to minimize peak RAM.
    let stitched = stitch_monitors_with_layout(monitors, cursor_px, win_virtual_bounds);
    let mut viewport = egui::ViewportBuilder::default()
        .with_decorations(false)
        .with_always_on_top();
    match overlay_viewport {
        OverlayViewport::Fullscreen => {
            viewport = viewport.with_fullscreen(true);
        }
        OverlayViewport::Virtual {
            x,
            y,
            width,
            height,
        } => {
            let (pos_x, pos_y, init_w, init_h) = if let Some((vx, vy, vw, vh)) = win_virtual_bounds
            {
                let s = stitched.canvas_scale.max(1.0);
                (vx as f32 / s, vy as f32 / s, vw as f32 / s, vh as f32 / s)
            } else {
                (x, y, width, height)
            };
            viewport = viewport
                .with_fullscreen(false)
                .with_position([pos_x, pos_y])
                .with_inner_size([init_w.max(1.0), init_h.max(1.0)])
                .with_resizable(false);
        }
    }
    if let Some(icon) = load_window_icon() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        wgpu_options: build_wgpu_options(),
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "flashshot",
        options,
        Box::new(move |_cc| {
            Ok(Box::new(Overlay::new_from_layout(
                stitched,
                lang,
                win_virtual_bounds,
            )))
        }),
    )
}

pub fn launch_settings(
    lang: Lang,
    current_hotkey: String,
    config_path: String,
    wayland_note: Option<String>,
) -> eframe::Result<Option<String>> {
    use std::sync::{Arc, Mutex};

    let s = strings(lang);
    let saved_hotkey: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let saved_handle = Arc::clone(&saved_hotkey);

    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([420.0, 220.0])
        .with_resizable(false)
        .with_always_on_top();
    if let Some(icon) = load_window_icon() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        wgpu_options: build_wgpu_options(),
        viewport,
        ..Default::default()
    };

    struct SettingsApp {
        lang: Lang,
        hotkey: String,
        config_path: String,
        wayland_note: Option<String>,
        saved: Arc<Mutex<Option<String>>>,
    }

    impl eframe::App for SettingsApp {
        fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
            let ctx = ui.ctx().clone();
            let s = strings(self.lang);
            if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
            egui::CentralPanel::default().show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.heading(s.settings_title);
                    ui.add_space(10.0);

                    ui.horizontal(|ui| {
                        ui.label(s.settings_hotkey_label);
                        ui.add(egui::TextEdit::singleline(&mut self.hotkey).desired_width(220.0));
                    });

                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(s.settings_config_path_label);
                        ui.monospace(&self.config_path);
                    });

                    if let Some(note) = &self.wayland_note {
                        ui.add_space(8.0);
                        ui.label(note);
                    }

                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        if ui.button(s.settings_save).clicked() {
                            let trimmed = self.hotkey.trim();
                            if !trimmed.is_empty() {
                                if let Ok(mut guard) = self.saved.lock() {
                                    *guard = Some(trimmed.to_string());
                                }
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                        }
                        if ui.button(s.settings_close).clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    });
                });
            });
        }
    }

    eframe::run_native(
        s.settings_title,
        options,
        Box::new(move |_cc| {
            Ok(Box::new(SettingsApp {
                lang,
                hotkey: current_hotkey,
                config_path,
                wayland_note,
                saved: saved_handle,
            }))
        }),
    )?;

    let result = saved_hotkey.lock().ok().and_then(|mut g| g.take());
    Ok(result)
}

struct StitchedDesktop {
    image: RgbaImage,
    canvas_scale: f32,
    monitor_rects_px: Vec<CaptureRegion>,
    active_monitor_index: usize,
    is_multi_monitor: bool,
}

fn find_monitor_at_canvas_point(rects: &[CaptureRegion], cx: f32, cy: f32) -> usize {
    for (idx, rect) in rects.iter().enumerate() {
        if cx >= rect.x && cy >= rect.y && cx < rect.x + rect.width && cy < rect.y + rect.height {
            return idx;
        }
    }
    0
}

fn compute_canvas_screen_rect(
    viewport: egui::Rect,
    image_width: u32,
    image_height: u32,
    scale: f32,
    is_multi_monitor: bool,
) -> egui::Rect {
    if !is_multi_monitor || image_width == 0 || image_height == 0 {
        return viewport;
    }
    let s = scale.max(1.0);
    egui::Rect::from_min_size(
        viewport.min,
        egui::vec2(image_width as f32 / s, image_height as f32 / s),
    )
}

fn snap_adjacent_edges(rects: &mut [CaptureRegion]) {
    const SNAP_TOLERANCE_PX: f32 = 2.0;
    for i in 0..rects.len() {
        for j in 0..i {
            let prev = rects[j];
            let curr = rects[i];
            let h_overlap = curr.x < prev.x + prev.width && curr.x + curr.width > prev.x;
            let v_overlap = curr.y < prev.y + prev.height && curr.y + curr.height > prev.y;

            if h_overlap && (curr.y - (prev.y + prev.height)).abs() <= SNAP_TOLERANCE_PX {
                rects[i].y = prev.y + prev.height;
            } else if h_overlap && ((curr.y + curr.height) - prev.y).abs() <= SNAP_TOLERANCE_PX {
                rects[i].y = prev.y - curr.height;
            }
            if v_overlap && (curr.x - (prev.x + prev.width)).abs() <= SNAP_TOLERANCE_PX {
                rects[i].x = prev.x + prev.width;
            } else if v_overlap && ((curr.x + curr.width) - prev.x).abs() <= SNAP_TOLERANCE_PX {
                rects[i].x = prev.x - curr.width;
            }
        }
    }

    let min_x = rects.iter().map(|r| r.x).fold(f32::INFINITY, f32::min);
    let min_y = rects.iter().map(|r| r.y).fold(f32::INFINITY, f32::min);
    if min_x.is_finite() && min_y.is_finite() {
        for r in rects.iter_mut() {
            r.x -= min_x;
            r.y -= min_y;
        }
    }
}

fn stitch_monitors_with_layout(
    mut monitors: Vec<MonitorCapture>,
    cursor_px: Option<(i32, i32)>,
    virtual_bounds_px: Option<(i32, i32, i32, i32)>,
) -> StitchedDesktop {
    if monitors.is_empty() {
        return StitchedDesktop {
            image: RgbaImage::new(1, 1),
            canvas_scale: 1.0,
            monitor_rects_px: Vec::new(),
            active_monitor_index: 0,
            is_multi_monitor: false,
        };
    }
    if monitors.len() == 1 {
        let single = monitors.swap_remove(0);
        let scale = single.info.normalized_scale_factor();
        let rect = CaptureRegion {
            x: 0.0,
            y: 0.0,
            width: single.image.width() as f32,
            height: single.image.height() as f32,
        };
        return StitchedDesktop {
            image: single.image,
            canvas_scale: scale,
            monitor_rects_px: vec![rect],
            active_monitor_index: 0,
            is_multi_monitor: false,
        };
    }

    let scale = monitors
        .iter()
        .map(|monitor| monitor.info.normalized_scale_factor())
        .fold(1.0_f32, f32::max);
    let left = monitors
        .iter()
        .map(|m| m.info.x as f32)
        .fold(f32::INFINITY, f32::min);
    let top = monitors
        .iter()
        .map(|m| m.info.y as f32)
        .fold(f32::INFINITY, f32::min);

    let mut rects: Vec<CaptureRegion> = monitors
        .iter()
        .map(|monitor| {
            let factor = scale / monitor.info.normalized_scale_factor();
            CaptureRegion {
                x: ((monitor.info.x as f32 - left) * scale).round(),
                y: ((monitor.info.y as f32 - top) * scale).round(),
                width: (monitor.image.width() as f32 * factor).round().max(1.0),
                height: (monitor.image.height() as f32 * factor).round().max(1.0),
            }
        })
        .collect();
    snap_adjacent_edges(&mut rects);

    let canvas_w = rects
        .iter()
        .map(|r| (r.x + r.width).ceil())
        .fold(1.0_f32, f32::max) as u32;
    let canvas_h = rects
        .iter()
        .map(|r| (r.y + r.height).ceil())
        .fold(1.0_f32, f32::max) as u32;

    let mut canvas = RgbaImage::new(canvas_w, canvas_h);
    for (monitor, dest) in monitors.into_iter().zip(&rects) {
        let width = dest.width as u32;
        let height = dest.height as u32;
        let x = dest.x.round() as i64;
        let y = dest.y.round() as i64;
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

    let active_monitor_index = match cursor_px {
        Some((cx, cy)) => {
            let (origin_x, origin_y) = virtual_bounds_px
                .map(|(vx, vy, _, _)| (vx, vy))
                .unwrap_or((0, 0));
            let rel_x = (cx - origin_x) as f32;
            let rel_y = (cy - origin_y) as f32;
            find_monitor_at_canvas_point(&rects, rel_x, rel_y)
        }
        None => 0,
    };

    StitchedDesktop {
        image: canvas,
        canvas_scale: scale,
        monitor_rects_px: rects,
        active_monitor_index,
        is_multi_monitor: true,
    }
}

#[cfg(test)]
fn stitch_monitors(monitors: Vec<MonitorCapture>) -> RgbaImage {
    stitch_monitors_with_layout(monitors, None, None).image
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

fn format_hex_rgb(rgba: [u8; 4]) -> String {
    format!("#{:02X}{:02X}{:02X}", rgba[0], rgba[1], rgba[2])
}

fn handle_positions(sel: CaptureRegion) -> [(ResizeHandle, (f32, f32)); 8] {
    let x0 = sel.x;
    let y0 = sel.y;
    let x1 = sel.x + sel.width;
    let y1 = sel.y + sel.height;
    let xm = x0 + sel.width * 0.5;
    let ym = y0 + sel.height * 0.5;
    [
        (ResizeHandle::TopLeft, (x0, y0)),
        (ResizeHandle::Top, (xm, y0)),
        (ResizeHandle::TopRight, (x1, y0)),
        (ResizeHandle::Right, (x1, ym)),
        (ResizeHandle::BottomRight, (x1, y1)),
        (ResizeHandle::Bottom, (xm, y1)),
        (ResizeHandle::BottomLeft, (x0, y1)),
        (ResizeHandle::Left, (x0, ym)),
    ]
}

fn hit_test_resize_handle(
    pt: (f32, f32),
    sel: CaptureRegion,
    tolerance: f32,
) -> Option<ResizeHandle> {
    let tol_sq = tolerance * tolerance;
    handle_positions(sel).into_iter().find_map(|(handle, pos)| {
        let dx = pt.0 - pos.0;
        let dy = pt.1 - pos.1;
        if dx * dx + dy * dy <= tol_sq {
            Some(handle)
        } else {
            None
        }
    })
}

fn apply_resize_handle(
    sel: CaptureRegion,
    handle: ResizeHandle,
    pt: (f32, f32),
    img_w: f32,
    img_h: f32,
) -> CaptureRegion {
    let mut x0 = sel.x;
    let mut y0 = sel.y;
    let mut x1 = sel.x + sel.width;
    let mut y1 = sel.y + sel.height;
    let cx = pt.0.clamp(0.0, img_w);
    let cy = pt.1.clamp(0.0, img_h);
    match handle {
        ResizeHandle::TopLeft => {
            x0 = cx;
            y0 = cy;
        }
        ResizeHandle::Top => {
            y0 = cy;
        }
        ResizeHandle::TopRight => {
            x1 = cx;
            y0 = cy;
        }
        ResizeHandle::Right => {
            x1 = cx;
        }
        ResizeHandle::BottomRight => {
            x1 = cx;
            y1 = cy;
        }
        ResizeHandle::Bottom => {
            y1 = cy;
        }
        ResizeHandle::BottomLeft => {
            x0 = cx;
            y1 = cy;
        }
        ResizeHandle::Left => {
            x0 = cx;
        }
    }
    let left = x0.min(x1);
    let right = x0.max(x1);
    let top = y0.min(y1);
    let bottom = y0.max(y1);
    CaptureRegion {
        x: left,
        y: top,
        width: (right - left).max(1.0).min((img_w - left).max(1.0)),
        height: (bottom - top).max(1.0).min((img_h - top).max(1.0)),
    }
}

fn resize_cursor_icon(handle: ResizeHandle) -> egui::CursorIcon {
    match handle {
        ResizeHandle::TopLeft | ResizeHandle::BottomRight => egui::CursorIcon::ResizeNwSe,
        ResizeHandle::TopRight | ResizeHandle::BottomLeft => egui::CursorIcon::ResizeNeSw,
        ResizeHandle::Top | ResizeHandle::Bottom => egui::CursorIcon::ResizeVertical,
        ResizeHandle::Left | ResizeHandle::Right => egui::CursorIcon::ResizeHorizontal,
    }
}

fn point_to_segment_dist(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let abx = b.0 - a.0;
    let aby = b.1 - a.1;
    let len_sq = abx * abx + aby * aby;
    if len_sq <= f32::EPSILON {
        return ((p.0 - a.0).powi(2) + (p.1 - a.1).powi(2)).sqrt();
    }
    let t = (((p.0 - a.0) * abx + (p.1 - a.1) * aby) / len_sq).clamp(0.0, 1.0);
    let proj_x = a.0 + t * abx;
    let proj_y = a.1 + t * aby;
    ((p.0 - proj_x).powi(2) + (p.1 - proj_y).powi(2)).sqrt()
}

fn point_in_region(p: (f32, f32), region: CaptureRegion, pad: f32) -> bool {
    p.0 >= region.x - pad
        && p.0 <= region.x + region.width + pad
        && p.1 >= region.y - pad
        && p.1 <= region.y + region.height + pad
}

fn hit_test_annotation(styled: &StyledAnnotation, pt: (f32, f32), tolerance: f32) -> bool {
    match &styled.annotation {
        Annotation::Arrow { from, to } => {
            point_to_segment_dist(pt, *from, *to) <= tolerance + styled.thickness
        }
        Annotation::Rectangle(r) => {
            let x0 = r.x;
            let y0 = r.y;
            let x1 = r.x + r.width;
            let y1 = r.y + r.height;
            let tol = tolerance + styled.thickness * 0.5;
            point_to_segment_dist(pt, (x0, y0), (x1, y0)) <= tol
                || point_to_segment_dist(pt, (x1, y0), (x1, y1)) <= tol
                || point_to_segment_dist(pt, (x1, y1), (x0, y1)) <= tol
                || point_to_segment_dist(pt, (x0, y1), (x0, y0)) <= tol
        }
        Annotation::Ellipse(r) => {
            let rx = (r.width * 0.5).max(1.0);
            let ry = (r.height * 0.5).max(1.0);
            let cx = r.x + rx;
            let cy = r.y + ry;
            let norm = (((pt.0 - cx) / rx).powi(2) + ((pt.1 - cy) / ry).powi(2)).sqrt();
            let avg_r = (rx + ry) * 0.5;
            (norm - 1.0).abs() * avg_r <= tolerance + styled.thickness
        }
        Annotation::Text { at, text } => {
            let width = (text.chars().count().max(1) as f32) * 18.0;
            let height = 24.0;
            point_in_region(
                pt,
                CaptureRegion {
                    x: at.0,
                    y: at.1,
                    width,
                    height,
                },
                tolerance,
            )
        }
        Annotation::Pen { points } => {
            let tol = tolerance + styled.thickness * 0.5;
            if points.len() == 1 {
                point_to_segment_dist(pt, points[0], points[0]) <= tol
            } else {
                points
                    .windows(2)
                    .any(|w| point_to_segment_dist(pt, w[0], w[1]) <= tol)
            }
        }
        Annotation::Highlighter { points } => {
            let tol = tolerance + highlighter_width(styled.thickness) * 0.5;
            if points.len() == 1 {
                point_to_segment_dist(pt, points[0], points[0]) <= tol
            } else {
                points
                    .windows(2)
                    .any(|w| point_to_segment_dist(pt, w[0], w[1]) <= tol)
            }
        }
        Annotation::Step { at, .. } => {
            let dx = pt.0 - at.0;
            let dy = pt.1 - at.1;
            let r = step_radius(styled.thickness) + tolerance;
            dx * dx + dy * dy <= r * r
        }
        Annotation::Pixelate(r) | Annotation::Blur(r) | Annotation::Censor(r) => {
            point_in_region(pt, *r, tolerance)
        }
    }
}

fn find_topmost_annotation(
    annotations: &[StyledAnnotation],
    pt: (f32, f32),
    tolerance: f32,
) -> Option<usize> {
    annotations
        .iter()
        .enumerate()
        .rev()
        .find_map(|(idx, ann)| hit_test_annotation(ann, pt, tolerance).then_some(idx))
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

#[cfg(test)]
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

#[allow(clippy::too_many_arguments)]
fn resolve_shortcut(
    escape: bool,
    enter: bool,
    ctrl: bool,
    shift: bool,
    c: bool,
    s: bool,
    z: bool,
    y: bool,
    h: bool,
    p: bool,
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
    if ctrl && shift && c {
        Some(ShortcutAction::CopyPath)
    } else if enter || (ctrl && c) {
        Some(ShortcutAction::Copy)
    } else if ctrl && (y || (shift && z)) {
        Some(ShortcutAction::Redo)
    } else if ctrl && z {
        Some(ShortcutAction::Undo)
    } else if h || (shift && c) {
        Some(ShortcutAction::CopyColor)
    } else if p {
        Some(ShortcutAction::Pin)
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
        Annotation::Ellipse(region) => Annotation::Ellipse(CaptureRegion {
            x: region.x + dx,
            y: region.y + dy,
            width: region.width,
            height: region.height,
        }),
        Annotation::Text { at, text } => Annotation::Text {
            at: (at.0 + dx, at.1 + dy),
            text: text.clone(),
        },
        Annotation::Pen { points } => Annotation::Pen {
            points: points.iter().map(|(x, y)| (x + dx, y + dy)).collect(),
        },
        Annotation::Highlighter { points } => Annotation::Highlighter {
            points: points.iter().map(|(x, y)| (x + dx, y + dy)).collect(),
        },
        Annotation::Step { at, number } => Annotation::Step {
            at: (at.0 + dx, at.1 + dy),
            number: *number,
        },
        Annotation::Pixelate(region) => Annotation::Pixelate(CaptureRegion {
            x: region.x + dx,
            y: region.y + dy,
            width: region.width,
            height: region.height,
        }),
        Annotation::Blur(region) => Annotation::Blur(CaptureRegion {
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

fn pixelate_block_size(thickness: f32) -> u32 {
    (thickness * 2.5).round().clamp(4.0, 48.0) as u32
}

fn blur_radius(thickness: f32) -> usize {
    (thickness * 1.5).round().clamp(2.0, 24.0) as usize
}

fn highlighter_width(thickness: f32) -> f32 {
    (thickness * 4.0).clamp(8.0, 48.0)
}

fn step_radius(thickness: f32) -> f32 {
    (12.0 + thickness * 0.6).clamp(12.0, 26.0)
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
        let stroke = styled.thickness.round().clamp(MIN_THICKNESS, MAX_THICKNESS) as i32;
        match translated {
            Annotation::Pixelate(region) => {
                apply_pixelate(output, region, pixelate_block_size(styled.thickness));
            }
            Annotation::Blur(region) => {
                apply_blur(output, region, blur_radius(styled.thickness));
            }
            Annotation::Censor(region) => fill_region(output, region, CENSOR_COLOR),
            Annotation::Rectangle(region) => outline_region(output, region, styled.color, stroke),
            Annotation::Ellipse(region) => draw_ellipse(output, region, styled.color, stroke),
            Annotation::Arrow { from, to } => draw_arrow(output, from, to, styled.color, stroke),
            Annotation::Text { at, text } => draw_text(output, at, &text, styled.color),
            Annotation::Pen { points } => draw_polyline(output, &points, styled.color, stroke),
            Annotation::Highlighter { points } => {
                let width = highlighter_width(styled.thickness).round() as i32;
                draw_highlighter(output, &points, styled.color, width);
            }
            Annotation::Step { at, number } => {
                draw_step(
                    output,
                    at,
                    number,
                    styled.color,
                    step_radius(styled.thickness),
                );
            }
        }
    }
}

struct Overlay {
    image: RgbaImage,
    texture: Option<egui::TextureHandle>,
    canvas_scale: f32,
    monitor_rects_px: Vec<CaptureRegion>,
    active_monitor_index: usize,
    is_multi_monitor: bool,
    virtual_bounds_px: Option<(i32, i32, i32, i32)>,
    #[cfg(target_os = "windows")]
    virtual_apply_attempts: u8,
    lang: Lang,
    tool: Tool,
    active_color: [u8; 4],
    thickness: f32,
    selection: Option<CaptureRegion>,
    drag_mode: Option<DragMode>,
    drag_current: Option<(f32, f32)>,
    hover_pixel: Option<(u32, u32)>,
    freehand_points: Vec<(f32, f32)>,
    annotations: Vec<StyledAnnotation>,
    redo_stack: Vec<StyledAnnotation>,
    text_input: String,
    clipboard: SystemClipboard,
    toolbar_size: egui::Vec2,
    toolbar_custom_pos: Option<egui::Pos2>,
    color_popover_open: bool,
    show_loupe: bool,
    pinned: bool,
    finished: bool,
    status: Option<String>,
}

impl Overlay {
    #[cfg(test)]
    fn new(image: RgbaImage) -> Self {
        Self::new_with_lang(image, Lang::En)
    }

    #[cfg(test)]
    fn new_with_lang(image: RgbaImage, lang: Lang) -> Self {
        let stitched = StitchedDesktop {
            image,
            canvas_scale: 1.0,
            monitor_rects_px: Vec::new(),
            active_monitor_index: 0,
            is_multi_monitor: false,
        };
        Self::new_from_layout(stitched, lang, None)
    }

    fn new_from_layout(
        stitched: StitchedDesktop,
        lang: Lang,
        virtual_bounds_px: Option<(i32, i32, i32, i32)>,
    ) -> Self {
        Self {
            image: stitched.image,
            texture: None,
            canvas_scale: stitched.canvas_scale,
            monitor_rects_px: stitched.monitor_rects_px,
            active_monitor_index: stitched.active_monitor_index,
            is_multi_monitor: stitched.is_multi_monitor,
            virtual_bounds_px,
            #[cfg(target_os = "windows")]
            virtual_apply_attempts: 0,
            lang,
            tool: Tool::Select,
            active_color: COLOR_PRESETS[0],
            thickness: DEFAULT_THICKNESS,
            selection: None,
            drag_mode: None,
            drag_current: None,
            hover_pixel: None,
            freehand_points: Vec::new(),
            annotations: Vec::new(),
            redo_stack: Vec::new(),
            text_input: strings(lang).default_text.into(),
            clipboard: SystemClipboard,
            toolbar_size: egui::vec2(52.0, 560.0),
            toolbar_custom_pos: None,
            color_popover_open: false,
            show_loupe: true,
            pinned: false,
            finished: false,
            status: None,
        }
    }

    fn export_image(&self) -> RgbaImage {
        render_export(&self.image, self.selection, &self.annotations)
    }

    fn push_annotation(&mut self, styled: StyledAnnotation) {
        self.redo_stack.clear();
        self.annotations.push(styled);
    }

    fn next_step_number(&self) -> u32 {
        self.annotations
            .iter()
            .filter(|item| matches!(item.annotation, Annotation::Step { .. }))
            .count() as u32
            + 1
    }

    fn undo(&mut self) -> bool {
        if let Some(last) = self.annotations.pop() {
            self.redo_stack.push(last);
            true
        } else {
            false
        }
    }

    fn redo(&mut self) -> bool {
        if let Some(item) = self.redo_stack.pop() {
            self.annotations.push(item);
            true
        } else {
            false
        }
    }

    fn release_resources(&mut self) {
        self.texture = None;
        self.image = RgbaImage::new(0, 0);
        self.annotations.clear();
        self.annotations.shrink_to_fit();
        self.redo_stack.clear();
        self.redo_stack.shrink_to_fit();
        self.freehand_points.clear();
        self.freehand_points.shrink_to_fit();
        self.drag_mode = None;
        self.drag_current = None;
        self.hover_pixel = None;
        self.monitor_rects_px.clear();
        self.monitor_rects_px.shrink_to_fit();
        self.virtual_bounds_px = None;
        self.is_multi_monitor = false;
        self.finished = true;
    }

    fn cancel(&mut self, ctx: &egui::Context) {
        self.release_resources();
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    fn pin_selection(&mut self, ctx: &egui::Context) {
        let cropped = self.export_image();
        let (pw, ph) = cropped.dimensions();
        if pw == 0 || ph == 0 {
            return;
        }
        let ppp = ctx.pixels_per_point().max(1.0);
        let logical_w = (pw as f32 / ppp).max(64.0);
        let logical_h = (ph as f32 / ppp).max(64.0);
        self.image = cropped;
        self.texture = None;
        self.selection = None;
        self.monitor_rects_px.clear();
        self.monitor_rects_px.shrink_to_fit();
        self.virtual_bounds_px = None;
        self.is_multi_monitor = false;
        self.annotations.clear();
        self.annotations.shrink_to_fit();
        self.redo_stack.clear();
        self.redo_stack.shrink_to_fit();
        self.freehand_points.clear();
        self.freehand_points.shrink_to_fit();
        self.drag_mode = None;
        self.drag_current = None;
        self.hover_pixel = None;
        self.status = None;
        self.pinned = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Decorations(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(
            egui::WindowLevel::AlwaysOnTop,
        ));
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(
            logical_w, logical_h,
        )));
    }

    fn copy_hovered_color(&mut self) {
        let s = strings(self.lang);
        let Some((px, py)) = self.hover_pixel else {
            return;
        };
        if px >= self.image.width() || py >= self.image.height() {
            return;
        }
        let rgba = self.image.get_pixel(px, py).0;
        let hex = format_hex_rgb(rgba);
        match self.clipboard.copy_text(&hex) {
            Ok(()) => self.status = Some(format!("{} {hex}", s.status_copied_color)),
            Err(_) => self.status = Some(format!("{}: {hex}", s.status_copy_text_failed)),
        }
    }

    fn finish_copy_path(&mut self, ctx: &egui::Context) {
        let s = strings(self.lang);
        let exported = self.export_image();
        let output_path = default_output_path();
        let save_result = exported.save(&output_path);
        drop(exported);
        match save_result {
            Ok(()) => {
                let path_str = output_path.to_string_lossy().to_string();
                match self.clipboard.copy_text(&path_str) {
                    Ok(()) => {
                        self.status = Some(format!("{} {path_str}", s.status_copied_path));
                        self.release_resources();
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    Err(_) => {
                        self.status = Some(format!("{} {path_str}", s.status_saved));
                    }
                }
            }
            Err(error) => {
                self.status = Some(format!("{}: {error}", s.status_save_failed));
            }
        }
    }

    fn finish(&mut self, ctx: &egui::Context, save: bool) {
        let s = strings(self.lang);
        let exported = self.export_image();
        let result = if save {
            let output_path = default_output_path();
            exported
                .save(&output_path)
                .map_err(|error| format!("{}: {error}", s.status_save_failed))
                .map(|()| format!("{} {}", s.status_saved, output_path.display()))
        } else {
            self.clipboard
                .copy_image(&exported)
                .map_err(|error| format!("{}: {error}", s.status_copy_failed))
                .map(|()| s.status_copied.into())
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

    fn image_tolerance(&self, rect: egui::Rect, screen_px: f32) -> f32 {
        if rect.width() <= 0.0 {
            return screen_px;
        }
        screen_px * (self.image.width() as f32 / rect.width()).max(0.1)
    }

    fn active_selection_preview(&self) -> Option<CaptureRegion> {
        if let (Some(DragMode::NewSelection { start }), Some(current)) =
            (&self.drag_mode, self.drag_current)
        {
            return Some(CaptureRegion::from_points(*start, current));
        }
        self.selection
    }

    fn active_annotation_preview(&self) -> Option<StyledAnnotation> {
        let (Some(DragMode::DrawAnnotation { start }), Some(current)) =
            (&self.drag_mode, self.drag_current)
        else {
            return None;
        };
        let start = *start;
        let region = CaptureRegion::from_points(start, current);
        let annotation = match self.tool {
            Tool::Select => return None,
            Tool::Arrow => Annotation::Arrow {
                from: start,
                to: current,
            },
            Tool::Rectangle => Annotation::Rectangle(region),
            Tool::Ellipse => Annotation::Ellipse(region),
            Tool::Text => Annotation::Text {
                at: start,
                text: self.text_input.clone(),
            },
            Tool::Pen => Annotation::Pen {
                points: self.freehand_points.clone(),
            },
            Tool::Highlighter => Annotation::Highlighter {
                points: self.freehand_points.clone(),
            },
            Tool::Step => Annotation::Step {
                at: current,
                number: self.next_step_number(),
            },
            Tool::Pixelate => Annotation::Pixelate(region),
            Tool::Blur => Annotation::Blur(region),
            Tool::Censor => Annotation::Censor(region),
        };
        Some(StyledAnnotation {
            annotation,
            color: self.active_color,
            thickness: self.thickness,
        })
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if self.pinned {
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.cancel(ctx);
            }
            return;
        }
        let wants_keyboard = ctx.egui_wants_keyboard_input();
        let action = ctx.input(|input| {
            let ctrl = input.modifiers.ctrl || input.modifiers.command;
            let shift = input.modifiers.shift;
            resolve_shortcut(
                input.key_pressed(egui::Key::Escape),
                input.key_pressed(egui::Key::Enter),
                ctrl,
                shift,
                input.key_pressed(egui::Key::C),
                input.key_pressed(egui::Key::S),
                input.key_pressed(egui::Key::Z),
                input.key_pressed(egui::Key::Y),
                input.key_pressed(egui::Key::H),
                input.key_pressed(egui::Key::P),
                wants_keyboard,
            )
        });
        match action {
            Some(ShortcutAction::Cancel) => self.cancel(ctx),
            Some(ShortcutAction::Copy) => self.finish(ctx, false),
            Some(ShortcutAction::CopyPath) => self.finish_copy_path(ctx),
            Some(ShortcutAction::CopyColor) => self.copy_hovered_color(),
            Some(ShortcutAction::Pin) => self.pin_selection(ctx),
            Some(ShortcutAction::Save) => self.finish(ctx, true),
            Some(ShortcutAction::Undo) => {
                self.undo();
            }
            Some(ShortcutAction::Redo) => {
                self.redo();
            }
            None => {}
        }
    }

    fn render_loupe(
        &self,
        painter: &egui::Painter,
        viewport: egui::Rect,
        pointer_pos: egui::Pos2,
        px: u32,
        py: u32,
    ) {
        if self.image.width() == 0 || self.image.height() == 0 {
            return;
        }
        let grid_px = LOUPE_GRID as f32 * LOUPE_ZOOM;
        let label_h = 20.0;
        let pad = 4.0;
        let card_w = grid_px + pad * 2.0;
        let card_h = grid_px + label_h + pad * 2.0;
        let offset = 18.0;
        let mut x = pointer_pos.x + offset;
        let mut y = pointer_pos.y + offset;
        if x + card_w + EDGE_PADDING > viewport.right() {
            x = pointer_pos.x - offset - card_w;
        }
        if y + card_h + EDGE_PADDING > viewport.bottom() {
            y = pointer_pos.y - offset - card_h;
        }
        x = x.clamp(
            viewport.left() + EDGE_PADDING,
            (viewport.right() - card_w - EDGE_PADDING).max(viewport.left() + EDGE_PADDING),
        );
        y = y.clamp(
            viewport.top() + EDGE_PADDING,
            (viewport.bottom() - card_h - EDGE_PADDING).max(viewport.top() + EDGE_PADDING),
        );

        let card_rect = egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(card_w, card_h));
        painter.rect_filled(
            card_rect,
            6.0,
            egui::Color32::from_rgba_unmultiplied(20, 20, 24, 240),
        );
        painter.rect_stroke(
            card_rect,
            6.0,
            egui::Stroke::new(
                1.0,
                egui::Color32::from_rgba_unmultiplied(255, 255, 255, 55),
            ),
            egui::StrokeKind::Inside,
        );

        let grid_origin = egui::pos2(x + pad, y + pad);
        let half = LOUPE_GRID / 2;
        let img_w = self.image.width() as i32;
        let img_h = self.image.height() as i32;
        for dy in -half..=half {
            for dx in -half..=half {
                let sx = px as i32 + dx;
                let sy = py as i32 + dy;
                let c = if sx >= 0 && sy >= 0 && sx < img_w && sy < img_h {
                    let p = self.image.get_pixel(sx as u32, sy as u32).0;
                    egui::Color32::from_rgba_unmultiplied(p[0], p[1], p[2], 255)
                } else {
                    egui::Color32::BLACK
                };
                let cell = egui::Rect::from_min_size(
                    egui::pos2(
                        grid_origin.x + (dx + half) as f32 * LOUPE_ZOOM,
                        grid_origin.y + (dy + half) as f32 * LOUPE_ZOOM,
                    ),
                    egui::vec2(LOUPE_ZOOM, LOUPE_ZOOM),
                );
                painter.rect_filled(cell, 0.0, c);
            }
        }
        let center_cell = egui::Rect::from_min_size(
            egui::pos2(
                grid_origin.x + half as f32 * LOUPE_ZOOM,
                grid_origin.y + half as f32 * LOUPE_ZOOM,
            ),
            egui::vec2(LOUPE_ZOOM, LOUPE_ZOOM),
        );
        painter.rect_stroke(
            center_cell,
            0.0,
            egui::Stroke::new(1.0, egui::Color32::WHITE),
            egui::StrokeKind::Outside,
        );

        let center_rgba = self.image.get_pixel(px, py).0;
        let hex = format_hex_rgb(center_rgba);
        let info_y = grid_origin.y + grid_px + 3.0;
        let swatch_rect = egui::Rect::from_min_size(
            egui::pos2(grid_origin.x, info_y + 2.0),
            egui::vec2(10.0, 10.0),
        );
        painter.rect_filled(
            swatch_rect,
            2.0,
            egui::Color32::from_rgba_unmultiplied(
                center_rgba[0],
                center_rgba[1],
                center_rgba[2],
                255,
            ),
        );
        painter.text(
            egui::pos2(grid_origin.x + 14.0, info_y + 7.0),
            egui::Align2::LEFT_CENTER,
            format!("{px},{py} {hex}"),
            egui::FontId::monospace(9.5),
            egui::Color32::WHITE,
        );
    }

    fn render_toolbar(
        &mut self,
        ctx: &egui::Context,
        viewport: egui::Rect,
        anchor_viewport: egui::Rect,
        sel_screen_rect: Option<egui::Rect>,
    ) {
        let s = strings(self.lang);
        let default_pos = vertical_toolbar_pos(sel_screen_rect, self.toolbar_size, anchor_viewport);
        let base_pos = self.toolbar_custom_pos.unwrap_or(default_pos);
        let clamped_pos = clamp_toolbar_pos(base_pos, self.toolbar_size, viewport);
        if self.toolbar_custom_pos.is_some() {
            self.toolbar_custom_pos = Some(clamped_pos);
        }

        let mut new_custom_pos = self.toolbar_custom_pos;
        let area = egui::Area::new(egui::Id::unique("flashshot_floating_toolbar"))
            .order(egui::Order::Foreground)
            .fixed_pos(clamped_pos)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(GLASS_BG)
                    .stroke(egui::Stroke::new(1.0, GLASS_BORDER))
                    .corner_radius(egui::CornerRadius::same(18))
                    .shadow(egui::Shadow {
                        offset: [0, 8],
                        blur: 20,
                        spread: 0,
                        color: egui::Color32::from_rgba_unmultiplied(0, 0, 0, 110),
                    })
                    .inner_margin(egui::Margin::symmetric(6, 8))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(2.0, 3.0);
                        ui.set_min_width(36.0);
                        ui.vertical_centered(|ui| {
                            // Draggable grip handle
                            let (grip_rect, grip_resp) = ui.allocate_exact_size(
                                egui::vec2(CAPSULE_BTN_SIZE, 10.0),
                                egui::Sense::drag(),
                            );
                            let grip_color = if grip_resp.hovered() || grip_resp.dragged() {
                                ACCENT_CYAN
                            } else {
                                egui::Color32::from_rgba_unmultiplied(255, 255, 255, 95)
                            };
                            let gy = grip_rect.center().y;
                            let gx = grip_rect.center().x;
                            ui.painter().line_segment(
                                [
                                    egui::pos2(gx - 9.0, gy - 2.0),
                                    egui::pos2(gx + 9.0, gy - 2.0),
                                ],
                                egui::Stroke::new(1.4, grip_color),
                            );
                            ui.painter().line_segment(
                                [
                                    egui::pos2(gx - 9.0, gy + 2.0),
                                    egui::pos2(gx + 9.0, gy + 2.0),
                                ],
                                egui::Stroke::new(1.4, grip_color),
                            );
                            if grip_resp.dragged() {
                                let delta = grip_resp.drag_delta();
                                let moved = new_custom_pos.unwrap_or(clamped_pos) + delta;
                                new_custom_pos =
                                    Some(clamp_toolbar_pos(moved, self.toolbar_size, viewport));
                            }
                            if grip_resp.hovered() || grip_resp.dragged() {
                                ui.ctx().set_cursor_icon(if grip_resp.dragged() {
                                    egui::CursorIcon::Grabbing
                                } else {
                                    egui::CursorIcon::Grab
                                });
                            }
                            grip_resp.on_hover_text(s.drag_toolbar_tooltip);

                            // Mini header: Cancel (x), Pin, ES/EN toggle
                            if glass_icon_button(ui, VectorIcon::Close, false, true)
                                .on_hover_text(format!("{} (Esc)", s.cancel_tooltip))
                                .clicked()
                            {
                                self.cancel(ctx);
                            }
                            if glass_icon_button(ui, VectorIcon::Pin, self.pinned, true)
                                .on_hover_text(s.pin_tooltip)
                                .clicked()
                            {
                                self.pin_selection(ctx);
                            }
                            let (lang_rect, lang_resp) = ui.allocate_exact_size(
                                egui::vec2(CAPSULE_BTN_SIZE, 20.0),
                                egui::Sense::click(),
                            );
                            if lang_resp.hovered() {
                                ui.painter().rect_filled(
                                    lang_rect,
                                    6.0,
                                    egui::Color32::from_rgba_unmultiplied(255, 255, 255, 24),
                                );
                            }
                            ui.painter().text(
                                lang_rect.center(),
                                egui::Align2::CENTER_CENTER,
                                self.lang.code(),
                                egui::FontId::monospace(9.5),
                                if lang_resp.hovered() {
                                    ACCENT_CYAN
                                } else {
                                    ICON_IDLE
                                },
                            );
                            if lang_resp.on_hover_text(s.lang_tooltip).clicked() {
                                self.lang = self.lang.toggle();
                            }

                            paint_glass_divider(ui, 26.0);

                            // Core annotation tools with crisp vector icons
                            for (tool, icon, label) in [
                                (Tool::Select, VectorIcon::Select, s.tool_select),
                                (Tool::Pen, VectorIcon::Pen, s.tool_pen),
                                (Tool::Arrow, VectorIcon::Arrow, s.tool_arrow),
                                (Tool::Rectangle, VectorIcon::Rect, s.tool_rect),
                                (Tool::Ellipse, VectorIcon::Ellipse, s.tool_ellipse),
                                (
                                    Tool::Highlighter,
                                    VectorIcon::Highlighter,
                                    s.tool_highlighter,
                                ),
                                (Tool::Text, VectorIcon::Text, s.tool_text),
                                (Tool::Blur, VectorIcon::Blur, s.tool_blur),
                                (Tool::Pixelate, VectorIcon::Pixelate, s.tool_pixelate),
                                (Tool::Censor, VectorIcon::Censor, s.tool_censor),
                                (Tool::Step, VectorIcon::Step, s.tool_step),
                            ] {
                                let active = self.tool == tool;
                                if glass_icon_button(ui, icon, active, true)
                                    .on_hover_text(label)
                                    .clicked()
                                {
                                    self.tool = tool;
                                }
                            }

                            if glass_icon_button(ui, VectorIcon::Loupe, self.show_loupe, true)
                                .on_hover_text(s.eyedropper_tooltip)
                                .clicked()
                            {
                                self.show_loupe = !self.show_loupe;
                            }

                            paint_glass_divider(ui, 26.0);

                            // Three visual thickness presets (S / M / L) as circles
                            let size_row_tips = [
                                s.thickness_small_tooltip,
                                s.thickness_medium_tooltip,
                                s.thickness_large_tooltip,
                            ];
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing = egui::vec2(2.0, 0.0);
                                let active_idx = nearest_thickness_preset(self.thickness);
                                for (idx, (preset, radius)) in THICKNESS_PRESETS
                                    .iter()
                                    .zip([2.3_f32, 3.8, 5.2])
                                    .enumerate()
                                {
                                    let is_active = idx == active_idx;
                                    let (dot_rect, dot_resp) = ui.allocate_exact_size(
                                        egui::vec2(13.0, 18.0),
                                        egui::Sense::click(),
                                    );
                                    let center = dot_rect.center();
                                    let color = if is_active {
                                        ACCENT_CYAN
                                    } else if dot_resp.hovered() {
                                        egui::Color32::WHITE
                                    } else {
                                        egui::Color32::from_rgba_unmultiplied(210, 210, 220, 175)
                                    };
                                    if is_active {
                                        ui.painter().circle_stroke(
                                            center,
                                            radius + 1.8,
                                            egui::Stroke::new(
                                                1.0,
                                                egui::Color32::from_rgba_unmultiplied(
                                                    56, 189, 248, 120,
                                                ),
                                            ),
                                        );
                                    }
                                    ui.painter().circle_filled(center, radius, color);
                                    if dot_resp.on_hover_text(size_row_tips[idx]).clicked() {
                                        self.thickness = *preset;
                                    }
                                }
                            });

                            // Compact multicolor ring color indicator
                            let (color_rect, color_resp) = ui.allocate_exact_size(
                                egui::vec2(CAPSULE_BTN_SIZE, CAPSULE_BTN_SIZE),
                                egui::Sense::click(),
                            );
                            paint_color_ring(ui.painter(), color_rect.center(), self.active_color);
                            if self.color_popover_open || color_resp.hovered() {
                                ui.painter().circle_stroke(
                                    color_rect.center(),
                                    12.5,
                                    egui::Stroke::new(1.0, ACCENT_CYAN),
                                );
                            }
                            if color_resp.on_hover_text(s.color_picker_tooltip).clicked() {
                                self.color_popover_open = !self.color_popover_open;
                            }

                            paint_glass_divider(ui, 26.0);

                            // Compact footer: Undo, Redo, Copy (primary), Save, Copy Path
                            let can_undo = !self.annotations.is_empty();
                            if glass_icon_button(ui, VectorIcon::Undo, false, can_undo)
                                .on_hover_text(s.undo_tooltip)
                                .clicked()
                            {
                                self.undo();
                            }
                            let can_redo = !self.redo_stack.is_empty();
                            if glass_icon_button(ui, VectorIcon::Redo, false, can_redo)
                                .on_hover_text(s.redo_tooltip)
                                .clicked()
                            {
                                self.redo();
                            }
                            if glass_icon_button(ui, VectorIcon::Copy, true, true)
                                .on_hover_text(format!("{} ({})", s.copy, s.copy_tooltip))
                                .clicked()
                            {
                                self.finish(ctx, false);
                            }
                            if glass_icon_button(ui, VectorIcon::Save, false, true)
                                .on_hover_text(format!("{} ({})", s.save, s.save_tooltip))
                                .clicked()
                            {
                                self.finish(ctx, true);
                            }
                            if glass_icon_button(ui, VectorIcon::CopyPath, false, true)
                                .on_hover_text(s.copy_path_tooltip)
                                .clicked()
                            {
                                self.finish_copy_path(ctx);
                            }
                        });
                    });
            });

        self.toolbar_custom_pos = new_custom_pos;
        let measured = area.response.rect.size();
        if measured.x > 0.0 && measured.y > 0.0 {
            self.toolbar_size = measured;
        }

        // Side popover for color swatches + RGBA picker
        if self.color_popover_open {
            let pop_size = egui::vec2(174.0, 58.0);
            let pop_pos =
                side_popover_pos(clamped_pos, self.toolbar_size, pop_size, viewport, 0.55);
            egui::Area::new(egui::Id::unique("flashshot_color_popover"))
                .order(egui::Order::Tooltip)
                .fixed_pos(pop_pos)
                .show(ctx, |ui| {
                    egui::Frame::new()
                        .fill(GLASS_BG)
                        .stroke(egui::Stroke::new(1.0, GLASS_BORDER))
                        .corner_radius(egui::CornerRadius::same(12))
                        .inner_margin(egui::Margin::symmetric(8, 7))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing = egui::vec2(5.0, 4.0);
                                for preset in COLOR_PRESETS {
                                    let swatch = egui::Color32::from_rgba_unmultiplied(
                                        preset[0], preset[1], preset[2], preset[3],
                                    );
                                    let is_active = self.active_color == preset;
                                    let (rect, resp) = ui.allocate_exact_size(
                                        egui::vec2(18.0, 18.0),
                                        egui::Sense::click(),
                                    );
                                    ui.painter().circle_filled(rect.center(), 7.0, swatch);
                                    if is_active {
                                        ui.painter().circle_stroke(
                                            rect.center(),
                                            8.5,
                                            egui::Stroke::new(1.5, ACCENT_CYAN),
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
                            });
                            ui.add_space(4.0);
                            ui.add(
                                egui::Slider::new(
                                    &mut self.thickness,
                                    MIN_THICKNESS..=MAX_THICKNESS,
                                )
                                .step_by(1.0)
                                .show_value(true)
                                .trailing_fill(true),
                            );
                        });
                });
        }

        // Side popover for inline text entry when Text tool is active
        if self.tool == Tool::Text {
            let pop_size = egui::vec2(150.0, 34.0);
            let pop_pos =
                side_popover_pos(clamped_pos, self.toolbar_size, pop_size, viewport, 0.35);
            egui::Area::new(egui::Id::unique("flashshot_text_popover"))
                .order(egui::Order::Tooltip)
                .fixed_pos(pop_pos)
                .show(ctx, |ui| {
                    egui::Frame::new()
                        .fill(GLASS_BG)
                        .stroke(egui::Stroke::new(1.0, GLASS_BORDER))
                        .corner_radius(egui::CornerRadius::same(10))
                        .inner_margin(egui::Margin::symmetric(7, 5))
                        .show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut self.text_input)
                                    .desired_width(132.0)
                                    .hint_text(s.text_hint),
                            );
                        });
                });
        }

        // Compact floating status toast near bottom-center
        if let Some(status) = &self.status {
            egui::Area::new(egui::Id::unique("flashshot_status_toast"))
                .order(egui::Order::Tooltip)
                .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -18.0))
                .show(ctx, |ui| {
                    egui::Frame::new()
                        .fill(GLASS_BG)
                        .stroke(egui::Stroke::new(1.0, GLASS_BORDER))
                        .corner_radius(egui::CornerRadius::same(12))
                        .inner_margin(egui::Margin::symmetric(12, 6))
                        .show(ui, |ui| {
                            ui.colored_label(ACCENT_CYAN, status);
                        });
                });
        }
    }
}

#[derive(Clone, Copy)]
enum VectorIcon {
    Select,
    Pen,
    Arrow,
    Rect,
    Ellipse,
    Highlighter,
    Text,
    Blur,
    Pixelate,
    Censor,
    Step,
    Loupe,
    Pin,
    Close,
    Undo,
    Redo,
    Copy,
    Save,
    CopyPath,
}

fn nearest_thickness_preset(value: f32) -> usize {
    THICKNESS_PRESETS
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| {
            (*a - value)
                .abs()
                .partial_cmp(&(*b - value).abs())
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|(i, _)| i)
        .unwrap_or(0)
}

fn clamp_toolbar_pos(
    pos: egui::Pos2,
    toolbar_size: egui::Vec2,
    viewport: egui::Rect,
) -> egui::Pos2 {
    let max_x =
        (viewport.right() - toolbar_size.x - EDGE_PADDING).max(viewport.left() + EDGE_PADDING);
    let max_y =
        (viewport.bottom() - toolbar_size.y - EDGE_PADDING).max(viewport.top() + EDGE_PADDING);
    egui::pos2(
        pos.x.clamp(viewport.left() + EDGE_PADDING, max_x),
        pos.y.clamp(viewport.top() + EDGE_PADDING, max_y),
    )
}

fn vertical_toolbar_pos(
    sel_rect: Option<egui::Rect>,
    toolbar_size: egui::Vec2,
    viewport: egui::Rect,
) -> egui::Pos2 {
    let raw = match sel_rect {
        Some(sel) => {
            let right_x = sel.right() + TOOLBAR_MARGIN;
            let x = if right_x + toolbar_size.x + EDGE_PADDING <= viewport.right() {
                right_x
            } else {
                sel.left() - toolbar_size.x - TOOLBAR_MARGIN
            };
            let y = sel.center().y - toolbar_size.y * 0.5;
            egui::pos2(x, y)
        }
        None => egui::pos2(
            viewport.right() - toolbar_size.x - 16.0,
            viewport.center().y - toolbar_size.y * 0.5,
        ),
    };
    clamp_toolbar_pos(raw, toolbar_size, viewport)
}

fn side_popover_pos(
    toolbar_pos: egui::Pos2,
    toolbar_size: egui::Vec2,
    popover_size: egui::Vec2,
    viewport: egui::Rect,
    anchor_y_fraction: f32,
) -> egui::Pos2 {
    let left_x = toolbar_pos.x - popover_size.x - TOOLBAR_MARGIN;
    let x = if left_x >= viewport.left() + EDGE_PADDING {
        left_x
    } else {
        toolbar_pos.x + toolbar_size.x + TOOLBAR_MARGIN
    };
    let y = toolbar_pos.y + toolbar_size.y * anchor_y_fraction - popover_size.y * 0.5;
    clamp_toolbar_pos(egui::pos2(x, y), popover_size, viewport)
}

fn paint_glass_divider(ui: &mut egui::Ui, width: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 6.0), egui::Sense::hover());
    let y = rect.center().y;
    ui.painter().line_segment(
        [egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)],
        egui::Stroke::new(1.0, GLASS_DIVIDER),
    );
}

fn paint_color_ring(painter: &egui::Painter, center: egui::Pos2, active: [u8; 4]) {
    const SEGMENTS: usize = 20;
    let outer_r = 9.2;
    let ring_stroke = 2.6;
    for i in 0..SEGMENTS {
        let a0 = i as f32 * std::f32::consts::TAU / SEGMENTS as f32;
        let a1 = (i + 1) as f32 * std::f32::consts::TAU / SEGMENTS as f32;
        let hue = i as f32 / SEGMENTS as f32;
        let rgb = egui::ecolor::Hsva::new(hue, 0.85, 0.95, 1.0).to_srgb();
        let color = egui::Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
        let p0 = egui::pos2(center.x + a0.cos() * outer_r, center.y + a0.sin() * outer_r);
        let p1 = egui::pos2(center.x + a1.cos() * outer_r, center.y + a1.sin() * outer_r);
        painter.line_segment([p0, p1], egui::Stroke::new(ring_stroke, color));
    }
    let fill = egui::Color32::from_rgba_unmultiplied(active[0], active[1], active[2], active[3]);
    painter.circle_filled(center, 5.4, fill);
    painter.circle_stroke(
        center,
        5.4,
        egui::Stroke::new(
            0.8,
            egui::Color32::from_rgba_unmultiplied(255, 255, 255, 110),
        ),
    );
}

fn glass_icon_button(
    ui: &mut egui::Ui,
    icon: VectorIcon,
    active: bool,
    enabled: bool,
) -> egui::Response {
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(CAPSULE_BTN_SIZE, CAPSULE_BTN_SIZE), sense);
    let painter = ui.painter();

    if active {
        painter.rect_filled(rect, 9.0, ACCENT_CYAN_SOFT);
        painter.rect_stroke(
            rect,
            9.0,
            egui::Stroke::new(
                1.0,
                egui::Color32::from_rgba_unmultiplied(56, 189, 248, 120),
            ),
            egui::StrokeKind::Inside,
        );
    } else if enabled && resp.hovered() {
        painter.rect_filled(
            rect,
            9.0,
            egui::Color32::from_rgba_unmultiplied(255, 255, 255, 22),
        );
    }

    let color = if !enabled {
        ICON_MUTED
    } else if active {
        ACCENT_CYAN
    } else if resp.hovered() {
        egui::Color32::WHITE
    } else {
        ICON_IDLE
    };
    paint_vector_icon(painter, rect.center(), icon, color);
    resp
}

fn paint_vector_icon(
    painter: &egui::Painter,
    c: egui::Pos2,
    icon: VectorIcon,
    color: egui::Color32,
) {
    let stroke = egui::Stroke::new(ICON_STROKE, color);
    let thin = egui::Stroke::new(1.2, color);
    match icon {
        VectorIcon::Select => {
            let pts = vec![
                egui::pos2(c.x - 4.5, c.y - 6.0),
                egui::pos2(c.x - 4.5, c.y + 5.5),
                egui::pos2(c.x - 1.2, c.y + 2.6),
                egui::pos2(c.x + 1.2, c.y + 6.4),
                egui::pos2(c.x + 2.8, c.y + 5.5),
                egui::pos2(c.x + 0.5, c.y + 1.7),
                egui::pos2(c.x + 4.8, c.y + 1.5),
            ];
            painter.add(egui::Shape::closed_line(pts, stroke));
        }
        VectorIcon::Pen => {
            painter.line_segment(
                [
                    egui::pos2(c.x - 5.0, c.y + 4.5),
                    egui::pos2(c.x + 3.8, c.y - 4.8),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    egui::pos2(c.x - 2.2, c.y + 6.0),
                    egui::pos2(c.x + 5.5, c.y - 2.2),
                ],
                thin,
            );
            painter.line_segment(
                [
                    egui::pos2(c.x - 5.5, c.y + 6.0),
                    egui::pos2(c.x - 2.2, c.y + 6.0),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    egui::pos2(c.x + 2.8, c.y - 5.2),
                    egui::pos2(c.x + 5.8, c.y - 2.4),
                ],
                stroke,
            );
        }
        VectorIcon::Arrow => {
            let p0 = egui::pos2(c.x - 5.5, c.y + 5.5);
            let p1 = egui::pos2(c.x + 5.2, c.y - 5.2);
            painter.line_segment([p0, p1], stroke);
            painter.line_segment([p1, egui::pos2(c.x - 0.5, c.y - 5.2)], stroke);
            painter.line_segment([p1, egui::pos2(c.x + 5.2, c.y + 0.5)], stroke);
        }
        VectorIcon::Rect => {
            let r = egui::Rect::from_center_size(c, egui::vec2(12.5, 10.0));
            painter.rect_stroke(r, 2.0, stroke, egui::StrokeKind::Middle);
        }
        VectorIcon::Ellipse => {
            painter.circle_stroke(c, 6.0, stroke);
        }
        VectorIcon::Highlighter => {
            let bar = egui::Rect::from_min_max(
                egui::pos2(c.x - 6.0, c.y + 3.2),
                egui::pos2(c.x + 6.0, c.y + 6.2),
            );
            painter.rect_filled(bar, 1.0, color.linear_multiply(0.45));
            painter.line_segment(
                [
                    egui::pos2(c.x - 3.5, c.y + 2.5),
                    egui::pos2(c.x + 3.5, c.y - 5.5),
                ],
                egui::Stroke::new(3.0, color),
            );
        }
        VectorIcon::Text => {
            painter.line_segment(
                [
                    egui::pos2(c.x - 5.2, c.y - 5.2),
                    egui::pos2(c.x + 5.2, c.y - 5.2),
                ],
                stroke,
            );
            painter.line_segment(
                [egui::pos2(c.x, c.y - 5.2), egui::pos2(c.x, c.y + 6.0)],
                stroke,
            );
            painter.line_segment(
                [
                    egui::pos2(c.x - 2.6, c.y + 6.0),
                    egui::pos2(c.x + 2.6, c.y + 6.0),
                ],
                thin,
            );
        }
        VectorIcon::Blur => {
            painter.circle_stroke(c, 6.0, thin);
            painter.circle_stroke(c, 3.3, thin);
            painter.circle_filled(c, 1.4, color);
        }
        VectorIcon::Pixelate => {
            for row in -1..=1 {
                for col in -1..=1 {
                    if (row + col) % 2 == 0 {
                        let cell = egui::Rect::from_center_size(
                            egui::pos2(c.x + col as f32 * 4.2, c.y + row as f32 * 4.2),
                            egui::vec2(3.1, 3.1),
                        );
                        painter.rect_filled(cell, 0.5, color);
                    }
                }
            }
        }
        VectorIcon::Censor => {
            let r = egui::Rect::from_center_size(c, egui::vec2(13.0, 9.0));
            painter.rect_filled(r, 1.5, color.linear_multiply(0.8));
            painter.line_segment(
                [
                    egui::pos2(r.left() + 1.5, r.bottom() - 1.5),
                    egui::pos2(r.right() - 1.5, r.top() + 1.5),
                ],
                egui::Stroke::new(1.5, GLASS_BG),
            );
        }
        VectorIcon::Step => {
            painter.circle_stroke(c, 6.4, stroke);
            painter.text(
                c,
                egui::Align2::CENTER_CENTER,
                "1",
                egui::FontId::monospace(8.5),
                color,
            );
        }
        VectorIcon::Loupe => {
            let lens = egui::pos2(c.x - 1.5, c.y - 1.5);
            painter.circle_stroke(lens, 4.4, stroke);
            painter.line_segment(
                [
                    egui::pos2(lens.x + 3.2, lens.y + 3.2),
                    egui::pos2(c.x + 5.8, c.y + 5.8),
                ],
                stroke,
            );
        }
        VectorIcon::Pin => {
            painter.line_segment(
                [
                    egui::pos2(c.x - 3.5, c.y - 5.2),
                    egui::pos2(c.x + 3.5, c.y - 5.2),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    egui::pos2(c.x - 2.2, c.y - 5.2),
                    egui::pos2(c.x - 3.8, c.y + 0.5),
                ],
                thin,
            );
            painter.line_segment(
                [
                    egui::pos2(c.x + 2.2, c.y - 5.2),
                    egui::pos2(c.x + 3.8, c.y + 0.5),
                ],
                thin,
            );
            painter.line_segment(
                [
                    egui::pos2(c.x - 4.8, c.y + 0.5),
                    egui::pos2(c.x + 4.8, c.y + 0.5),
                ],
                stroke,
            );
            painter.line_segment(
                [egui::pos2(c.x, c.y + 0.5), egui::pos2(c.x, c.y + 6.2)],
                stroke,
            );
        }
        VectorIcon::Close => {
            painter.line_segment(
                [
                    egui::pos2(c.x - 4.2, c.y - 4.2),
                    egui::pos2(c.x + 4.2, c.y + 4.2),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    egui::pos2(c.x + 4.2, c.y - 4.2),
                    egui::pos2(c.x - 4.2, c.y + 4.2),
                ],
                stroke,
            );
        }
        VectorIcon::Undo => {
            painter.line_segment(
                [
                    egui::pos2(c.x - 5.0, c.y - 1.5),
                    egui::pos2(c.x + 2.5, c.y - 1.5),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    egui::pos2(c.x - 5.0, c.y - 1.5),
                    egui::pos2(c.x - 1.8, c.y - 4.6),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    egui::pos2(c.x - 5.0, c.y - 1.5),
                    egui::pos2(c.x - 1.8, c.y + 1.6),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    egui::pos2(c.x + 2.5, c.y - 1.5),
                    egui::pos2(c.x + 5.0, c.y + 1.0),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    egui::pos2(c.x + 5.0, c.y + 1.0),
                    egui::pos2(c.x + 2.5, c.y + 4.2),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    egui::pos2(c.x + 2.5, c.y + 4.2),
                    egui::pos2(c.x - 2.0, c.y + 4.2),
                ],
                thin,
            );
        }
        VectorIcon::Redo => {
            painter.line_segment(
                [
                    egui::pos2(c.x + 5.0, c.y - 1.5),
                    egui::pos2(c.x - 2.5, c.y - 1.5),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    egui::pos2(c.x + 5.0, c.y - 1.5),
                    egui::pos2(c.x + 1.8, c.y - 4.6),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    egui::pos2(c.x + 5.0, c.y - 1.5),
                    egui::pos2(c.x + 1.8, c.y + 1.6),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    egui::pos2(c.x - 2.5, c.y - 1.5),
                    egui::pos2(c.x - 5.0, c.y + 1.0),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    egui::pos2(c.x - 5.0, c.y + 1.0),
                    egui::pos2(c.x - 2.5, c.y + 4.2),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    egui::pos2(c.x - 2.5, c.y + 4.2),
                    egui::pos2(c.x + 2.0, c.y + 4.2),
                ],
                thin,
            );
        }
        VectorIcon::Copy => {
            let back = egui::Rect::from_center_size(
                egui::pos2(c.x - 1.6, c.y - 1.6),
                egui::vec2(7.6, 8.8),
            );
            let front = egui::Rect::from_center_size(
                egui::pos2(c.x + 1.8, c.y + 1.8),
                egui::vec2(7.6, 8.8),
            );
            painter.rect_stroke(back, 1.5, thin, egui::StrokeKind::Middle);
            painter.rect_filled(front, 1.5, GLASS_BG);
            painter.rect_stroke(front, 1.5, stroke, egui::StrokeKind::Middle);
        }
        VectorIcon::Save => {
            let box_r = egui::Rect::from_center_size(c, egui::vec2(11.5, 11.5));
            painter.rect_stroke(box_r, 1.6, stroke, egui::StrokeKind::Middle);
            let slot =
                egui::Rect::from_center_size(egui::pos2(c.x, c.y - 2.8), egui::vec2(5.5, 3.2));
            painter.rect_stroke(slot, 0.8, thin, egui::StrokeKind::Middle);
            let label =
                egui::Rect::from_center_size(egui::pos2(c.x, c.y + 3.0), egui::vec2(6.5, 3.5));
            painter.rect_stroke(label, 0.8, thin, egui::StrokeKind::Middle);
        }
        VectorIcon::CopyPath => {
            let left = egui::Rect::from_center_size(
                egui::pos2(c.x - 2.5, c.y + 1.2),
                egui::vec2(7.0, 4.4),
            );
            let right = egui::Rect::from_center_size(
                egui::pos2(c.x + 2.5, c.y - 1.2),
                egui::vec2(7.0, 4.4),
            );
            painter.rect_stroke(left, 2.2, stroke, egui::StrokeKind::Middle);
            painter.rect_stroke(right, 2.2, stroke, egui::StrokeKind::Middle);
        }
    }
}

impl eframe::App for Overlay {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        // Explicit opaque neutral black clear color prevents compositor alpha bleed-through.
        [0.0, 0.0, 0.0, 1.0]
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if self.finished {
            return;
        }
        self.handle_shortcuts(&ctx);
        if self.finished {
            return;
        }

        #[cfg(target_os = "windows")]
        if !self.pinned && self.virtual_apply_attempts < 8 {
            if let Some((vx, vy, vw, vh)) = self.virtual_bounds_px {
                use raw_window_handle::{HasWindowHandle, RawWindowHandle};
                if let Ok(handle) = frame.window_handle() {
                    if let RawWindowHandle::Win32(win32) = handle.as_raw() {
                        let hwnd = win32.hwnd.get();
                        let current = flashshot_platform::window_rect_px(hwnd);
                        if current != Some((vx, vy, vw, vh)) {
                            flashshot_platform::set_window_virtual_bounds(hwnd, vx, vy, vw, vh);
                            self.virtual_apply_attempts += 1;
                            ctx.request_repaint();
                        } else {
                            self.virtual_apply_attempts = 8;
                        }
                    }
                }
            }
        }
        #[cfg(not(target_os = "windows"))]
        let _ = frame;

        let rect = ui.max_rect();
        let canvas_rect = compute_canvas_screen_rect(
            rect,
            self.image.width(),
            self.image.height(),
            self.canvas_scale,
            self.is_multi_monitor && !self.pinned,
        );
        let response = ui.allocate_rect(rect, egui::Sense::click_and_drag());
        let painter = ui.painter_at(rect);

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
                canvas_rect,
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
        }

        if self.pinned {
            painter.rect_stroke(
                rect,
                0.0,
                egui::Stroke::new(1.5, SELECTION_BORDER_COLOR),
                egui::StrokeKind::Inside,
            );
            if response.drag_started() {
                ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
            if response.hovered() {
                ctx.set_cursor_icon(egui::CursorIcon::Grab);
                painter.text(
                    egui::pos2(rect.left() + 6.0, rect.bottom() - 6.0),
                    egui::Align2::LEFT_BOTTOM,
                    strings(self.lang).pinned_hint,
                    egui::FontId::monospace(10.0),
                    egui::Color32::WHITE,
                );
            }
            return;
        }

        let pointer_pos = response
            .hover_pos()
            .or_else(|| response.interact_pointer_pos());
        self.hover_pixel = pointer_pos.and_then(|pos| {
            if self.image.width() == 0 || self.image.height() == 0 {
                return None;
            }
            let pt = self.image_point(pos, canvas_rect);
            Some((
                (pt.0.floor() as u32).min(self.image.width().saturating_sub(1)),
                (pt.1.floor() as u32).min(self.image.height().saturating_sub(1)),
            ))
        });

        let handle_tol = self.image_tolerance(canvas_rect, HANDLE_HIT_RADIUS_PX);
        let ann_tol = self.image_tolerance(canvas_rect, ANNOTATION_HIT_TOLERANCE_PX);

        if response.hovered() || response.dragged() {
            let cursor = if let Some(DragMode::ResizeSelection { handle }) = self.drag_mode {
                resize_cursor_icon(handle)
            } else if matches!(self.drag_mode, Some(DragMode::MoveAnnotation { .. })) {
                egui::CursorIcon::Grabbing
            } else if self.tool == Tool::Select {
                if let Some(pos) = pointer_pos {
                    let pt = self.image_point(pos, canvas_rect);
                    if let Some(handle) = self
                        .selection
                        .and_then(|sel| hit_test_resize_handle(pt, sel, handle_tol))
                    {
                        resize_cursor_icon(handle)
                    } else if find_topmost_annotation(&self.annotations, pt, ann_tol).is_some() {
                        egui::CursorIcon::Grab
                    } else {
                        egui::CursorIcon::Crosshair
                    }
                } else {
                    egui::CursorIcon::Crosshair
                }
            } else {
                egui::CursorIcon::Crosshair
            };
            ctx.set_cursor_icon(cursor);
        }

        if response.clicked() {
            if let Some(pos) = response.interact_pointer_pos() {
                let pt = self.image_point(pos, canvas_rect);
                match self.tool {
                    Tool::Step => {
                        let number = self.next_step_number();
                        self.push_annotation(StyledAnnotation {
                            annotation: Annotation::Step { at: pt, number },
                            color: self.active_color,
                            thickness: self.thickness,
                        });
                    }
                    Tool::Text => {
                        self.push_annotation(StyledAnnotation {
                            annotation: Annotation::Text {
                                at: pt,
                                text: self.text_input.clone(),
                            },
                            color: self.active_color,
                            thickness: self.thickness,
                        });
                    }
                    _ => {}
                }
            }
        }

        if response.drag_started() {
            if let Some(pos) = response.interact_pointer_pos() {
                let pt = self.image_point(pos, canvas_rect);
                self.drag_current = Some(pt);
                if self.tool == Tool::Select {
                    if let Some(handle) = self
                        .selection
                        .and_then(|sel| hit_test_resize_handle(pt, sel, handle_tol))
                    {
                        self.drag_mode = Some(DragMode::ResizeSelection { handle });
                    } else if let Some(index) =
                        find_topmost_annotation(&self.annotations, pt, ann_tol)
                    {
                        self.drag_mode = Some(DragMode::MoveAnnotation { index, last_pt: pt });
                    } else {
                        self.drag_mode = Some(DragMode::NewSelection { start: pt });
                    }
                } else {
                    self.drag_mode = Some(DragMode::DrawAnnotation { start: pt });
                    if matches!(self.tool, Tool::Pen | Tool::Highlighter) {
                        self.freehand_points.clear();
                        self.freehand_points.push(pt);
                    }
                }
            }
        }
        if response.dragged() {
            if let Some(pos) = response.interact_pointer_pos() {
                let pt = self.image_point(pos, canvas_rect);
                self.drag_current = Some(pt);
                match &mut self.drag_mode {
                    Some(DragMode::ResizeSelection { handle }) => {
                        if let Some(sel) = self.selection {
                            self.selection = Some(apply_resize_handle(
                                sel,
                                *handle,
                                pt,
                                self.image.width() as f32,
                                self.image.height() as f32,
                            ));
                        }
                    }
                    Some(DragMode::MoveAnnotation { index, last_pt }) => {
                        let dx = pt.0 - last_pt.0;
                        let dy = pt.1 - last_pt.1;
                        if let Some(ann) = self.annotations.get_mut(*index) {
                            ann.annotation = translate_annotation(&ann.annotation, dx, dy);
                        }
                        *last_pt = pt;
                    }
                    Some(DragMode::DrawAnnotation { .. }) => {
                        if matches!(self.tool, Tool::Pen | Tool::Highlighter) {
                            let push = match self.freehand_points.last() {
                                Some(last) => {
                                    let dx = pt.0 - last.0;
                                    let dy = pt.1 - last.1;
                                    dx * dx + dy * dy >= FREEHAND_MIN_DIST_SQ
                                }
                                None => true,
                            };
                            if push {
                                self.freehand_points.push(pt);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        if response.drag_stopped() {
            let mode = self.drag_mode.take();
            let end_opt = response
                .interact_pointer_pos()
                .map(|p| self.image_point(p, canvas_rect));
            self.drag_current = None;
            if let (Some(mode), Some(end)) = (mode, end_opt) {
                match mode {
                    DragMode::NewSelection { start } => {
                        let region = CaptureRegion::from_points(start, end);
                        if region.width >= 1.0 && region.height >= 1.0 {
                            self.selection = Some(region);
                        }
                    }
                    DragMode::ResizeSelection { handle } => {
                        if let Some(sel) = self.selection {
                            self.selection = Some(apply_resize_handle(
                                sel,
                                handle,
                                end,
                                self.image.width() as f32,
                                self.image.height() as f32,
                            ));
                        }
                    }
                    DragMode::MoveAnnotation { .. } => {}
                    DragMode::DrawAnnotation { start } => {
                        let region = CaptureRegion::from_points(start, end);
                        match self.tool {
                            Tool::Select => {}
                            Tool::Arrow => self.push_annotation(StyledAnnotation {
                                annotation: Annotation::Arrow {
                                    from: start,
                                    to: end,
                                },
                                color: self.active_color,
                                thickness: self.thickness,
                            }),
                            Tool::Rectangle => self.push_annotation(StyledAnnotation {
                                annotation: Annotation::Rectangle(region),
                                color: self.active_color,
                                thickness: self.thickness,
                            }),
                            Tool::Ellipse => self.push_annotation(StyledAnnotation {
                                annotation: Annotation::Ellipse(region),
                                color: self.active_color,
                                thickness: self.thickness,
                            }),
                            Tool::Text => self.push_annotation(StyledAnnotation {
                                annotation: Annotation::Text {
                                    at: start,
                                    text: self.text_input.clone(),
                                },
                                color: self.active_color,
                                thickness: self.thickness,
                            }),
                            Tool::Pen => {
                                let mut points = std::mem::take(&mut self.freehand_points);
                                if points.last().copied() != Some(end) {
                                    points.push(end);
                                }
                                if !points.is_empty() {
                                    self.push_annotation(StyledAnnotation {
                                        annotation: Annotation::Pen { points },
                                        color: self.active_color,
                                        thickness: self.thickness,
                                    });
                                }
                            }
                            Tool::Highlighter => {
                                let mut points = std::mem::take(&mut self.freehand_points);
                                if points.last().copied() != Some(end) {
                                    points.push(end);
                                }
                                if !points.is_empty() {
                                    self.push_annotation(StyledAnnotation {
                                        annotation: Annotation::Highlighter { points },
                                        color: self.active_color,
                                        thickness: self.thickness,
                                    });
                                }
                            }
                            Tool::Step => {
                                let number = self.next_step_number();
                                self.push_annotation(StyledAnnotation {
                                    annotation: Annotation::Step { at: end, number },
                                    color: self.active_color,
                                    thickness: self.thickness,
                                });
                            }
                            Tool::Pixelate => self.push_annotation(StyledAnnotation {
                                annotation: Annotation::Pixelate(region),
                                color: self.active_color,
                                thickness: self.thickness,
                            }),
                            Tool::Blur => self.push_annotation(StyledAnnotation {
                                annotation: Annotation::Blur(region),
                                color: self.active_color,
                                thickness: self.thickness,
                            }),
                            Tool::Censor => self.push_annotation(StyledAnnotation {
                                annotation: Annotation::Censor(region),
                                color: self.active_color,
                                thickness: self.thickness,
                            }),
                        }
                    }
                }
            } else {
                self.freehand_points.clear();
            }
        }

        let active_selection = self.active_selection_preview();
        let sel_screen_rect = active_selection.map(|sel| self.region_to_screen(sel, canvas_rect));

        if let Some(sel_rect) = sel_screen_rect {
            paint_dimmed_surround(&painter, rect, sel_rect);
            painter.rect_stroke(
                sel_rect,
                0.0,
                egui::Stroke::new(2.0, SELECTION_BORDER_COLOR),
                egui::StrokeKind::Inside,
            );
            if let Some(sel) = active_selection {
                paint_resize_handles(&painter, self, sel, canvas_rect);
            }
        } else {
            painter.rect_filled(rect, 0.0, DIM_OVERLAY_COLOR);
        }

        for styled in &self.annotations {
            paint_annotation(&painter, canvas_rect, &self.image, styled);
        }
        if let Some(preview) = self.active_annotation_preview() {
            paint_annotation(&painter, canvas_rect, &self.image, &preview);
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

        if self.show_loupe && response.hovered() {
            if let (Some(pos), Some((px, py))) = (pointer_pos, self.hover_pixel) {
                self.render_loupe(&painter, rect, pos, px, py);
            }
        }

        let active_monitor_rect = self
            .monitor_rects_px
            .get(self.active_monitor_index)
            .map(|m| self.region_to_screen(*m, canvas_rect).intersect(rect))
            .filter(|r| r.is_positive())
            .unwrap_or(rect);

        self.render_toolbar(&ctx, rect, active_monitor_rect, sel_screen_rect);
    }
}

fn paint_resize_handles(
    painter: &egui::Painter,
    overlay: &Overlay,
    sel: CaptureRegion,
    viewport: egui::Rect,
) {
    let half = egui::vec2(HANDLE_SIZE * 0.5, HANDLE_SIZE * 0.5);
    for (_, img_pt) in handle_positions(sel) {
        let screen_pt = overlay.image_to_screen(img_pt, viewport);
        let handle_rect = egui::Rect::from_min_max(screen_pt - half, screen_pt + half);
        painter.rect_filled(handle_rect, 1.0, egui::Color32::WHITE);
        painter.rect_stroke(
            handle_rect,
            1.0,
            egui::Stroke::new(1.5, SELECTION_BORDER_COLOR),
            egui::StrokeKind::Outside,
        );
    }
}

fn paint_dimmed_surround(painter: &egui::Painter, viewport: egui::Rect, sel: egui::Rect) {
    let clamped = sel.intersect(viewport);
    if !clamped.is_positive() {
        painter.rect_filled(viewport, 0.0, DIM_OVERLAY_COLOR);
        return;
    }
    let top = egui::Rect::from_min_max(viewport.min, egui::pos2(viewport.right(), clamped.top()));
    let bottom =
        egui::Rect::from_min_max(egui::pos2(viewport.left(), clamped.bottom()), viewport.max);
    let left = egui::Rect::from_min_max(
        egui::pos2(viewport.left(), clamped.top()),
        egui::pos2(clamped.left(), clamped.bottom()),
    );
    let right = egui::Rect::from_min_max(
        egui::pos2(clamped.right(), clamped.top()),
        egui::pos2(viewport.right(), clamped.bottom()),
    );
    for strip in [top, bottom, left, right] {
        if strip.width() > 0.0 && strip.height() > 0.0 {
            painter.rect_filled(strip, 0.0, DIM_OVERLAY_COLOR);
        }
    }
}

fn ellipse_points_screen(rect: egui::Rect, segments: usize) -> Vec<egui::Pos2> {
    let cx = rect.center().x;
    let cy = rect.center().y;
    let rx = rect.width() * 0.5;
    let ry = rect.height() * 0.5;
    (0..segments)
        .map(|i| {
            let theta = std::f32::consts::TAU * (i as f32 / segments as f32);
            egui::pos2(cx + rx * theta.cos(), cy + ry * theta.sin())
        })
        .collect()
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
    let stroke_width = styled.thickness.clamp(MIN_THICKNESS, MAX_THICKNESS);
    match &styled.annotation {
        Annotation::Arrow { from, to } => {
            painter.arrow(
                point(*from),
                point(*to) - point(*from),
                egui::Stroke::new(stroke_width, color),
            );
        }
        Annotation::Rectangle(region) => {
            painter.rect_stroke(
                box_rect(region),
                0.0,
                egui::Stroke::new(stroke_width, color),
                egui::StrokeKind::Inside,
            );
        }
        Annotation::Ellipse(region) => {
            let r = box_rect(region);
            if r.width() > 0.5 && r.height() > 0.5 {
                let pts = ellipse_points_screen(r, 48);
                painter.add(egui::Shape::closed_line(
                    pts,
                    egui::Stroke::new(stroke_width, color),
                ));
            }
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
        Annotation::Pen { points } => {
            if points.len() == 1 {
                painter.circle_filled(point(points[0]), (stroke_width * 0.5).max(1.0), color);
            } else if points.len() >= 2 {
                let screen_pts: Vec<egui::Pos2> = points.iter().copied().map(point).collect();
                painter.add(egui::Shape::line(
                    screen_pts,
                    egui::Stroke::new(stroke_width, color),
                ));
            }
        }
        Annotation::Highlighter { points } => {
            let hi_color = egui::Color32::from_rgba_unmultiplied(
                styled.color[0],
                styled.color[1],
                styled.color[2],
                HIGHLIGHTER_ALPHA,
            );
            let hi_width = highlighter_width(styled.thickness);
            if points.len() == 1 {
                painter.circle_filled(point(points[0]), hi_width * 0.5, hi_color);
            } else if points.len() >= 2 {
                let screen_pts: Vec<egui::Pos2> = points.iter().copied().map(point).collect();
                painter.add(egui::Shape::line(
                    screen_pts,
                    egui::Stroke::new(hi_width, hi_color),
                ));
            }
        }
        Annotation::Step { at, number } => {
            let center = point(*at);
            let radius = step_radius(styled.thickness);
            let text_color = contrast_text_color(styled.color);
            let text_c32 = egui::Color32::from_rgba_unmultiplied(
                text_color[0],
                text_color[1],
                text_color[2],
                text_color[3],
            );
            painter.circle_filled(center, radius, color);
            painter.circle_stroke(center, radius, egui::Stroke::new(1.5, text_c32));
            painter.text(
                center,
                egui::Align2::CENTER_CENTER,
                number.to_string(),
                egui::FontId::proportional((radius * 1.15).max(12.0)),
                text_c32,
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
        Annotation::Blur(region) => {
            let r = box_rect(region);
            // Neutral frosted gray preview (no blue tint).
            painter.rect_filled(
                r,
                0.0,
                egui::Color32::from_rgba_unmultiplied(220, 220, 220, 95),
            );
            painter.rect_stroke(
                r,
                0.0,
                egui::Stroke::new(
                    1.0,
                    egui::Color32::from_rgba_unmultiplied(255, 255, 255, 150),
                ),
                egui::StrokeKind::Inside,
            );
        }
        Annotation::Censor(region) => {
            painter.rect_filled(box_rect(region), 0.0, egui::Color32::BLACK);
        }
    }
}

fn contrast_text_color(bg: [u8; 4]) -> [u8; 4] {
    let luminance = 0.299 * bg[0] as f32 + 0.587 * bg[1] as f32 + 0.114 * bg[2] as f32;
    if luminance > 150.0 {
        [0, 0, 0, 255]
    } else {
        [255, 255, 255, 255]
    }
}

fn apply_pixelate(image: &mut RgbaImage, region: CaptureRegion, block_size: u32) {
    let x = region.x.max(0.0) as u32;
    let y = region.y.max(0.0) as u32;
    let width = (region.width as u32).min(image.width().saturating_sub(x));
    let height = (region.height as u32).min(image.height().saturating_sub(y));
    if width == 0 || height == 0 {
        return;
    }
    let block = block_size.max(2);
    let crop = imageops::crop_imm(image, x, y, width, height).to_image();
    let tiny = imageops::resize(
        &crop,
        (width / block).max(1),
        (height / block).max(1),
        imageops::FilterType::Nearest,
    );
    let mosaic = imageops::resize(&tiny, width, height, imageops::FilterType::Nearest);
    imageops::replace(image, &mosaic, x as i64, y as i64);
}

fn box_blur_horizontal(src: &[u8], dst: &mut [u8], width: usize, height: usize, radius: usize) {
    let max_x = width - 1;
    for y in 0..height {
        let row_offset = y * width * 4;
        let mut sums = [0u32; 4];
        let window = (radius * 2 + 1) as u32;
        for i in 0..=radius {
            let idx = row_offset + i.min(max_x) * 4;
            for c in 0..4 {
                sums[c] += src[idx + c] as u32;
            }
        }
        for _ in 1..=radius {
            let idx = row_offset;
            for c in 0..4 {
                sums[c] += src[idx + c] as u32;
            }
        }
        for x in 0..width {
            let out_idx = row_offset + x * 4;
            for c in 0..4 {
                dst[out_idx + c] = ((sums[c] + window / 2) / window) as u8;
            }
            let remove_x = x.saturating_sub(radius);
            let add_x = (x + radius + 1).min(max_x);
            let rem_idx = row_offset + remove_x * 4;
            let add_idx = row_offset + add_x * 4;
            for c in 0..4 {
                sums[c] = sums[c] + src[add_idx + c] as u32 - src[rem_idx + c] as u32;
            }
        }
    }
}

fn box_blur_vertical(src: &[u8], dst: &mut [u8], width: usize, height: usize, radius: usize) {
    let max_y = height - 1;
    let stride = width * 4;
    let window = (radius * 2 + 1) as u32;
    for x in 0..width {
        let col_offset = x * 4;
        let mut sums = [0u32; 4];
        for i in 0..=radius {
            let idx = i.min(max_y) * stride + col_offset;
            for c in 0..4 {
                sums[c] += src[idx + c] as u32;
            }
        }
        for _ in 1..=radius {
            let idx = col_offset;
            for c in 0..4 {
                sums[c] += src[idx + c] as u32;
            }
        }
        for y in 0..height {
            let out_idx = y * stride + col_offset;
            for c in 0..4 {
                dst[out_idx + c] = ((sums[c] + window / 2) / window) as u8;
            }
            let remove_y = y.saturating_sub(radius);
            let add_y = (y + radius + 1).min(max_y);
            let rem_idx = remove_y * stride + col_offset;
            let add_idx = add_y * stride + col_offset;
            for c in 0..4 {
                sums[c] = sums[c] + src[add_idx + c] as u32 - src[rem_idx + c] as u32;
            }
        }
    }
}

fn apply_blur(image: &mut RgbaImage, region: CaptureRegion, radius: usize) {
    let x = (region.x.floor().max(0.0) as u32).min(image.width());
    let y = (region.y.floor().max(0.0) as u32).min(image.height());
    let right = ((region.x + region.width).ceil().max(0.0) as u32).min(image.width());
    let bottom = ((region.y + region.height).ceil().max(0.0) as u32).min(image.height());
    let width = right.saturating_sub(x) as usize;
    let height = bottom.saturating_sub(y) as usize;
    if width < 2 || height < 2 || radius == 0 {
        return;
    }
    let effective_radius = radius.min(width.max(height));
    let mut buf_a = imageops::crop_imm(image, x, y, width as u32, height as u32)
        .to_image()
        .into_raw();
    let mut buf_b = vec![0u8; buf_a.len()];
    // Three separable box-blur passes approximate a smooth Gaussian blur.
    for _ in 0..3 {
        box_blur_horizontal(&buf_a, &mut buf_b, width, height, effective_radius);
        box_blur_vertical(&buf_b, &mut buf_a, width, height, effective_radius);
    }
    if let Some(blurred) = RgbaImage::from_raw(width as u32, height as u32, buf_a) {
        imageops::replace(image, &blurred, x as i64, y as i64);
    }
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

fn blend_pixel(image: &mut RgbaImage, px: u32, py: u32, color: [u8; 4], alpha: u8) {
    let dst = image.get_pixel(px, py).0;
    let a = alpha as u32;
    let inv = 255 - a;
    let out = [
        ((color[0] as u32 * a + dst[0] as u32 * inv + 127) / 255) as u8,
        ((color[1] as u32 * a + dst[1] as u32 * inv + 127) / 255) as u8,
        ((color[2] as u32 * a + dst[2] as u32 * inv + 127) / 255) as u8,
        dst[3].max(alpha),
    ];
    image.put_pixel(px, py, image::Rgba(out));
}

fn draw_text(image: &mut RgbaImage, at: (f32, f32), text: &str, color: [u8; 4]) {
    draw_text_scaled(image, at, text, color, 3.0);
}

fn draw_text_scaled(image: &mut RgbaImage, at: (f32, f32), text: &str, color: [u8; 4], scale: f32) {
    let advance = scale * 6.0;
    for (index, character) in text.chars().enumerate() {
        let rows = glyph(character.to_ascii_uppercase());
        let origin_x = at.0 + index as f32 * advance;
        for (row, bits) in rows.into_iter().enumerate() {
            for column in 0..5 {
                if bits & (1 << (4 - column)) != 0 {
                    fill_region(
                        image,
                        CaptureRegion {
                            x: origin_x + column as f32 * scale,
                            y: at.1 + row as f32 * scale,
                            width: scale,
                            height: scale,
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

fn draw_ellipse(image: &mut RgbaImage, region: CaptureRegion, color: [u8; 4], thickness: i32) {
    let rx = region.width * 0.5;
    let ry = region.height * 0.5;
    if rx < 0.5 || ry < 0.5 {
        return;
    }
    let cx = region.x + rx;
    let cy = region.y + ry;
    let perimeter = std::f32::consts::TAU * ((rx * rx + ry * ry) * 0.5).sqrt();
    let segments = (perimeter * 0.5).ceil().clamp(24.0, 256.0) as usize;
    let mut prev = (cx + rx, cy);
    for i in 1..=segments {
        let theta = std::f32::consts::TAU * (i as f32 / segments as f32);
        let curr = (cx + rx * theta.cos(), cy + ry * theta.sin());
        draw_thick_line(image, prev, curr, color, thickness);
        prev = curr;
    }
}

fn draw_polyline(image: &mut RgbaImage, points: &[(f32, f32)], color: [u8; 4], thickness: i32) {
    if points.is_empty() {
        return;
    }
    if points.len() == 1 {
        draw_thick_line(image, points[0], points[0], color, thickness);
        return;
    }
    for segment in points.windows(2) {
        draw_thick_line(image, segment[0], segment[1], color, thickness);
    }
}

fn draw_highlighter(image: &mut RgbaImage, points: &[(f32, f32)], color: [u8; 4], width: i32) {
    if points.is_empty() || image.width() == 0 || image.height() == 0 {
        return;
    }
    let radius = (width.max(2)) / 2;
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for &(px, py) in points {
        min_x = min_x.min(px);
        min_y = min_y.min(py);
        max_x = max_x.max(px);
        max_y = max_y.max(py);
    }
    let pad = radius as f32 + 1.0;
    let bx0 = (min_x - pad).floor().max(0.0) as i32;
    let by0 = (min_y - pad).floor().max(0.0) as i32;
    let bx1 = ((max_x + pad).ceil() as i32).min(image.width() as i32 - 1);
    let by1 = ((max_y + pad).ceil() as i32).min(image.height() as i32 - 1);
    if bx1 < bx0 || by1 < by0 {
        return;
    }
    let mask_w = (bx1 - bx0 + 1) as usize;
    let mask_h = (by1 - by0 + 1) as usize;
    // Use a per-stroke mask so overlapping segments blend once without double-darkening.
    let mut mask = vec![false; mask_w * mask_h];
    let r_sq = (radius * radius) as i64;
    let stamp = |mask: &mut [bool], cx: i32, cy: i32| {
        for oy in -radius..=radius {
            for ox in -radius..=radius {
                if (ox * ox + oy * oy) as i64 > r_sq {
                    continue;
                }
                let px = cx + ox;
                let py = cy + oy;
                if px >= bx0 && py >= by0 && px <= bx1 && py <= by1 {
                    let idx = (py - by0) as usize * mask_w + (px - bx0) as usize;
                    mask[idx] = true;
                }
            }
        }
    };
    if points.len() == 1 {
        stamp(
            &mut mask,
            points[0].0.round() as i32,
            points[0].1.round() as i32,
        );
    } else {
        for segment in points.windows(2) {
            let (mut x0, mut y0) = (segment[0].0.round() as i32, segment[0].1.round() as i32);
            let (x1, y1) = (segment[1].0.round() as i32, segment[1].1.round() as i32);
            let dx = (x1 - x0).abs();
            let sx = if x0 < x1 { 1 } else { -1 };
            let dy = -(y1 - y0).abs();
            let sy = if y0 < y1 { 1 } else { -1 };
            let mut err = dx + dy;
            loop {
                stamp(&mut mask, x0, y0);
                if x0 == x1 && y0 == y1 {
                    break;
                }
                let doubled = 2 * err;
                if doubled >= dy {
                    err += dy;
                    x0 += sx;
                }
                if doubled <= dx {
                    err += dx;
                    y0 += sy;
                }
            }
        }
    }
    for my in 0..mask_h {
        for mx in 0..mask_w {
            if mask[my * mask_w + mx] {
                blend_pixel(
                    image,
                    (bx0 + mx as i32) as u32,
                    (by0 + my as i32) as u32,
                    color,
                    HIGHLIGHTER_ALPHA,
                );
            }
        }
    }
}

fn draw_step(image: &mut RgbaImage, at: (f32, f32), number: u32, color: [u8; 4], radius: f32) {
    let cx = at.0.round() as i32;
    let cy = at.1.round() as i32;
    let r = radius.round().max(8.0) as i32;
    let border_color = contrast_text_color(color);
    let r_sq = r * r;
    let inner_sq = (r - 2).max(1) * (r - 2).max(1);
    let img_w = image.width() as i32;
    let img_h = image.height() as i32;
    for oy in -r..=r {
        for ox in -r..=r {
            let d_sq = ox * ox + oy * oy;
            if d_sq <= r_sq {
                let px = cx + ox;
                let py = cy + oy;
                if px >= 0 && py >= 0 && px < img_w && py < img_h {
                    let pixel = if d_sq > inner_sq { border_color } else { color };
                    image.put_pixel(px as u32, py as u32, image::Rgba(pixel));
                }
            }
        }
    }
    let label = number.to_string();
    let scale = (radius / 7.0).clamp(1.0, 3.0).round();
    let text_w = label.chars().count() as f32 * (scale * 6.0) - scale;
    let text_h = scale * 7.0;
    let origin = (at.0 - text_w * 0.5, at.1 - text_h * 0.5);
    draw_text_scaled(image, origin, &label, border_color, scale);
}

fn draw_arrow(
    image: &mut RgbaImage,
    from: (f32, f32),
    to: (f32, f32),
    color: [u8; 4],
    thickness: i32,
) {
    draw_thick_line(image, from, to, color, thickness);
    let dx = to.0 - from.0;
    let dy = to.1 - from.1;
    let len = (dx * dx + dy * dy).sqrt();
    if len < 1.0 {
        return;
    }
    let ux = dx / len;
    let uy = dy / len;
    let head_len = (10.0 + thickness as f32 * 2.0).min(len * 0.45);
    let wing = head_len * 0.5;
    let base_x = to.0 - ux * head_len;
    let base_y = to.1 - uy * head_len;
    let left = (base_x - uy * wing, base_y + ux * wing);
    let right = (base_x + uy * wing, base_y - ux * wing);
    draw_thick_line(image, to, left, color, thickness);
    draw_thick_line(image, to, right, color, thickness);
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
    fn clean_export_preserves_exact_pixels_without_tint() {
        let mut source = RgbaImage::new(20, 20);
        for y in 0..20 {
            for x in 0..20 {
                source.put_pixel(x, y, image::Rgba([(x * 12) as u8, (y * 12) as u8, 40, 255]));
            }
        }
        let exported = render_export(
            &source,
            Some(CaptureRegion {
                x: 4.0,
                y: 5.0,
                width: 8.0,
                height: 6.0,
            }),
            &[],
        );
        assert_eq!(exported.dimensions(), (8, 6));
        for y in 0..6 {
            for x in 0..8 {
                assert_eq!(exported.get_pixel(x, y), source.get_pixel(x + 4, y + 5));
            }
        }
    }

    #[test]
    fn resize_handles_hit_test_and_resize_correctly() {
        let sel = CaptureRegion {
            x: 20.0,
            y: 30.0,
            width: 100.0,
            height: 60.0,
        };
        assert_eq!(
            hit_test_resize_handle((20.0, 30.0), sel, 6.0),
            Some(ResizeHandle::TopLeft)
        );
        assert_eq!(
            hit_test_resize_handle((70.0, 90.0), sel, 6.0),
            Some(ResizeHandle::Bottom)
        );
        assert_eq!(
            hit_test_resize_handle((120.0, 60.0), sel, 6.0),
            Some(ResizeHandle::Right)
        );
        assert_eq!(hit_test_resize_handle((70.0, 60.0), sel, 6.0), None);

        let grown =
            apply_resize_handle(sel, ResizeHandle::BottomRight, (150.0, 110.0), 300.0, 200.0);
        assert_eq!(
            grown,
            CaptureRegion {
                x: 20.0,
                y: 30.0,
                width: 130.0,
                height: 80.0,
            }
        );

        let flipped = apply_resize_handle(sel, ResizeHandle::Left, (140.0, 60.0), 300.0, 200.0);
        assert_eq!(flipped.x, 120.0);
        assert_eq!(flipped.width, 20.0);
    }

    #[test]
    fn hit_tests_and_moves_topmost_annotation() {
        let rect_ann = StyledAnnotation {
            annotation: Annotation::Rectangle(CaptureRegion {
                x: 10.0,
                y: 10.0,
                width: 50.0,
                height: 40.0,
            }),
            color: COLOR_PRESETS[0],
            thickness: 3.0,
        };
        let step_ann = StyledAnnotation {
            annotation: Annotation::Step {
                at: (30.0, 10.0),
                number: 1,
            },
            color: COLOR_PRESETS[3],
            thickness: 3.0,
        };
        let list = vec![rect_ann, step_ann];
        assert_eq!(find_topmost_annotation(&list, (30.0, 10.0), 6.0), Some(1));
        assert_eq!(find_topmost_annotation(&list, (10.0, 35.0), 6.0), Some(0));
        assert_eq!(find_topmost_annotation(&list, (200.0, 200.0), 6.0), None);

        let moved = translate_annotation(&list[0].annotation, 15.0, -5.0);
        assert_eq!(
            moved,
            Annotation::Rectangle(CaptureRegion {
                x: 25.0,
                y: 5.0,
                width: 50.0,
                height: 40.0,
            })
        );
    }

    #[test]
    fn formats_hex_rgb_uppercase() {
        assert_eq!(format_hex_rgb([239, 68, 68, 255]), "#EF4444");
        assert_eq!(format_hex_rgb([0, 15, 255, 128]), "#000FFF");
    }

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
    fn blur_smooths_sharp_edge_without_blacking_out() {
        let mut image = RgbaImage::from_pixel(20, 20, image::Rgba([0, 0, 0, 255]));
        for y in 0..20 {
            for x in 10..20 {
                image.put_pixel(x, y, image::Rgba([255, 255, 255, 255]));
            }
        }
        apply_blur(
            &mut image,
            CaptureRegion {
                x: 0.0,
                y: 0.0,
                width: 20.0,
                height: 20.0,
            },
            3,
        );
        let left_edge = image.get_pixel(9, 10).0[0];
        let right_edge = image.get_pixel(10, 10).0[0];
        let far_right = image.get_pixel(19, 10).0[0];
        assert!(left_edge > 20 && left_edge < 200);
        assert!(right_edge > 55 && right_edge < 235);
        assert!(far_right > 200);
    }

    #[test]
    fn highlighter_blends_translucently_without_double_darkening() {
        let mut image = RgbaImage::from_pixel(40, 40, image::Rgba([255, 255, 255, 255]));
        let yellow = [234, 179, 8, 255];
        let points = vec![(10.0, 20.0), (20.0, 20.0), (15.0, 20.0), (30.0, 20.0)];
        draw_highlighter(&mut image, &points, yellow, 12);
        let center = image.get_pixel(18, 20).0;
        let single = image.get_pixel(28, 20).0;
        assert_eq!(center, single);
        assert!(center[0] > 200 && center[2] < 240 && center[2] > 100);
        assert_eq!(image.get_pixel(0, 0).0, [255, 255, 255, 255]);
    }

    #[test]
    fn pen_draws_continuous_freehand_stroke() {
        let mut image = RgbaImage::from_pixel(30, 30, image::Rgba([255, 255, 255, 255]));
        let red = [239, 68, 68, 255];
        draw_polyline(
            &mut image,
            &[(5.0, 5.0), (15.0, 15.0), (25.0, 15.0)],
            red,
            3,
        );
        assert_eq!(image.get_pixel(10, 10).0, red);
        assert_eq!(image.get_pixel(20, 15).0, red);
        assert_eq!(image.get_pixel(0, 29).0, [255, 255, 255, 255]);
    }

    #[test]
    fn ellipse_draws_outline_leaving_center_unfilled() {
        let mut image = RgbaImage::from_pixel(60, 60, image::Rgba([255, 255, 255, 255]));
        let blue = [59, 130, 246, 255];
        draw_ellipse(
            &mut image,
            CaptureRegion {
                x: 10.0,
                y: 10.0,
                width: 40.0,
                height: 30.0,
            },
            blue,
            3,
        );
        assert_eq!(image.get_pixel(30, 10).0, blue);
        assert_eq!(image.get_pixel(30, 40).0, blue);
        assert_eq!(image.get_pixel(10, 25).0, blue);
        assert_eq!(image.get_pixel(50, 25).0, blue);
        assert_eq!(image.get_pixel(30, 25).0, [255, 255, 255, 255]);
    }

    #[test]
    fn step_counter_increments_and_tracks_undo_redo() {
        let mut overlay = Overlay::new(RgbaImage::new(100, 100));
        assert_eq!(overlay.next_step_number(), 1);
        overlay.push_annotation(StyledAnnotation {
            annotation: Annotation::Step {
                at: (20.0, 20.0),
                number: overlay.next_step_number(),
            },
            color: COLOR_PRESETS[0],
            thickness: DEFAULT_THICKNESS,
        });
        assert_eq!(overlay.next_step_number(), 2);
        overlay.push_annotation(StyledAnnotation {
            annotation: Annotation::Step {
                at: (50.0, 50.0),
                number: overlay.next_step_number(),
            },
            color: COLOR_PRESETS[0],
            thickness: DEFAULT_THICKNESS,
        });
        assert_eq!(overlay.next_step_number(), 3);

        assert!(overlay.undo());
        assert_eq!(overlay.next_step_number(), 2);
        assert!(overlay.redo());
        assert_eq!(overlay.next_step_number(), 3);

        assert!(overlay.undo());
        assert_eq!(overlay.redo_stack.len(), 1);
        overlay.push_annotation(StyledAnnotation {
            annotation: Annotation::Censor(CaptureRegion {
                x: 0.0,
                y: 0.0,
                width: 4.0,
                height: 4.0,
            }),
            color: CENSOR_COLOR,
            thickness: DEFAULT_THICKNESS,
        });
        assert!(overlay.redo_stack.is_empty());
        assert!(!overlay.redo());
    }

    #[test]
    fn step_renders_filled_circle_and_contrast_digit() {
        let mut image = RgbaImage::from_pixel(60, 60, image::Rgba([255, 255, 255, 255]));
        let blue = [59, 130, 246, 255];
        draw_step(&mut image, (30.0, 30.0), 1, blue, 14.0);
        let has_blue = (18..42).any(|x| (18..42).any(|y| image.get_pixel(x, y).0 == blue));
        let has_white_inside =
            (25..35).any(|x| (25..35).any(|y| image.get_pixel(x, y).0 == [255, 255, 255, 255]));
        assert!(has_blue);
        assert!(has_white_inside);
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
            thickness: DEFAULT_THICKNESS,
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
        assert_eq!(*exported.get_pixel(30, 10), image::Rgba(blue));
        assert_eq!(*exported.get_pixel(50, 10), image::Rgba(blue));
        let has_wing_pixel =
            (35..50).any(|px| (3..9).any(|py| *exported.get_pixel(px, py) == image::Rgba(blue)));
        assert!(has_wing_pixel, "expected arrowhead wing pixels above shaft");
    }

    #[test]
    fn toolbar_flips_above_selection_when_near_bottom_edge() {
        let viewport = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1280.0, 720.0));
        let toolbar_size = egui::vec2(640.0, 68.0);
        let bottom_sel =
            egui::Rect::from_min_max(egui::pos2(400.0, 500.0), egui::pos2(900.0, 710.0));
        let pos = toolbar_pos(Some(bottom_sel), toolbar_size, viewport);
        assert!(pos.y + toolbar_size.y <= bottom_sel.top());
    }

    #[test]
    fn shortcut_resolution_covers_pro_bindings_and_text_guard() {
        assert_eq!(
            resolve_shortcut(
                true, false, false, false, false, false, false, false, false, false, true
            ),
            Some(ShortcutAction::Cancel)
        );
        assert_eq!(
            resolve_shortcut(
                false, false, true, false, false, true, false, false, false, false, true
            ),
            Some(ShortcutAction::Save)
        );
        assert_eq!(
            resolve_shortcut(
                false, false, true, true, true, false, false, false, false, false, false
            ),
            Some(ShortcutAction::CopyPath)
        );
        assert_eq!(
            resolve_shortcut(
                false, true, false, false, false, false, false, false, false, false, false
            ),
            Some(ShortcutAction::Copy)
        );
        assert_eq!(
            resolve_shortcut(
                false, false, true, false, true, false, false, false, false, false, false
            ),
            Some(ShortcutAction::Copy)
        );
        assert_eq!(
            resolve_shortcut(
                false, false, true, false, false, false, true, false, false, false, false
            ),
            Some(ShortcutAction::Undo)
        );
        assert_eq!(
            resolve_shortcut(
                false, false, true, false, false, false, false, true, false, false, false
            ),
            Some(ShortcutAction::Redo)
        );
        assert_eq!(
            resolve_shortcut(
                false, false, true, true, false, false, true, false, false, false, false
            ),
            Some(ShortcutAction::Redo)
        );
        assert_eq!(
            resolve_shortcut(
                false, false, false, false, false, false, false, false, true, false, false
            ),
            Some(ShortcutAction::CopyColor)
        );
        assert_eq!(
            resolve_shortcut(
                false, false, false, true, true, false, false, false, false, false, false
            ),
            Some(ShortcutAction::CopyColor)
        );
        assert_eq!(
            resolve_shortcut(
                false, false, false, false, false, false, false, false, false, true, false
            ),
            Some(ShortcutAction::Pin)
        );
        assert_eq!(
            resolve_shortcut(
                false, false, false, false, false, false, false, false, true, false, true
            ),
            None
        );
        assert_eq!(
            resolve_shortcut(
                false, false, false, false, false, false, false, false, false, true, true
            ),
            None
        );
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

    #[test]
    fn computes_virtual_overlay_viewport_for_dual_mixed_dpi_monitors() {
        let single = vec![MonitorCapture {
            info: MonitorInfo {
                id: "primary".into(),
                x: 0,
                y: 0,
                pixel_width: 2560,
                pixel_height: 1600,
                scale_factor: 1.5,
            },
            image: RgbaImage::new(2, 2),
        }];
        assert_eq!(
            compute_overlay_viewport(&single),
            OverlayViewport::Fullscreen
        );

        let dual = vec![
            MonitorCapture {
                info: MonitorInfo {
                    id: "top".into(),
                    x: 0,
                    y: 0,
                    pixel_width: 2560,
                    pixel_height: 1600,
                    scale_factor: 1.5,
                },
                image: RgbaImage::new(2, 2),
            },
            MonitorCapture {
                info: MonitorInfo {
                    id: "bottom".into(),
                    x: -100,
                    y: 1067,
                    pixel_width: 3840,
                    pixel_height: 1100,
                    scale_factor: 2.0,
                },
                image: RgbaImage::new(2, 2),
            },
        ];
        match compute_overlay_viewport(&dual) {
            OverlayViewport::Virtual {
                x,
                y,
                width,
                height,
            } => {
                assert!((x - (-100.0)).abs() < 0.01);
                assert!((y - 0.0).abs() < 0.01);
                assert!((width - 1920.0).abs() < 1.0);
                assert!((height - 1617.0).abs() < 1.0);
            }
            OverlayViewport::Fullscreen => panic!("expected Virtual viewport for dual monitors"),
        }
    }

    #[test]
    fn respects_wgpu_backend_env_override() {
        let custom = eframe::wgpu::Backends::GL;
        assert_eq!(preferred_wgpu_backends(Some(custom)), custom);

        let default_backends = preferred_wgpu_backends(None);
        assert!(default_backends.contains(eframe::wgpu::Backends::GL));
    }

    #[test]
    fn vertical_toolbar_clamps_and_flips_cleanly() {
        let viewport = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1920.0, 1080.0));
        let size = egui::vec2(48.0, 520.0);

        let clamped = clamp_toolbar_pos(egui::pos2(-50.0, 9999.0), size, viewport);
        assert_eq!(clamped.x, EDGE_PADDING);
        assert_eq!(clamped.y, 1080.0 - 520.0 - EDGE_PADDING);

        let right_sel =
            egui::Rect::from_min_max(egui::pos2(1600.0, 200.0), egui::pos2(1915.0, 700.0));
        let flipped = vertical_toolbar_pos(Some(right_sel), size, viewport);
        assert!(flipped.x + size.x <= right_sel.left());

        assert_eq!(nearest_thickness_preset(1.5), 0);
        assert_eq!(nearest_thickness_preset(5.0), 1);
        assert_eq!(nearest_thickness_preset(12.0), 2);
    }

    #[test]
    fn snaps_zephyrus_duo_edges_and_detects_cursor_monitor() {
        let mut rects = [
            CaptureRegion {
                x: 0.0,
                y: 0.0,
                width: 2560.0,
                height: 1600.0,
            },
            CaptureRegion {
                x: 0.0,
                y: 1601.0, // rounded from logical y=1067 * 1.5
                width: 3840.0,
                height: 1100.0,
            },
        ];
        snap_adjacent_edges(&mut rects);
        assert_eq!(rects[0].y, 0.0);
        assert_eq!(rects[1].y, 1600.0);
        let canvas_w = rects
            .iter()
            .map(|r| (r.x + r.width) as u32)
            .max()
            .unwrap_or(0);
        let canvas_h = rects
            .iter()
            .map(|r| (r.y + r.height) as u32)
            .max()
            .unwrap_or(0);
        assert_eq!((canvas_w, canvas_h), (3840, 2700));

        assert_eq!(find_monitor_at_canvas_point(&rects, 500.0, 500.0), 0);
        assert_eq!(find_monitor_at_canvas_point(&rects, 3000.0, 2000.0), 1);
        assert_eq!(find_monitor_at_canvas_point(&rects, 100.0, 1600.0), 1);
    }

    #[test]
    fn canvas_rect_preserves_1_to_1_scale_even_when_window_is_smaller() {
        let primary_only_window =
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1706.7, 1066.7));
        let canvas_rect = compute_canvas_screen_rect(primary_only_window, 3840, 2700, 1.5, true);
        assert!((canvas_rect.width() - 2560.0).abs() < 0.01);
        assert!((canvas_rect.height() - 1800.0).abs() < 0.01);

        let single_rect = compute_canvas_screen_rect(primary_only_window, 2560, 1600, 1.5, false);
        assert_eq!(single_rect, primary_only_window);
    }
}
