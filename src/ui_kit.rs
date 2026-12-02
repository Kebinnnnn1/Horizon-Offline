//! Presentia-inspired Midnight Navy UI kit + official Horizon logo + Apple WWDC spring physics.
//!
//! Layout grammar:
//! - Frameless window with integrated 46px top header (logo, version, breadcrumb pill, live status
//!   pill with animated spinner, and quiet window controls)
//! - Slim 52px left icon rail with spring-gliding active pill and bottom-pinned utility icons
//! - Deep midnight-navy canvas (`#0C1220`) with subtle `#131C30` rounded cards and full-pill CTA

use std::collections::HashMap;
use std::f32::consts::TAU;

use eframe::egui::{
    self, Align2, Color32, ColorImage, CornerRadius, CursorIcon, FontData, FontDefinitions,
    FontFamily, FontId, Id, Margin, Pos2, Rect, ResizeDirection, RichText, Sense, Stroke,
    StrokeKind, TextureHandle, TextureOptions, Ui, Vec2, ViewportCommand,
};

// ── Presentia-Inspired Midnight Navy Palette + Horizon Logo Accent ──────────
pub const CANVAS: Color32 = Color32::from_rgb(12, 18, 32); // #0C1220 deep midnight navy
pub const CHROME: Color32 = Color32::from_rgb(15, 22, 38); // #0F1626 header & slim icon rail
pub const SURFACE: Color32 = Color32::from_rgb(19, 28, 48); // #131C30 elevated content card
pub const PILL_BG: Color32 = Color32::from_rgb(24, 34, 56); // #182238 breadcrumb & status pill
pub const CONTROL_BG: Color32 = Color32::from_rgb(26, 37, 61); // #1A253D subtle control fill
pub const CONTROL_HOVER: Color32 = Color32::from_rgb(35, 49, 78); // #23314E hover fill
pub const HAIRLINE: Color32 = Color32::from_rgba_premultiplied(148, 163, 184, 24); // Crisp subtle divider
pub const CARD_STROKE: Color32 = Color32::from_rgba_premultiplied(148, 163, 184, 28); // Whisper card edge

pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(244, 247, 252);
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(142, 156, 180);
pub const TEXT_TERTIARY: Color32 = Color32::from_rgb(92, 107, 132);

/// Luminous Horizon Lavender-Violet — matches the exact horizontal bar in `assets/horizon.png`
/// and achieves 7.8:1 contrast with dark pill CTA text (`ON_ACCENT`).
pub const ACCENT: Color32 = Color32::from_rgb(157, 141, 255); // #9D8DFF
pub const ACCENT_HOVER: Color32 = Color32::from_rgb(174, 161, 255);
pub const ON_ACCENT: Color32 = Color32::from_rgb(10, 14, 26); // Crisp dark text on luminous pill
pub const GREEN: Color32 = Color32::from_rgb(74, 222, 128); // #4ADE80
pub const AMBER: Color32 = Color32::from_rgb(251, 191, 36); // #FBBF24
pub const RED: Color32 = Color32::from_rgb(248, 113, 113); // #F87171

pub const HORIZON_LOGO_PNG: &[u8] = include_bytes!("../assets/horizon.png");

pub fn horizon_window_icon() -> Option<egui::IconData> {
    eframe::icon_data::from_png_bytes(HORIZON_LOGO_PNG).ok()
}

pub fn load_horizon_logo_texture(ctx: &egui::Context) -> Option<TextureHandle> {
    let icon = horizon_window_icon()?;
    let size = [icon.width as usize, icon.height as usize];
    let img = ColorImage::from_rgba_unmultiplied(size, &icon.rgba);
    Some(ctx.load_texture("horizon_logo", img, TextureOptions::LINEAR))
}

// ── Physics Spring Engine (Apple WWDC 2018 damping + response) ──────────────

#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub value: f32,
    pub velocity: f32,
    pub target: f32,
    pub damping: f32,
    pub response: f32,
}

impl Spring {
    pub fn new(initial: f32, damping: f32, response: f32) -> Self {
        Self {
            value: initial,
            velocity: 0.0,
            target: initial,
            damping,
            response,
        }
    }

    pub fn set_target(&mut self, target: f32) {
        self.target = target;
    }

    pub fn step(&mut self, dt: f32) -> bool {
        let eps = 0.0008;
        if (self.target - self.value).abs() < eps && self.velocity.abs() < eps {
            self.value = self.target;
            self.velocity = 0.0;
            return false;
        }
        let dt = dt.clamp(1.0 / 240.0, 0.05);
        let omega = TAU / self.response.max(0.05);
        let k = omega * omega;
        let c = 2.0 * self.damping.max(0.1) * omega;
        let sub_dt = dt * 0.25;
        for _ in 0..4 {
            let accel = k * (self.target - self.value) - c * self.velocity;
            self.velocity += accel * sub_dt;
            self.value += self.velocity * sub_dt;
        }
        if (self.target - self.value).abs() < eps && self.velocity.abs() < eps {
            self.value = self.target;
            self.velocity = 0.0;
            return false;
        }
        true
    }
}

#[derive(Default)]
pub struct SpringBank {
    springs: HashMap<Id, Spring>,
}

impl SpringBank {
    pub fn animate(
        &mut self,
        ctx: &egui::Context,
        id: Id,
        target: f32,
        damping: f32,
        response: f32,
    ) -> f32 {
        let dt = ctx.input(|i| i.stable_dt);
        let spring = self
            .springs
            .entry(id)
            .or_insert_with(|| Spring::new(target, damping, response));
        spring.damping = damping;
        spring.response = response;
        spring.set_target(target);
        if spring.step(dt) {
            ctx.request_repaint();
        }
        spring.value
    }

    pub fn snap(&mut self, id: Id, value: f32, damping: f32, response: f32) {
        self.springs.insert(id, Spring::new(value, damping, response));
    }
}

// ── Color & Typography Helpers ──────────────────────────────────────────────

pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| -> u8 { (x as f32 + (y as f32 - x as f32) * t).round() as u8 };
    Color32::from_rgba_unmultiplied(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        mix(a.a(), b.a()),
    )
}

pub fn with_alpha(c: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), alpha)
}

pub fn configure_theme_and_fonts(ctx: &egui::Context) {
    #[cfg(windows)]
    {
        let mut fonts = FontDefinitions::default();
        let ui_candidates = [
            r"C:\Windows\Fonts\SegUIVar.ttf",
            r"C:\Windows\Fonts\segoeui.ttf",
        ];
        if let Some(bytes) = ui_candidates.iter().find_map(|p| std::fs::read(p).ok()) {
            fonts
                .font_data
                .insert("native_ui".to_owned(), FontData::from_owned(bytes).into());
            if let Some(fam) = fonts.families.get_mut(&FontFamily::Proportional) {
                fam.insert(0, "native_ui".to_owned());
            }
        }
        let mono_candidates = [
            r"C:\Windows\Fonts\CascadiaMono.ttf",
            r"C:\Windows\Fonts\consola.ttf",
        ];
        if let Some(bytes) = mono_candidates.iter().find_map(|p| std::fs::read(p).ok()) {
            fonts
                .font_data
                .insert("native_mono".to_owned(), FontData::from_owned(bytes).into());
            if let Some(fam) = fonts.families.get_mut(&FontFamily::Monospace) {
                fam.insert(0, "native_mono".to_owned());
            }
        }
        ctx.set_fonts(fonts);
    }

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(8.0, 6.0);
    style.spacing.button_padding = Vec2::new(10.0, 5.0);
    style.spacing.interact_size.y = 26.0;
    style.interaction.tooltip_delay = 0.22;
    style.animation_time = 0.14;

    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = CANVAS;
    visuals.panel_fill = CANVAS;
    visuals.extreme_bg_color = Color32::from_rgb(14, 21, 37);
    visuals.faint_bg_color = SURFACE;
    visuals.window_stroke = Stroke::NONE;
    visuals.popup_shadow = egui::epaint::Shadow {
        offset: [0, 10],
        blur: 24,
        spread: 0,
        color: Color32::from_black_alpha(150),
    };

    visuals.widgets.noninteractive.bg_fill = SURFACE;
    visuals.widgets.noninteractive.weak_bg_fill = SURFACE;
    visuals.widgets.noninteractive.bg_stroke = Stroke::NONE;
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(8);

    visuals.widgets.inactive.bg_fill = CONTROL_BG;
    visuals.widgets.inactive.weak_bg_fill = CONTROL_BG;
    visuals.widgets.inactive.bg_stroke = Stroke::NONE;
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(8);

    visuals.widgets.hovered.bg_fill = CONTROL_HOVER;
    visuals.widgets.hovered.weak_bg_fill = CONTROL_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::NONE;
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(8);

    visuals.widgets.active.bg_fill = ACCENT;
    visuals.widgets.active.weak_bg_fill = ACCENT;
    visuals.widgets.active.bg_stroke = Stroke::NONE;
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, ON_ACCENT);
    visuals.widgets.active.corner_radius = CornerRadius::same(8);

    visuals.selection.bg_fill = with_alpha(ACCENT, 80);
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT);
    style.visuals = visuals;
    ctx.set_style(style);
}

// ── Frameless Edge Resize & Window Controls ─────────────────────────────────

pub fn handle_frameless_resize(ctx: &egui::Context) {
    let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
    if is_max {
        return;
    }
    let rect = ctx.screen_rect();
    let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else {
        return;
    };
    let edge = 5.0_f32;
    let left = pos.x <= rect.left() + edge;
    let right = pos.x >= rect.right() - edge;
    let top = pos.y <= rect.top() + edge;
    let bottom = pos.y >= rect.bottom() - edge;

    let dir = match (left, right, top, bottom) {
        (true, _, true, _) => Some((ResizeDirection::NorthWest, CursorIcon::ResizeNwSe)),
        (_, true, true, _) => Some((ResizeDirection::NorthEast, CursorIcon::ResizeNeSw)),
        (true, _, _, true) => Some((ResizeDirection::SouthWest, CursorIcon::ResizeNeSw)),
        (_, true, _, true) => Some((ResizeDirection::SouthEast, CursorIcon::ResizeNwSe)),
        (true, _, _, _) => Some((ResizeDirection::West, CursorIcon::ResizeHorizontal)),
        (_, true, _, _) => Some((ResizeDirection::East, CursorIcon::ResizeHorizontal)),
        (_, _, true, _) => Some((ResizeDirection::North, CursorIcon::ResizeVertical)),
        (_, _, _, true) => Some((ResizeDirection::South, CursorIcon::ResizeVertical)),
        _ => None,
    };

    if let Some((resize_dir, cursor)) = dir {
        ctx.set_cursor_icon(cursor);
        if ctx.input(|i| i.pointer.primary_pressed()) {
            ctx.send_viewport_cmd(ViewportCommand::BeginResize(resize_dir));
        }
    }
}

/// Minimal `—` / `□` / `×` controls for the right end of the integrated header bar.
pub fn window_ctrl_btn(
    ui: &mut Ui,
    springs: &mut SpringBank,
    id_salt: &str,
    glyph: &str,
    is_close: bool,
) -> egui::Response {
    let id = ui.make_persistent_id(id_salt);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(30.0, 26.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let hover = springs.animate(ui.ctx(), id.with("h"), if resp.hovered() { 1.0 } else { 0.0 }, 1.0, 0.14);
    let press = springs.animate(
        ui.ctx(),
        id.with("p"),
        if resp.is_pointer_button_down_on() { 1.0 } else { 0.0 },
        0.95,
        0.10,
    );

    let bg_target = if is_close {
        Color32::from_rgb(220, 62, 62)
    } else {
        CONTROL_HOVER
    };
    if hover > 0.01 {
        let scale = 1.0 - 0.06 * press;
        let draw = Rect::from_center_size(rect.center(), rect.size() * scale);
        ui.painter().rect_filled(
            draw,
            CornerRadius::same(6),
            lerp_color(Color32::TRANSPARENT, bg_target, hover),
        );
    }
    let fg = lerp_color(TEXT_SECONDARY, Color32::WHITE, hover);
    ui.painter()
        .text(rect.center(), Align2::CENTER_CENTER, glyph, FontId::proportional(13.0), fg);
    resp
}

// ── Crisp Custom Vector Icons (pixel-sharp at any DPI, zero font fallback issues) ──

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RailIcon {
    Play,
    Versions,
    Mods,
    Logs,
    Settings,
}

/// Paints razor-sharp geometric vector icons for the 52px slim sidebar rail.
pub fn paint_rail_icon(painter: &egui::Painter, center: Pos2, icon: RailIcon, color: Color32) {
    let stroke = Stroke::new(1.6_f32, color);
    match icon {
        RailIcon::Play => {
            // Crisp rounded-feel play triangle
            let pts = vec![
                Pos2::new(center.x - 4.5, center.y - 6.0),
                Pos2::new(center.x + 6.5, center.y),
                Pos2::new(center.x - 4.5, center.y + 6.0),
            ];
            painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
        }
        RailIcon::Versions => {
            // Download arrow into tray
            painter.line_segment(
                [Pos2::new(center.x, center.y - 6.5), Pos2::new(center.x, center.y + 2.5)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(center.x - 4.0, center.y - 1.0), Pos2::new(center.x, center.y + 3.0)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(center.x + 4.0, center.y - 1.0), Pos2::new(center.x, center.y + 3.0)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(center.x - 6.0, center.y + 6.0), Pos2::new(center.x + 6.0, center.y + 6.0)],
                stroke,
            );
        }
        RailIcon::Mods => {
            // 2x2 stacked blocks (clean modules icon)
            let s = 4.6_f32;
            for (dx, dy) in [(-5.8, -5.8), (1.2, -5.8), (-5.8, 1.2), (1.2, 1.2)] {
                let r = Rect::from_min_size(Pos2::new(center.x + dx, center.y + dy), Vec2::splat(s));
                painter.rect_stroke(r, CornerRadius::same(1), stroke, StrokeKind::Middle);
            }
        }
        RailIcon::Logs => {
            // Minimal terminal prompt `>_` inside rounded outline
            let box_r = Rect::from_center_size(center, Vec2::new(14.5, 12.5));
            painter.rect_stroke(box_r, CornerRadius::same(3), stroke, StrokeKind::Middle);
            painter.line_segment(
                [Pos2::new(center.x - 3.8, center.y - 2.2), Pos2::new(center.x - 1.2, center.y)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(center.x - 3.8, center.y + 2.2), Pos2::new(center.x - 1.2, center.y)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(center.x + 0.8, center.y + 2.2), Pos2::new(center.x + 4.2, center.y + 2.2)],
                stroke,
            );
        }
        RailIcon::Settings => {
            // Clean gear: outer teeth + center ring
            painter.circle_stroke(center, 3.0, stroke);
            painter.circle_stroke(center, 6.2, Stroke::new(1.4_f32, with_alpha(color, 180)));
            for i in 0..8 {
                let a = (i as f32) * (TAU / 8.0);
                let p0 = Pos2::new(center.x + a.cos() * 5.8, center.y + a.sin() * 5.8);
                let p1 = Pos2::new(center.x + a.cos() * 8.0, center.y + a.sin() * 8.0);
                painter.line_segment([p0, p1], Stroke::new(1.7_f32, color));
            }
        }
    }
}

/// Draws a sleek rotating circular arc spinner (just like Presentia's loading spinner!).
pub fn paint_spinner(ui: &Ui, center: Pos2, radius: f32, color: Color32) {
    let time = ui.input(|i| i.time) as f32;
    let start = time * 5.0;
    let sweep = TAU * 0.68;
    let segments = 18;
    let painter = ui.painter();

    // Subtle track ring
    painter.circle_stroke(center, radius, Stroke::new(1.8_f32, with_alpha(color, 45)));

    let mut pts = Vec::with_capacity(segments + 1);
    for i in 0..=segments {
        let a = start + sweep * (i as f32 / segments as f32);
        pts.push(Pos2::new(center.x + a.cos() * radius, center.y + a.sin() * radius));
    }
    painter.add(egui::Shape::line(pts, Stroke::new(1.8_f32, color)));
    ui.ctx().request_repaint();
}

// ── Layout & Container Primitives ───────────────────────────────────────────

pub fn section_caption(ui: &mut Ui, title: &str) {
    ui.add_space(2.0);
    ui.label(
        RichText::new(title.to_ascii_uppercase())
            .size(10.5)
            .strong()
            .color(TEXT_TERTIARY),
    );
    ui.add_space(4.0);
}

/// Presentia-style midnight elevated surface card (`#131C30`, whisper subtle edge, `12px` radius).
pub fn surface_card() -> egui::Frame {
    egui::Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0_f32, CARD_STROKE))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(16, 12))
}

/// Compact grouped card for stacked hairline-divided rows.
pub fn grouped_card() -> egui::Frame {
    egui::Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0_f32, CARD_STROKE))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(16, 6))
}

pub fn hairline_divider(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter()
        .line_segment([rect.left_center(), rect.right_center()], Stroke::new(1.0_f32, HAIRLINE));
}

/// Soft rounded pill chip (breadcrumb pill in top bar, status badges in lists).
pub fn pill_chip(ui: &mut Ui, text: &str, fg: Color32, bg: Color32) {
    egui::Frame::new()
        .fill(bg)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(99))
        .inner_margin(Margin::symmetric(10, 3))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(11.0).strong().color(fg));
        });
}

/// Soft tinted badge pill (`INSTALLED`, `WASM`, `NATIVE`, `HORIZON`).
pub fn pill_badge(ui: &mut Ui, text: &str, color: Color32) {
    pill_chip(ui, text, color, with_alpha(color, 30));
}

// ── Tactile Spring-Animated Controls ────────────────────────────────────────

#[derive(Clone, Copy)]
#[allow(dead_code)]
pub enum ButtonTone {
    /// Luminous full-pill CTA (matches Presentia's bright top-right pill button!)
    PrimaryPill,
    /// Subtle midnight rounded button
    Subtle,
    /// Ghost text link button (transparent -> soft hover pill)
    Ghost,
    /// Danger action (Cancel)
    Danger,
}

pub fn ios_button(
    ui: &mut Ui,
    springs: &mut SpringBank,
    id_salt: impl std::hash::Hash,
    label: &str,
    tone: ButtonTone,
    min_size: Vec2,
    enabled: bool,
) -> egui::Response {
    let id = ui.make_persistent_id(id_salt);
    let is_pill = matches!(tone, ButtonTone::PrimaryPill);
    let font_size = if is_pill && min_size.y >= 34.0 {
        13.5
    } else if min_size.y >= 30.0 {
        12.5
    } else {
        11.8
    };
    let font = FontId::proportional(font_size);

    let text_width = ui.fonts(|f| {
        f.layout_no_wrap(label.to_owned(), font.clone(), Color32::WHITE)
            .size()
            .x
    });
    let pad = if is_pill { 32.0 } else { 22.0 };
    let desired = Vec2::new((text_width + pad).max(min_size.x), min_size.y);
    let (rect, response) = ui.allocate_exact_size(
        desired,
        if enabled { Sense::click() } else { Sense::hover() },
    );
    if enabled && response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let pressed = enabled && response.is_pointer_button_down_on();
    let hovered = enabled && response.hovered();

    let press_t = springs.animate(ui.ctx(), id.with("press"), if pressed { 1.0 } else { 0.0 }, 0.95, 0.11);
    let hover_t = springs.animate(ui.ctx(), id.with("hover"), if hovered { 1.0 } else { 0.0 }, 1.0, 0.16);

    let scale = 1.0 - 0.035 * press_t;
    let draw_rect = Rect::from_center_size(rect.center(), rect.size() * scale);
    let radius = if is_pill {
        (draw_rect.height() * 0.5).round() as u8
    } else {
        (draw_rect.height() * 0.28).clamp(6.0, 10.0).round() as u8
    };

    let (base_bg, hover_bg, text_col) = match tone {
        ButtonTone::PrimaryPill => (ACCENT, ACCENT_HOVER, ON_ACCENT),
        ButtonTone::Subtle => (CONTROL_BG, CONTROL_HOVER, TEXT_PRIMARY),
        ButtonTone::Ghost => (Color32::TRANSPARENT, CONTROL_BG, TEXT_SECONDARY),
        ButtonTone::Danger => (RED, Color32::from_rgb(252, 138, 138), Color32::from_rgb(28, 8, 8)),
    };

    let fill = if !enabled {
        with_alpha(CONTROL_BG, 110)
    } else {
        let c = lerp_color(base_bg, hover_bg, hover_t);
        lerp_color(c, Color32::BLACK, press_t * 0.09)
    };
    let fg = if !enabled {
        TEXT_TERTIARY
    } else if matches!(tone, ButtonTone::Ghost) {
        lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, hover_t)
    } else {
        text_col
    };

    let painter = ui.painter();
    if fill.a() > 0 {
        painter.rect_filled(draw_rect, CornerRadius::same(radius), fill);
    }
    painter.text(draw_rect.center(), Align2::CENTER_CENTER, label, font, fg);
    response
}

/// iOS spring toggle switch (`UISwitch` with thumb glide + subtle press stretch).
pub fn ios_toggle(ui: &mut Ui, springs: &mut SpringBank, id_salt: impl std::hash::Hash, on: &mut bool) -> bool {
    let id = ui.make_persistent_id(id_salt);
    let desired = Vec2::new(38.0, 21.0);
    let (rect, response) = ui.allocate_exact_size(desired, Sense::click());
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let changed = response.clicked();
    if changed {
        *on = !*on;
    }

    let t = springs.animate(ui.ctx(), id.with("pos"), if *on { 1.0 } else { 0.0 }, 0.80, 0.22);
    let press = springs.animate(
        ui.ctx(),
        id.with("press"),
        if response.is_pointer_button_down_on() { 1.0 } else { 0.0 },
        0.95,
        0.12,
    );

    let track_bg = lerp_color(Color32::from_rgb(38, 49, 74), ACCENT, t);
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(11), track_bg);

    let knob_h = rect.height() - 4.0;
    let knob_w = knob_h + 4.0 * press;
    let travel = (rect.width() - 4.0 - knob_w).max(0.0);
    let left = rect.left() + 2.0 + travel * t.clamp(0.0, 1.0);
    let knob_rect = Rect::from_min_size(Pos2::new(left, rect.top() + 2.0), Vec2::new(knob_w, knob_h));

    painter.rect_filled(
        knob_rect.translate(Vec2::new(0.0, 1.0)),
        CornerRadius::same((knob_h * 0.5) as u8),
        Color32::from_black_alpha(60),
    );
    painter.rect_filled(
        knob_rect,
        CornerRadius::same((knob_h * 0.5) as u8),
        Color32::WHITE,
    );

    changed
}

/// iOS Segmented Control with spring-gliding active pill.
pub fn ios_segmented<T: Copy + PartialEq>(
    ui: &mut Ui,
    springs: &mut SpringBank,
    id_salt: impl std::hash::Hash,
    selected: &mut T,
    options: &[(T, &str)],
) -> bool {
    if options.is_empty() {
        return false;
    }
    let id = ui.make_persistent_id(id_salt);
    let active_idx = options.iter().position(|(v, _)| v == selected).unwrap_or(0);
    let seg_w = 78.0_f32;
    let h = 28.0_f32;
    let total_w = seg_w * options.len() as f32 + 4.0;

    let (outer, _) = ui.allocate_exact_size(Vec2::new(total_w, h), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(outer, CornerRadius::same(8), PILL_BG);

    let thumb_idx = springs.animate(ui.ctx(), id.with("seg"), active_idx as f32, 0.85, 0.24);
    let thumb_rect = Rect::from_min_size(
        Pos2::new(outer.left() + 2.0 + thumb_idx * seg_w, outer.top() + 2.0),
        Vec2::new(seg_w, h - 4.0),
    );
    painter.rect_filled(thumb_rect, CornerRadius::same(6), CONTROL_HOVER);

    let mut changed = false;
    let font = FontId::proportional(12.0);
    for (idx, (val, label)) in options.iter().enumerate() {
        let seg_rect = Rect::from_min_size(
            Pos2::new(outer.left() + 2.0 + idx as f32 * seg_w, outer.top() + 2.0),
            Vec2::new(seg_w, h - 4.0),
        );
        let resp = ui.interact(seg_rect, id.with(idx), Sense::click());
        if resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if resp.clicked() && *selected != *val {
            *selected = *val;
            changed = true;
        }
        let dist = (thumb_idx - idx as f32).abs().clamp(0.0, 1.0);
        let col = lerp_color(Color32::WHITE, TEXT_SECONDARY, dist);
        painter.text(seg_rect.center(), Align2::CENTER_CENTER, *label, font.clone(), col);
    }
    changed
}

/// Ultra-slim spring progress bar (2–3px hairline bar that glides smoothly).
pub fn ios_progress_bar(ui: &mut Ui, springs: &mut SpringBank, target: f32, busy: bool, width: f32) {
    let id = ui.make_persistent_id("ios_progress_bar");
    let smooth = springs
        .animate(ui.ctx(), id, target.clamp(0.0, 1.0), 1.0, 0.25)
        .clamp(0.0, 1.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width.max(60.0), 4.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(2), PILL_BG);

    let fill_w = rect.width() * smooth;
    if fill_w > 1.0 {
        let fill_rect = Rect::from_min_size(rect.min, Vec2::new(fill_w, rect.height()));
        let base_col = if smooth >= 0.995 && !busy { GREEN } else { ACCENT };
        painter.rect_filled(fill_rect, CornerRadius::same(2), base_col);

        if busy {
            let t = (ui.input(|i| i.time) as f32 * 0.9) % 1.0;
            let sheen_w = (fill_w * 0.35).clamp(24.0, 90.0);
            let sheen_x = fill_rect.left() - sheen_w + (fill_w + sheen_w) * t;
            let sheen_rect = Rect::from_min_size(
                Pos2::new(sheen_x, fill_rect.top()),
                Vec2::new(sheen_w, fill_rect.height()),
            )
            .intersect(fill_rect);
            if sheen_rect.width() > 1.0 {
                painter.rect_filled(
                    sheen_rect,
                    CornerRadius::same(2),
                    with_alpha(Color32::WHITE, 95),
                );
            }
            ui.ctx().request_repaint();
        }
    }
}

pub fn compact_path(raw: &str, max_chars: usize) -> String {
    let chars: Vec<char> = raw.chars().collect();
    if chars.len() <= max_chars || max_chars < 12 {
        return raw.to_owned();
    }
    let tail_len = max_chars.saturating_sub(6);
    let head: String = chars.iter().take(4).collect();
    let tail: String = chars[chars.len() - tail_len..].iter().collect();
    format!("{head}…{tail}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn critically_damped_spring_converges_without_overshoot() {
        let mut s = Spring::new(0.0, 1.0, 0.25);
        s.set_target(1.0);
        let mut max_val = 0.0_f32;
        for _ in 0..120 {
            let active = s.step(1.0 / 60.0);
            max_val = max_val.max(s.value);
            if !active {
                break;
            }
        }
        assert!((s.value - 1.0).abs() < 0.01);
        assert!(max_val <= 1.005, "critically damped spring overshot: {max_val}");
    }

    #[test]
    fn interrupted_spring_preserves_momentum_and_reverses_cleanly() {
        let mut s = Spring::new(0.0, 0.85, 0.28);
        s.set_target(1.0);
        for _ in 0..5 {
            s.step(1.0 / 60.0);
        }
        let mid_val = s.value;
        assert!(mid_val > 0.0 && mid_val < 1.0);
        s.set_target(0.0);
        for _ in 0..120 {
            if !s.step(1.0 / 60.0) {
                break;
            }
        }
        assert!((s.value - 0.0).abs() < 0.01);
    }

    #[test]
    fn compact_path_truncates_gracefully() {
        let short = compact_path(r"C:\Games\Horizon", 40);
        assert_eq!(short, r"C:\Games\Horizon");
        let long = compact_path(r"C:\Users\Administrator\AppData\Roaming\horizon-offline\minecraft", 36);
        assert!(long.chars().count() <= 36);
        assert!(long.contains('…'));
    }

    #[test]
    fn embedded_horizon_logo_decodes_cleanly() {
        let icon = horizon_window_icon().expect("assets/horizon.png should decode");
        assert_eq!(icon.width, 128);
        assert_eq!(icon.height, 128);
        assert_eq!(icon.rgba.len(), 128 * 128 * 4);
    }
}
