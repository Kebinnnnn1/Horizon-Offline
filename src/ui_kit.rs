//! Presentia-inspired Midnight Navy UI kit + official Horizon logo + Apple WWDC spring physics.
//!
//! Strict craft rules enforced here:
//! - Valid alpha colors ONLY (`from_rgb` or `from_rgba_unmultiplied` — NEVER unscaled `from_rgba_premultiplied`)
//! - Drawn geometric vector icons (consistent 1.5px stroke weight, zero Unicode glyph misalignment)
//! - Asymmetric press/release tactile springs (`0.08s` down / `0.16s` release), critically damped
//!   sub-220ms nav & segmented glides (`damping 1.0`), zero layout-shifting page transitions

use std::collections::HashMap;
use std::f32::consts::TAU;

use eframe::egui::{
    self, Align, Align2, Color32, ColorImage, CornerRadius, CursorIcon, FontData, FontDefinitions,
    FontFamily, FontId, Id, Layout, Margin, Pos2, Rect, ResizeDirection, RichText, Sense, Stroke,
    StrokeKind, TextureHandle, TextureOptions, Ui, Vec2, ViewportCommand,
};

// ── Presentia-Inspired Midnight Navy Palette (100% solid/valid alpha) ───────
pub const CANVAS: Color32 = Color32::from_rgb(11, 17, 30); // #0B111E deep midnight navy
pub const CHROME: Color32 = Color32::from_rgb(14, 21, 37); // #0E1525 integrated top bar & rail
pub const SURFACE: Color32 = Color32::from_rgb(18, 27, 46); // #121B2E elevated card
pub const PILL_BG: Color32 = Color32::from_rgb(24, 35, 58); // #18233A status & breadcrumb pill
pub const CONTROL_BG: Color32 = Color32::from_rgb(25, 37, 62); // #19253E subtle control fill
pub const CONTROL_HOVER: Color32 = Color32::from_rgb(34, 49, 80); // #223150 hover fill
pub const INPUT_BG: Color32 = Color32::from_rgb(13, 20, 35); // #0D1423 recessed input field
pub const HAIRLINE: Color32 = Color32::from_rgb(29, 41, 66); // #1D2942 crisp 1px divider
pub const CARD_STROKE: Color32 = Color32::from_rgb(34, 48, 78); // #22304E crisp card border

pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(243, 246, 252);
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(146, 160, 185);
pub const TEXT_TERTIARY: Color32 = Color32::from_rgb(94, 110, 138);

/// Luminous Horizon Lavender-Violet — matches the exact horizontal bar in `assets/horizon.png`
/// (7.8:1 WCAG AAA contrast with `ON_ACCENT`).
pub const ACCENT: Color32 = Color32::from_rgb(157, 141, 255); // #9D8DFF
pub const ACCENT_HOVER: Color32 = Color32::from_rgb(174, 160, 255);
pub const ON_ACCENT: Color32 = Color32::from_rgb(10, 14, 26);
pub const GREEN: Color32 = Color32::from_rgb(74, 222, 128); // #4ADE80
pub const AMBER: Color32 = Color32::from_rgb(251, 191, 36); // #FBBF24
pub const RED: Color32 = Color32::from_rgb(248, 113, 113); // #F87171

pub const APP_ICON_PNG: &[u8] = include_bytes!("../assets/app_icon.png");
const GEIST_REGULAR_TTF: &[u8] = include_bytes!("../assets/fonts/Geist-Regular.ttf");
const GEIST_SEMIBOLD_TTF: &[u8] = include_bytes!("../assets/fonts/Geist-SemiBold.ttf");
const GEIST_MONO_TTF: &[u8] = include_bytes!("../assets/fonts/GeistMono-Regular.ttf");
const BRICOLAGE_HEADING_TTF: &[u8] =
    include_bytes!("../assets/fonts/BricolageGrotesqueHeading-SemiBold.ttf");

pub fn horizon_window_icon() -> Option<egui::IconData> {
    eframe::icon_data::from_png_bytes(APP_ICON_PNG).ok()
}

pub fn load_horizon_logo_texture(ctx: &egui::Context) -> Option<TextureHandle> {
    let icon = horizon_window_icon()?;
    let size = [icon.width as usize, icon.height as usize];
    let img = ColorImage::from_rgba_unmultiplied(size, &icon.rgba);
    Some(ctx.load_texture("app_logo", img, TextureOptions::LINEAR))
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
        if crate::theme::active().reduced_motion {
            self.springs.insert(id, Spring::new(target, damping, response));
            return target;
        }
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

    /// Immediately resets a spring's position & velocity so the next `animate()` call
    /// performs a crisp entrance glide (e.g. tab switch or toast pop-in).
    pub fn reset(&mut self, id: Id, value: f32) {
        self.springs.insert(id, Spring::new(value, 1.0, 0.16));
    }

    /// Reads the current spring value without stepping it (returns `default` if unset).
    pub fn current_or(&self, id: Id, default: f32) -> f32 {
        self.springs.get(&id).map(|s| s.value).unwrap_or(default)
    }
}

/// Floating bottom-right friendly feedback toast (spring slide-up + scale from 0.95).
#[derive(Clone, Debug)]
pub struct ToastState {
    pub message: String,
    pub accent: Color32,
    pub created_at: std::time::Instant,
    pub duration_secs: f32,
}

impl ToastState {
    pub fn new(message: impl Into<String>, accent: Color32) -> Self {
        Self {
            message: message.into(),
            accent,
            created_at: std::time::Instant::now(),
            duration_secs: 3.1,
        }
    }

    pub fn is_expired(&self) -> bool {
        self.created_at.elapsed().as_secs_f32() >= self.duration_secs
    }

    pub fn remaining_frac(&self) -> f32 {
        let elapsed = self.created_at.elapsed().as_secs_f32();
        (1.0 - elapsed / self.duration_secs).clamp(0.0, 1.0)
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

/// Blends `fg` over `bg` at `alpha` (`0.0..=1.0`) to produce a crisp opaque Color32 —
/// completely immune to premultiplied-alpha GPU clamping artifacts.
pub fn blend_over(bg: Color32, fg: Color32, alpha: f32) -> Color32 {
    lerp_color(bg, fg, alpha.clamp(0.0, 1.0))
}

pub fn with_alpha(c: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), alpha)
}

pub fn configure_theme_and_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        "geist_regular".to_owned(),
        FontData::from_static(GEIST_REGULAR_TTF).into(),
    );
    fonts.font_data.insert(
        "geist_semibold".to_owned(),
        FontData::from_static(GEIST_SEMIBOLD_TTF).into(),
    );
    fonts.font_data.insert(
        "geist_mono".to_owned(),
        FontData::from_static(GEIST_MONO_TTF).into(),
    );
    fonts.font_data.insert(
        "bricolage_heading".to_owned(),
        FontData::from_static(BRICOLAGE_HEADING_TTF).into(),
    );
    if let Some(fam) = fonts.families.get_mut(&FontFamily::Proportional) {
        fam.insert(0, "geist_semibold".to_owned());
        fam.insert(0, "geist_regular".to_owned());
    }
    if let Some(fam) = fonts.families.get_mut(&FontFamily::Monospace) {
        fam.insert(0, "geist_mono".to_owned());
    }
    fonts.families.insert(
        FontFamily::Name("bricolage".into()),
        vec![
            "bricolage_heading".to_owned(),
            "geist_semibold".to_owned(),
            "geist_regular".to_owned(),
        ],
    );
    ctx.set_fonts(fonts);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(8.0, 6.0);
    style.spacing.button_padding = Vec2::new(10.0, 6.0);
    style.spacing.interact_size.y = 28.0;
    style.spacing.combo_height = 240.0;
    style.interaction.tooltip_delay = 0.22;
    style.animation_time = 0.12;
    ctx.set_style(style);

    apply_theme_visuals(ctx, crate::theme::active());
}

/// Applies the active `(Appearance, UiStyle)` tokens to egui's global `Visuals` live.
pub fn apply_theme_visuals(ctx: &egui::Context, t: crate::theme::ThemeTokens) {
    let mut style = (*ctx.style()).clone();
    style.animation_time = if t.reduced_motion { 0.0 } else { 0.12 };
    let mut visuals = if t.is_dark() {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    visuals.window_fill = if t.is_glass() { t.panel_bg } else { t.page_bg };
    visuals.panel_fill = if t.is_glass() { Color32::TRANSPARENT } else { t.page_bg };
    visuals.extreme_bg_color = t.input_bg;
    visuals.faint_bg_color = t.surface_bg;
    visuals.override_text_color = None;
    visuals.hyperlink_color = t.accent_soft;
    visuals.window_corner_radius = t.panel_radius();
    visuals.window_stroke = Stroke::new(1.0_f32, t.border);
    visuals.selection.bg_fill = with_alpha(t.accent, 64);
    visuals.selection.stroke = Stroke::new(2.0_f32, t.accent_soft);

    let r = t.control_radius();
    visuals.widgets.noninteractive.bg_fill = t.surface_bg;
    visuals.widgets.noninteractive.weak_bg_fill = t.surface_bg;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, t.hairline);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, t.ink_secondary);
    visuals.widgets.noninteractive.corner_radius = r;

    visuals.widgets.inactive.bg_fill = t.input_bg;
    visuals.widgets.inactive.weak_bg_fill = t.input_bg;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, t.border);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, t.ink_primary);
    visuals.widgets.inactive.corner_radius = r;

    visuals.widgets.hovered.bg_fill = t.input_focus_bg;
    visuals.widgets.hovered.weak_bg_fill = t.input_focus_bg;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, t.border_hover);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, t.ink_primary);
    visuals.widgets.hovered.corner_radius = r;

    visuals.widgets.active.bg_fill = t.input_focus_bg;
    visuals.widgets.active.weak_bg_fill = t.input_focus_bg;
    visuals.widgets.active.bg_stroke = Stroke::new(2.0_f32, t.accent_soft);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, t.ink_primary);
    visuals.widgets.active.corner_radius = r;

    visuals.widgets.open.bg_fill = t.panel_bg;
    visuals.widgets.open.weak_bg_fill = t.panel_bg;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, t.border);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, t.ink_primary);
    visuals.widgets.open.corner_radius = r;

    style.visuals = visuals;
    ctx.set_style(style);
}

// ── Frameless Edge Resize & Drawn Vector Window Controls ────────────────────

#[allow(dead_code)]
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

#[derive(Clone, Copy)]
#[allow(dead_code)]
pub enum WinCtrl {
    Minimize,
    Maximize(bool),
    Close,
}

/// Crisp vector-drawn `—` / `□` / `×` controls with asymmetric press feedback.
#[allow(dead_code)]
pub fn window_ctrl_btn(
    ui: &mut Ui,
    springs: &mut SpringBank,
    id_salt: &str,
    kind: WinCtrl,
) -> egui::Response {
    let id = ui.make_persistent_id(id_salt);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(30.0, 26.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let hover = springs.animate(ui.ctx(), id.with("h"), if resp.hovered() { 1.0 } else { 0.0 }, 1.0, 0.14);
    let pressed = resp.is_pointer_button_down_on();
    let press = springs.animate(
        ui.ctx(),
        id.with("p"),
        if pressed { 1.0 } else { 0.0 },
        if pressed { 1.0 } else { 0.92 },
        if pressed { 0.08 } else { 0.16 },
    );

    let th = crate::theme::active();
    let is_close = matches!(kind, WinCtrl::Close);
    let bg_target = if is_close {
        Color32::from_rgb(216, 52, 58)
    } else {
        th.control_hover
    };
    if hover > 0.01 {
        let scale = 1.0 - 0.05 * press;
        let draw = Rect::from_center_size(rect.center(), rect.size() * scale);
        ui.painter().rect_filled(
            draw,
            CornerRadius::same(6),
            with_alpha(bg_target, (bg_target.a() as f32 * hover).round() as u8),
        );
    }
    let hover_fg = if is_close { Color32::WHITE } else { th.ink_primary };
    let fg = lerp_color(th.ink_secondary, hover_fg, hover);
    let c = rect.center();
    let stroke = Stroke::new(1.3_f32, fg);
    let p = ui.painter();
    match kind {
        WinCtrl::Minimize => {
            p.line_segment([Pos2::new(c.x - 4.5, c.y + 0.5), Pos2::new(c.x + 4.5, c.y + 0.5)], stroke);
        }
        WinCtrl::Maximize(false) => {
            let r = Rect::from_center_size(c, Vec2::splat(8.5));
            p.rect_stroke(r, CornerRadius::same(1), stroke, StrokeKind::Middle);
        }
        WinCtrl::Maximize(true) => {
            let back = Rect::from_center_size(Pos2::new(c.x + 1.5, c.y - 1.5), Vec2::splat(7.0));
            let front = Rect::from_center_size(Pos2::new(c.x - 1.5, c.y + 1.5), Vec2::splat(7.0));
            p.rect_stroke(back, CornerRadius::same(1), Stroke::new(1.2_f32, with_alpha(fg, 170)), StrokeKind::Middle);
            p.rect_filled(front, CornerRadius::same(1), th.chrome_bg);
            p.rect_stroke(front, CornerRadius::same(1), stroke, StrokeKind::Middle);
        }
        WinCtrl::Close => {
            p.line_segment([Pos2::new(c.x - 4.0, c.y - 4.0), Pos2::new(c.x + 4.0, c.y + 4.0)], stroke);
            p.line_segment([Pos2::new(c.x + 4.0, c.y - 4.0), Pos2::new(c.x - 4.0, c.y + 4.0)], stroke);
        }
    }
    resp
}

// ── Crisp Custom Geometric Vector Icons (uniform 1.5px stroke) ──────────────

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RailIcon {
    Play,
    Versions,
    Skins,
    Packs,
    Mods,
    Logs,
    Settings,
}

pub fn paint_rail_icon(painter: &egui::Painter, center: Pos2, icon: RailIcon, color: Color32) {
    let stroke = Stroke::new(1.5_f32, color);
    match icon {
        RailIcon::Play => {
            let pts = vec![
                Pos2::new(center.x - 4.2, center.y - 5.8),
                Pos2::new(center.x + 6.2, center.y),
                Pos2::new(center.x - 4.2, center.y + 5.8),
            ];
            painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
        }
        RailIcon::Versions => {
            painter.line_segment(
                [Pos2::new(center.x, center.y - 6.0), Pos2::new(center.x, center.y + 2.5)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(center.x - 3.8, center.y - 1.0), Pos2::new(center.x, center.y + 2.8)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(center.x + 3.8, center.y - 1.0), Pos2::new(center.x, center.y + 2.8)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(center.x - 5.8, center.y + 5.8), Pos2::new(center.x + 5.8, center.y + 5.8)],
                stroke,
            );
        }
        RailIcon::Skins => {
            // Crisp avatar head + shoulders arc
            painter.circle_stroke(Pos2::new(center.x, center.y - 3.2), 3.2, stroke);
            let pts = vec![
                Pos2::new(center.x - 5.8, center.y + 6.2),
                Pos2::new(center.x - 4.4, center.y + 2.6),
                Pos2::new(center.x, center.y + 1.6),
                Pos2::new(center.x + 4.4, center.y + 2.6),
                Pos2::new(center.x + 5.8, center.y + 6.2),
            ];
            painter.add(egui::Shape::line(pts, stroke));
        }
        RailIcon::Packs => {
            // Stacked layers icon (Shaders & Resource Packs)
            let top = vec![
                Pos2::new(center.x, center.y - 6.2),
                Pos2::new(center.x + 6.5, center.y - 2.6),
                Pos2::new(center.x, center.y + 1.0),
                Pos2::new(center.x - 6.5, center.y - 2.6),
                Pos2::new(center.x, center.y - 6.2),
            ];
            painter.add(egui::Shape::line(top, stroke));
            let mid = vec![
                Pos2::new(center.x - 6.2, center.y + 1.4),
                Pos2::new(center.x, center.y + 4.8),
                Pos2::new(center.x + 6.2, center.y + 1.4),
            ];
            painter.add(egui::Shape::line(mid, stroke));
            let bot = vec![
                Pos2::new(center.x - 6.2, center.y + 4.6),
                Pos2::new(center.x, center.y + 7.8),
                Pos2::new(center.x + 6.2, center.y + 4.6),
            ];
            painter.add(egui::Shape::line(bot, Stroke::new(1.4_f32, with_alpha(color, 180))));
        }
        RailIcon::Mods => {
            let s = 4.6_f32;
            for (dx, dy) in [(-5.6, -5.6), (1.0, -5.6), (-5.6, 1.0), (1.0, 1.0)] {
                let r = Rect::from_min_size(Pos2::new(center.x + dx, center.y + dy), Vec2::splat(s));
                painter.rect_stroke(r, CornerRadius::same(1), stroke, StrokeKind::Middle);
            }
        }
        RailIcon::Logs => {
            let box_r = Rect::from_center_size(center, Vec2::new(14.5, 12.0));
            painter.rect_stroke(box_r, CornerRadius::same(3), stroke, StrokeKind::Middle);
            painter.line_segment(
                [Pos2::new(center.x - 3.8, center.y - 2.0), Pos2::new(center.x - 1.2, center.y)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(center.x - 3.8, center.y + 2.0), Pos2::new(center.x - 1.2, center.y)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(center.x + 0.8, center.y + 2.0), Pos2::new(center.x + 4.0, center.y + 2.0)],
                stroke,
            );
        }
        RailIcon::Settings => {
            painter.circle_stroke(center, 2.8, stroke);
            painter.circle_stroke(center, 5.8, Stroke::new(1.4_f32, with_alpha(color, 185)));
            for i in 0..8 {
                let a = (i as f32) * (TAU / 8.0);
                let p0 = Pos2::new(center.x + a.cos() * 5.6, center.y + a.sin() * 5.6);
                let p1 = Pos2::new(center.x + a.cos() * 7.6, center.y + a.sin() * 7.6);
                painter.line_segment([p0, p1], Stroke::new(1.6_f32, color));
            }
        }
    }
}

/// Crisp vector refresh icon button with satisfying 360° spring spin on click.
pub fn icon_refresh_button(
    ui: &mut Ui,
    springs: &mut SpringBank,
    id_salt: impl std::hash::Hash,
    enabled: bool,
) -> egui::Response {
    let id = ui.make_persistent_id(id_salt);
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::splat(28.0),
        if enabled { Sense::click() } else { Sense::hover() },
    );
    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let spin_id = id.with("spin");
    if enabled && resp.clicked() {
        springs.reset(spin_id, 0.0);
    }
    let spin_t = if springs.current_or(spin_id, 1.0) < 0.999 {
        springs.animate(ui.ctx(), spin_id, 1.0, 0.92, 0.34)
    } else {
        1.0
    };
    let hover = springs.animate(ui.ctx(), id.with("h"), if enabled && resp.hovered() { 1.0 } else { 0.0 }, 1.0, 0.14);
    let pressed = enabled && resp.is_pointer_button_down_on();
    let press = springs.animate(
        ui.ctx(),
        id.with("p"),
        if pressed { 1.0 } else { 0.0 },
        if pressed { 1.0 } else { 0.92 },
        if pressed { 0.08 } else { 0.16 },
    );

    let th = crate::theme::active();
    let draw = Rect::from_center_size(rect.center(), rect.size() * (1.0 - 0.05 * press));
    let bg = lerp_color(th.control_bg, th.control_hover, hover);
    let border = lerp_color(th.border, th.border_hover, hover);
    let cr = if th.is_glass() { CornerRadius::same(14) } else { th.control_radius() };
    ui.painter().rect(
        draw,
        cr,
        bg,
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );

    let fg = if !enabled {
        th.ink_disabled
    } else {
        lerp_color(th.ink_secondary, th.ink_primary, hover.max(1.0 - spin_t))
    };
    let c = draw.center();
    let r = 5.2_f32;
    let rot = spin_t * TAU;
    let mut pts = Vec::with_capacity(14);
    for i in 0..=13 {
        let a = rot - 0.5 + (TAU * 0.78) * (i as f32 / 13.0);
        pts.push(Pos2::new(c.x + a.cos() * r, c.y + a.sin() * r));
    }
    let st = Stroke::new(1.5_f32, fg);
    ui.painter().add(egui::Shape::line(pts, st));
    // Tiny arrowhead rotated smoothly with the arc
    let tip_a = rot - 0.5_f32;
    let tip = Pos2::new(c.x + tip_a.cos() * r, c.y + tip_a.sin() * r);
    let arm1 = tip_a - 2.35;
    let arm2 = tip_a - 0.95;
    ui.painter().line_segment([tip, Pos2::new(tip.x + arm1.cos() * 3.3, tip.y + arm1.sin() * 3.3)], st);
    ui.painter().line_segment([tip, Pos2::new(tip.x + arm2.cos() * 3.3, tip.y + arm2.sin() * 3.3)], st);
    resp
}

/// Vector-drawn chevron that smoothly rotates from right-pointing (`t = 0`) to down-pointing (`t = 1`).
pub fn paint_chevron(painter: &egui::Painter, center: Pos2, size: f32, rot_t: f32, color: Color32) {
    let angle = rot_t.clamp(0.0, 1.0) * (std::f32::consts::FRAC_PI_2);
    let rot = |dx: f32, dy: f32| -> Pos2 {
        let ca = angle.cos();
        let sa = angle.sin();
        Pos2::new(center.x + dx * ca - dy * sa, center.y + dx * sa + dy * ca)
    };
    let p0 = rot(-size * 0.35, -size * 0.65);
    let p1 = rot(size * 0.45, 0.0);
    let p2 = rot(-size * 0.35, size * 0.65);
    painter.add(egui::Shape::line(vec![p0, p1, p2], Stroke::new(1.5_f32, color)));
}

/// Sleek rotating circular arc spinner (matches Presentia's loading ring).
pub fn paint_spinner(ui: &Ui, center: Pos2, radius: f32, color: Color32) {
    let time = ui.input(|i| i.time) as f32;
    let start = time * 5.2;
    let sweep = TAU * 0.68;
    let segments = 18;
    let painter = ui.painter();

    painter.circle_stroke(center, radius, Stroke::new(1.8_f32, blend_over(PILL_BG, color, 0.22)));

    let mut pts = Vec::with_capacity(segments + 1);
    for i in 0..=segments {
        let a = start + sweep * (i as f32 / segments as f32);
        pts.push(Pos2::new(center.x + a.cos() * radius, center.y + a.sin() * radius));
    }
    painter.add(egui::Shape::line(pts, Stroke::new(1.8_f32, color)));
    ui.ctx().request_repaint();
}

// ── Layout & Container Primitives ───────────────────────────────────────────

/// Crisp vector-drawn 7px status dot (optically centered, zero Unicode glyph misalignment).
pub fn status_dot(ui: &mut Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(10.0, 16.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 3.5, color);
}

/// Strictly LEFT-ALIGNED fixed-width column cell (exact `width`, never expands or centers).
pub fn left_label(ui: &mut Ui, width: f32, text: RichText) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 22.0), Sense::hover());
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    child.add(egui::Label::new(text).truncate());
}

/// Fixed-width left-aligned slot for arbitrary inline widgets (badges, tags, etc.) so columns
/// stay dead-straight across every row.
pub fn left_slot(ui: &mut Ui, width: f32, height: f32, add_contents: impl FnOnce(&mut Ui)) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    add_contents(&mut child);
}

pub fn section_caption(ui: &mut Ui, title: &str) {
    ui.add_space(6.0);
    ui.label(
        RichText::new(title.to_ascii_uppercase())
            .size(11.0)
            .strong()
            .color(TEXT_TERTIARY),
    );
    ui.add_space(6.0);
}

pub fn surface_card() -> egui::Frame {
    let t = crate::theme::active();
    egui::Frame::new()
        .fill(t.surface_bg)
        .stroke(Stroke::new(1.0_f32, t.border))
        .corner_radius(t.panel_radius())
        .inner_margin(Margin::symmetric(16, 14))
}

pub fn grouped_card() -> egui::Frame {
    let t = crate::theme::active();
    egui::Frame::new()
        .fill(t.surface_bg)
        .stroke(Stroke::new(1.0_f32, t.border))
        .corner_radius(t.panel_radius())
        .inner_margin(Margin::symmetric(16, 8))
}

/// Paints a genuine Gaussian-blurred frosted-glass card (or solid Blocks plate) behind `add_contents`.
pub fn frosted_panel_card(
    ui: &mut Ui,
    margin: Margin,
    tint_fill: Color32,
    border: Color32,
    elevated_shadow: bool,
    add_contents: impl FnOnce(&mut Ui),
) {
    let t = crate::theme::active();
    let pad_x = (margin.left as f32) + (margin.right as f32) + 2.0;
    let w = (ui.available_width() - pad_x).max(120.0);
    let bg_idx = ui.painter().add(egui::Shape::Noop);
    let resp = egui::Frame::new()
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::NONE)
        .inner_margin(margin)
        .show(ui, |ui| {
            ui.set_min_width(w);
            ui.set_max_width(w);
            add_contents(ui);
        });
    let mut bg_shapes = Vec::new();
    let rect = resp.response.rect;
    {
        let mut temp_painter = ui.painter().clone();
        // Record shapes via a temporary layer-like collector by painting into a sub-callback?
        // Instead, paint directly onto an off-idx painter using `Shape::Vec` via helper below:
        let _ = &mut temp_painter;
    }
    collect_frosted_shapes(&mut bg_shapes, rect, t.r_panel as f32, tint_fill, border, elevated_shadow);
    ui.painter().set(bg_idx, egui::Shape::Vec(bg_shapes));
}

fn collect_frosted_shapes(
    out: &mut Vec<egui::Shape>,
    rect: Rect,
    radius: f32,
    tint_fill: Color32,
    border: Color32,
    elevated_shadow: bool,
) {
    // Delegate to a minimal recording helper in backdrop via `paint_frosted_shapes`
    crate::backdrop::paint_frosted_shapes(out, rect, radius, tint_fill, border, elevated_shadow);
}

/// Renders a `surface_card()` that ALWAYS spans the full available width cleanly (never shrinks
/// to content width on rows that only contain short horizontal controls).
pub fn full_surface_card(ui: &mut Ui, add_contents: impl FnOnce(&mut Ui)) {
    let t = crate::theme::active();
    frosted_panel_card(
        ui,
        Margin::symmetric(16, 14),
        t.surface_bg,
        t.border,
        true,
        add_contents,
    );
}

/// Renders a `grouped_card()` that ALWAYS spans the full available width cleanly so stacked cards
/// align flush left-to-right on every tab and window size.
pub fn full_grouped_card(ui: &mut Ui, add_contents: impl FnOnce(&mut Ui)) {
    let t = crate::theme::active();
    frosted_panel_card(
        ui,
        Margin::symmetric(16, 10),
        t.surface_bg,
        t.border,
        true,
        add_contents,
    );
}

/// Clean elevated hero card with subtle accent border for primary status & CTA.
pub fn full_hero_card(ui: &mut Ui, accent: Color32, add_contents: impl FnOnce(&mut Ui)) {
    let t = crate::theme::active();
    let fill = if t.is_glass() {
        t.panel_bg
    } else {
        blend_over(t.surface_bg, accent, 0.06)
    };
    let rim = blend_over(t.border, accent, 0.30);
    frosted_panel_card(ui, Margin::symmetric(20, 18), fill, rim, true, add_contents);
}

/// Renders a responsive centered content column capped at `max_w` on wide/maximized screens,
/// while filling 100% of available width on compact screens.
pub fn responsive_container(ui: &mut Ui, max_w: f32, add_contents: impl FnOnce(&mut Ui)) {
    let avail = ui.available_width();
    if avail > max_w + 8.0 {
        let side = ((avail - max_w) * 0.5).floor();
        let rect = Rect::from_min_size(
            Pos2::new(ui.cursor().left() + side, ui.cursor().top()),
            Vec2::new(max_w, ui.available_height().max(40.0)),
        );
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect)
                .layout(Layout::top_down(Align::LEFT)),
        );
        child.set_width(max_w);
        add_contents(&mut child);
        let used_h = (child.min_rect().height()).max(0.0);
        ui.allocate_space(Vec2::new(avail, used_h));
    } else {
        add_contents(ui);
    }
}

/// Reserves a clean right-hand gutter (`14px`) inside a `ScrollArea` so the floating/solid
/// vertical scrollbar NEVER overlaps card borders or right-aligned buttons.
pub fn scroll_content(ui: &mut Ui, add_contents: impl FnOnce(&mut Ui)) {
    let inner_w = (ui.available_width() - 14.0).max(160.0);
    ui.allocate_ui_with_layout(
        Vec2::new(inner_w, 0.0),
        Layout::top_down(Align::LEFT),
        |ui| {
            ui.set_min_width(inner_w);
            ui.set_max_width(inner_w);
            add_contents(ui);
        },
    );
}

/// Helper that truncates text cleanly with an ellipsis (`…`) to fit within `max_px` pixels.
pub fn ellipsize_to_width(ui: &Ui, text: &str, font: &FontId, max_px: f32) -> String {
    if max_px <= 12.0 {
        return String::new();
    }
    let full_w = ui.fonts(|f| f.layout_no_wrap(text.to_owned(), font.clone(), Color32::WHITE).size().x);
    if full_w <= max_px {
        return text.to_owned();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut lo = 0usize;
    let mut hi = chars.len();
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let mut candidate: String = chars[..mid].iter().collect();
        candidate.push('…');
        let w = ui.fonts(|f| f.layout_no_wrap(candidate, font.clone(), Color32::WHITE).size().x);
        if w <= max_px {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let mut out: String = chars[..lo].iter().collect();
    out.push('…');
    out
}

pub fn hairline_divider(ui: &mut Ui) {
    let t = crate::theme::active();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter()
        .line_segment([rect.left_center(), rect.right_center()], Stroke::new(1.0_f32, t.hairline));
}

pub fn pill_chip(ui: &mut Ui, text: &str, fg: Color32, bg: Color32) {
    let t = crate::theme::active();
    let galley = ui.painter().layout_no_wrap(
        text.to_owned(),
        FontId::monospace(10.0),
        fg,
    );
    let w = (galley.size().x + 16.0).max(66.0);
    let h = 22.0;
    let r = if t.is_glass() { CornerRadius::same(11) } else { t.pill_radius() };
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
    ui.painter().rect_filled(rect, r, bg);
    ui.painter().rect_stroke(
        rect,
        r,
        Stroke::new(1.0_f32, blend_over(bg, fg, 0.30)),
        StrokeKind::Inside,
    );
    let text_pos = Pos2::new(
        rect.center().x - galley.size().x * 0.5,
        rect.center().y - galley.size().y * 0.5,
    );
    ui.painter().galley(text_pos, galley, fg);
}

pub fn pill_badge(ui: &mut Ui, text: &str, color: Color32) {
    let t = crate::theme::active();
    let (fg, bg) = if t.is_dark() {
        let dark_base = Color32::from_rgb(16, 13, 30);
        (
            blend_over(color, Color32::WHITE, 0.22),
            with_alpha(blend_over(dark_base, color, 0.24), 220),
        )
    } else {
        // Guarantee high WCAG contrast (> 7:1) in Light mode even for bright pastel inputs
        let deep_fg = blend_over(color, Color32::from_rgb(17, 12, 36), 0.62);
        let soft_bg = blend_over(Color32::from_rgb(245, 247, 253), color, 0.22);
        (deep_fg, soft_bg)
    };
    pill_chip(ui, text, fg, bg);
}

// ── Tactile Spring-Animated Controls (Uniform Chip Sizes & Asymmetric Press) ─

/// Allocated two-zone row whose left and right panels can be rendered sequentially
/// (avoiding Rust double-mutable-borrow conflicts when both sides use `&mut self` or `&mut springs`).
pub struct SplitRow {
    row_rect: Rect,
    left_rect: Rect,
    right_rect: Option<Rect>,
}

impl SplitRow {
    pub fn new(ui: &mut Ui, height: f32, right_w: f32) -> Self {
        let total_w = ui.available_width().max(120.0);
        let gap = if right_w > 0.0 { 10.0 } else { 0.0 };
        let left_w = (total_w - right_w - gap).max(40.0);
        let (row_rect, _) = ui.allocate_exact_size(Vec2::new(total_w, height), Sense::hover());

        let left_rect = Rect::from_min_size(row_rect.min, Vec2::new(left_w, height));
        let right_rect = (right_w > 0.0).then(|| {
            Rect::from_min_size(
                Pos2::new(row_rect.right() - right_w, row_rect.top()),
                Vec2::new(right_w, height),
            )
        });
        Self { row_rect, left_rect, right_rect }
    }

    /// Paints a whisper-soft spring hover highlight behind this row when the pointer is over it.
    pub fn paint_hover(&self, ui: &Ui, springs: &mut SpringBank, id_salt: impl std::hash::Hash) {
        let hovered = ui
            .ctx()
            .input(|i| i.pointer.hover_pos().is_some_and(|p| self.row_rect.contains(p)));
        let id = ui.make_persistent_id(("row_h", id_salt));
        let h = springs.animate(ui.ctx(), id, if hovered { 1.0 } else { 0.0 }, 1.0, 0.14);
        if h > 0.01 {
            let t = crate::theme::active();
            let bg_rect = self.row_rect.expand2(Vec2::new(8.0, 3.0));
            ui.painter().rect_filled(
                bg_rect,
                t.row_radius(),
                with_alpha(t.surface_hover, (t.surface_hover.a() as f32 * h).round() as u8),
            );
        }
    }

    pub fn left(&self, ui: &mut Ui, f: impl FnOnce(&mut Ui, f32)) {
        let mut left_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(self.left_rect)
                .layout(Layout::left_to_right(Align::Center)),
        );
        left_ui.set_clip_rect(self.left_rect.expand2(Vec2::new(0.0, 4.0)).intersect(ui.clip_rect()));
        f(&mut left_ui, self.left_rect.width());
    }

    pub fn right(&self, ui: &mut Ui, f: impl FnOnce(&mut Ui)) {
        if let Some(right_rect) = self.right_rect {
            let mut right_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(right_rect)
                    .layout(Layout::right_to_left(Align::Center)),
            );
            right_ui.set_clip_rect(right_rect.expand2(Vec2::new(0.0, 4.0)).intersect(ui.clip_rect()));
            f(&mut right_ui);
        }
    }
}

/// Strictly non-overlapping 2-zone row: allocates full width, reserves exact `right_w` on the
/// right, and clips the left region strictly to `total_w - right_w - gap` so inputs/paths NEVER
/// collide with right-aligned buttons at ANY window size.
pub fn split_row(
    ui: &mut Ui,
    height: f32,
    right_w: f32,
    left_fn: impl FnOnce(&mut Ui, f32),
    right_fn: impl FnOnce(&mut Ui),
) {
    let row = SplitRow::new(ui, height, right_w);
    row.left(ui, left_fn);
    row.right(ui, right_fn);
}

/// Responsive page header: Title + subtitle cleanly clipped on the left, CTA pill on the right
/// on normal viewports, stacking cleanly below whenever space gets tight (`avail < right_w + 260`)
/// so title/subtitle and buttons NEVER collide at ANY window width.
pub fn page_header(
    ui: &mut Ui,
    title: &str,
    subtitle: &str,
    right_w: f32,
    cta_fn: impl FnOnce(&mut Ui),
) {
    let avail = ui.available_width();
    let stack_threshold = (right_w + 260.0).max(500.0);
    if avail < stack_threshold {
        ui.label(RichText::new(title).size(26.0).strong().color(TEXT_PRIMARY));
        ui.add_space(3.0);
        ui.add(egui::Label::new(RichText::new(subtitle).size(13.0).color(TEXT_SECONDARY)).wrap());
        ui.add_space(10.0);
        ui.horizontal_wrapped(cta_fn);
    } else {
        let total_w = avail;
        let left_w = (total_w - right_w - 14.0).max(180.0);
        let height = 74.0_f32;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(total_w, height), Sense::hover());

        let left_rect = Rect::from_min_size(rect.min, Vec2::new(left_w, height));
        let mut left_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(left_rect)
                .layout(Layout::top_down(Align::LEFT)),
        );
        left_ui.spacing_mut().item_spacing.y = 4.0;
        left_ui.set_clip_rect(left_rect.expand2(Vec2::new(0.0, 4.0)).intersect(ui.clip_rect()));
        let t = crate::theme::active();
        left_ui.add(
            egui::Label::new(
                RichText::new(title)
                    .font(crate::theme::heading_font(27.0))
                    .color(t.ink_primary),
            )
            .truncate(),
        );
        left_ui.add(egui::Label::new(RichText::new(subtitle).size(13.0).color(t.ink_secondary)).truncate());

        let right_rect = Rect::from_min_size(
            Pos2::new(rect.right() - right_w, rect.top()),
            Vec2::new(right_w, height),
        );
        let mut right_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(right_rect)
                .layout(Layout::right_to_left(Align::Center)),
        );
        right_ui.set_clip_rect(right_rect.intersect(ui.clip_rect()));
        cta_fn(&mut right_ui);
    }
}

/// Composites a crisp `36×32` front + back Minecraft character sprite (base + outer overlay layers)
/// from a `64×64`, `64×32`, or HD (`128×128`, etc.) RGBA skin PNG and uploads it with `NEAREST` filtering.
pub fn build_skin_preview_texture(
    ctx: &egui::Context,
    rgba: &[u8],
    src_w: u32,
    src_h: u32,
    slim: bool,
) -> TextureHandle {
    let out_w = 36usize;
    let out_h = 32usize;
    let mut canvas = vec![0u8; out_w * out_h * 4];
    let scale = (src_w / 64).max(1) as usize;
    let norm_h = src_h / (scale as u32);

    let mut blit = |sx: usize, sy: usize, w: usize, h: usize, dx: usize, dy: usize, overlay: bool| {
        let sx_px = sx * scale;
        let sy_px = sy * scale;
        if sy_px + h * scale > src_h as usize || sx_px + w * scale > src_w as usize {
            return;
        }
        for row in 0..h {
            for col in 0..w {
                let si = ((sy_px + row * scale) * src_w as usize + (sx_px + col * scale)) * 4;
                let di = ((dy + row) * out_w + (dx + col)) * 4;
                if si + 3 >= rgba.len() || di + 3 >= canvas.len() {
                    continue;
                }
                let sa = rgba[si + 3];
                if overlay && sa == 0 {
                    continue;
                }
                if !overlay || sa == 255 {
                    canvas[di..di + 4].copy_from_slice(&rgba[si..si + 4]);
                    if !overlay {
                        canvas[di + 3] = 255;
                    }
                } else {
                    let a = sa as f32 / 255.0;
                    for c in 0..3 {
                        let blended = rgba[si + c] as f32 * a + canvas[di + c] as f32 * (1.0 - a);
                        canvas[di + c] = blended.round().clamp(0.0, 255.0) as u8;
                    }
                    canvas[di + 3] = 255;
                }
            }
        }
    };

    let arm_w = if slim { 3 } else { 4 };
    let left_arm_x = 4 - arm_w;
    let bx = 20usize; // Back view X offset (16px front + 4px gap)

    // ── Front view (x: 0..16) ──
    blit(8, 8, 8, 8, 4, 0, false); // Head
    blit(20, 20, 8, 12, 4, 8, false); // Torso
    blit(44, 20, arm_w, 12, left_arm_x, 8, false); // Right arm (viewer left)
    blit(4, 20, 4, 12, 4, 20, false); // Right leg (viewer left)

    // ── Back view (x: 20..36) ──
    blit(24, 8, 8, 8, bx + 4, 0, false); // Head back
    blit(32, 20, 8, 12, bx + 4, 8, false); // Torso back
    blit(48 + arm_w, 20, arm_w, 12, bx + 12, 8, false); // Right arm back (viewer right)
    blit(12, 20, 4, 12, bx + 8, 20, false); // Right leg back (viewer right)

    if norm_h >= 64 {
        // Front left limbs + overlays
        blit(36, 52, arm_w, 12, 12, 8, false);
        blit(20, 52, 4, 12, 8, 20, false);
        blit(40, 8, 8, 8, 4, 0, true);
        blit(20, 36, 8, 12, 4, 8, true);
        blit(44, 36, arm_w, 12, left_arm_x, 8, true);
        blit(52, 52, arm_w, 12, 12, 8, true);
        blit(4, 36, 4, 12, 4, 20, true);
        blit(4, 52, 4, 12, 8, 20, true);

        // Back left limbs + overlays
        blit(40 + arm_w, 52, arm_w, 12, bx + left_arm_x, 8, false);
        blit(28, 52, 4, 12, bx + 4, 20, false);
        blit(56, 8, 8, 8, bx + 4, 0, true);
        blit(32, 36, 8, 12, bx + 4, 8, true);
        blit(48 + arm_w, 36, arm_w, 12, bx + 12, 8, true);
        blit(56 + arm_w, 52, arm_w, 12, bx + left_arm_x, 8, true);
        blit(12, 36, 4, 12, bx + 8, 20, true);
        blit(12, 52, 4, 12, bx + 4, 20, true);
    } else {
        // Legacy 64x32 skin mirrors right limbs onto left
        blit(44, 20, arm_w, 12, 12, 8, false);
        blit(4, 20, 4, 12, 8, 20, false);
        blit(40, 8, 8, 8, 4, 0, true);
        blit(48 + arm_w, 20, arm_w, 12, bx + left_arm_x, 8, false);
        blit(12, 20, 4, 12, bx + 4, 20, false);
        blit(56, 8, 8, 8, bx + 4, 0, true);
    }

    let img = ColorImage::from_rgba_unmultiplied([out_w, out_h], &canvas);
    ctx.load_texture("skin_preview", img, TextureOptions::NEAREST)
}

/// Composites a crisp `8×8` head portrait (base face + outer hat overlay) for the Play Hero avatar.
pub fn build_skin_head_texture(
    ctx: &egui::Context,
    rgba: &[u8],
    src_w: u32,
    src_h: u32,
) -> TextureHandle {
    let out_w = 8usize;
    let out_h = 8usize;
    let mut canvas = vec![0u8; out_w * out_h * 4];
    let scale = (src_w / 64).max(1) as usize;

    let mut blit_head = |sx: usize, sy: usize, overlay: bool| {
        let sx_px = sx * scale;
        let sy_px = sy * scale;
        if sy_px + 8 * scale > src_h as usize || sx_px + 8 * scale > src_w as usize {
            return;
        }
        for row in 0..8 {
            for col in 0..8 {
                let si = ((sy_px + row * scale) * src_w as usize + (sx_px + col * scale)) * 4;
                let di = (row * out_w + col) * 4;
                if si + 3 >= rgba.len() || di + 3 >= canvas.len() {
                    continue;
                }
                let sa = rgba[si + 3];
                if overlay && sa == 0 {
                    continue;
                }
                if !overlay || sa == 255 {
                    canvas[di..di + 4].copy_from_slice(&rgba[si..si + 4]);
                    if !overlay {
                        canvas[di + 3] = 255;
                    }
                } else {
                    let a = sa as f32 / 255.0;
                    for c in 0..3 {
                        let blended = rgba[si + c] as f32 * a + canvas[di + c] as f32 * (1.0 - a);
                        canvas[di + c] = blended.round().clamp(0.0, 255.0) as u8;
                    }
                    canvas[di + 3] = 255;
                }
            }
        }
    };

    blit_head(8, 8, false);
    blit_head(40, 8, true);

    let img = ColorImage::from_rgba_unmultiplied([out_w, out_h], &canvas);
    ctx.load_texture("skin_head_avatar", img, TextureOptions::NEAREST)
}

/// Standard matched control sizes so buttons across every tab align cleanly.
pub const CTA_PILL_SIZE: Vec2 = Vec2::new(132.0, 34.0);
pub const ROW_CHIP_SIZE: Vec2 = Vec2::new(78.0, 26.0);

#[derive(Clone, Copy)]
#[allow(dead_code)]
pub enum ButtonTone {
    /// Horizon Primary gradient CTA (36px standard / 56px Hero Play) with glow & sheen sweep
    PrimaryPill,
    /// Secondary Glass button (`white/8%` rest -> `white/14%` hover -> `white/18%` active)
    Chip,
    /// Ghost / quiet button (transparent rest -> `white/6%` hover)
    ChipSoft,
    /// High-contrast solid action button (white on dark / deep ink on light)
    Solid,
    /// Destructive action button (`#ff8a8a`, `#ff6b6b` @ 12% hover)
    Danger,
}

pub fn ios_button(
    ui: &mut Ui,
    springs: &mut SpringBank,
    id_salt: impl std::hash::Hash,
    label: &str,
    tone: ButtonTone,
    size: Vec2,
    enabled: bool,
) -> egui::Response {
    let id = ui.make_persistent_id(id_salt);
    let is_hero = size.y >= 48.0;
    let font_size = if is_hero {
        16.0
    } else if matches!(tone, ButtonTone::PrimaryPill | ButtonTone::Solid) {
        13.5
    } else {
        12.2
    };
    let font = FontId::proportional(font_size);

    let text_width = ui.fonts(|f| {
        f.layout_no_wrap(label.to_owned(), font.clone(), Color32::WHITE)
            .size()
            .x
    });
    let pad = if is_hero {
        36.0
    } else if matches!(tone, ButtonTone::PrimaryPill | ButtonTone::Solid) {
        28.0
    } else {
        18.0
    };
    let desired = Vec2::new(size.x.max(text_width + pad), size.y);
    let (rect, response) = ui.allocate_exact_size(
        desired,
        if enabled { Sense::click() } else { Sense::hover() },
    );
    if enabled && response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let pressed = enabled && response.is_pointer_button_down_on();
    let hovered = enabled && response.hovered();

    let press_t = springs.animate(
        ui.ctx(),
        id.with("press"),
        if pressed { 1.0 } else { 0.0 },
        if pressed { 1.0 } else { 0.92 },
        if pressed { 0.07 } else { 0.14 },
    );
    let hover_t = springs.animate(
        ui.ctx(),
        id.with("hover"),
        if hovered { 1.0 } else { 0.0 },
        1.0,
        0.14,
    );

    let t = crate::theme::active();
    let draw_rect = rect;
    let radius = if is_hero {
        t.r_large
    } else {
        t.r_control
    };
    let cr = CornerRadius::same(radius);
    let painter = ui.painter();

    if matches!(tone, ButtonTone::PrimaryPill) {
        // Multi-layer soft colored glow underneath (collapses when pressed)
        let glow_strength = (1.0 - press_t * 0.92).max(0.0);
        if enabled && glow_strength > 0.02 {
            for (dy, expand, a_scale) in [
                (5.0 + 3.0 * hover_t, 5.0 + 3.5 * hover_t, 0.14 + 0.10 * hover_t),
                (3.0 + 1.5 * hover_t, 2.0 + 1.5 * hover_t, 0.22 + 0.14 * hover_t),
            ] {
                let glow_rect = draw_rect
                    .translate(Vec2::new(0.0, dy))
                    .expand2(Vec2::new(expand * 0.55, expand * 0.35));
                painter.rect_filled(
                    glow_rect,
                    CornerRadius::same(radius.saturating_add(4)),
                    with_alpha(t.accent, (255.0 * a_scale * glow_strength).round() as u8),
                );
            }
            if hover_t > 0.02 {
                painter.rect_stroke(
                    draw_rect.expand(1.0),
                    CornerRadius::same(radius.saturating_add(1)),
                    Stroke::new(1.0_f32, with_alpha(t.accent_soft, (128.0 * hover_t * glow_strength) as u8)),
                    StrokeKind::Outside,
                );
            }
        }

        let base_a = if !enabled {
            115
        } else if pressed {
            235 // opacity 0.92
        } else {
            255
        };
        let c1 = with_alpha(lerp_color(t.accent, t.accent_hover, hover_t * 0.55), base_a);
        let c2 = with_alpha(lerp_color(t.accent_shift, t.accent_soft, hover_t * 0.30), base_a);

        // Seamless per-vertex 135-degree diagonal gradient rounded rectangle (ZERO seam!)
        crate::backdrop::paint_gradient_rounded_rect(painter, draw_rect, radius as f32, c1, c2);

        // Inset top-edge highlight: white/22% rest -> white/28% hover
        let top_a = ((0.22 + 0.06 * hover_t) * 255.0).round() as u8;
        painter.line_segment(
            [
                Pos2::new(draw_rect.left() + radius as f32 * 0.65, draw_rect.top() + 1.0),
                Pos2::new(draw_rect.right() - radius as f32 * 0.65, draw_rect.top() + 1.0),
            ],
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, top_a)),
        );

        // 1px border: white/16% rest -> white/34% hover
        let border_a = ((0.16 + 0.18 * hover_t) * 255.0).round() as u8;
        painter.rect_stroke(
            draw_rect,
            cr,
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, border_a)),
            StrokeKind::Inside,
        );

        let fg = if enabled { t.on_accent } else { with_alpha(t.on_accent, 145) };
        painter.text(draw_rect.center(), Align2::CENTER_CENTER, label, font, fg);
    } else if matches!(tone, ButtonTone::Solid) {
        if enabled && hover_t > 0.02 {
            painter.rect_filled(
                draw_rect.translate(Vec2::new(0.0, 3.0)),
                cr,
                Color32::from_rgba_unmultiplied(0, 0, 0, (64.0 * hover_t * (1.0 - press_t)) as u8),
            );
        }
        let op = if !enabled {
            0.35
        } else if pressed {
            0.85
        } else {
            1.0 - 0.06 * hover_t
        };
        let fill = with_alpha(t.solid_bg, (op * 255.0).round() as u8);
        painter.rect_filled(draw_rect, cr, fill);
        painter.text(draw_rect.center(), Align2::CENTER_CENTER, label, font, t.on_solid);
    } else {
        let (fill, border, fg) = match tone {
            ButtonTone::Chip => {
                let bg = if !enabled {
                    t.ink_at(0.04)
                } else if pressed {
                    t.control_pressed
                } else {
                    lerp_color(t.control_bg, t.control_hover, hover_t)
                };
                let bd = if !enabled {
                    t.hairline
                } else {
                    lerp_color(t.border, t.border_hover, hover_t)
                };
                let fg = if enabled { t.ink_primary } else { t.ink_disabled };
                (bg, bd, fg)
            }
            ButtonTone::ChipSoft => {
                let bg = if !enabled {
                    if t.is_dark() {
                        t.ink_at(0.03)
                    } else {
                        Color32::from_rgba_unmultiplied(238, 241, 249, 175)
                    }
                } else if pressed {
                    t.control_pressed
                } else if t.is_dark() {
                    lerp_color(Color32::TRANSPARENT, t.surface_hover, hover_t)
                } else {
                    lerp_color(t.control_bg, t.control_hover, hover_t)
                };
                let bd = if !enabled {
                    t.hairline
                } else if t.is_dark() {
                    lerp_color(t.hairline, t.border, hover_t)
                } else {
                    lerp_color(t.border, t.border_hover, hover_t)
                };
                let fg = if !enabled {
                    t.ink_disabled
                } else if t.is_dark() {
                    lerp_color(t.ink_secondary, t.ink_primary, hover_t)
                } else {
                    lerp_color(t.ink_strong, t.ink_primary, hover_t)
                };
                (bg, bd, fg)
            }
            ButtonTone::Danger => {
                let bg = if !enabled {
                    Color32::TRANSPARENT
                } else if pressed {
                    with_alpha(t.danger, 56)
                } else {
                    lerp_color(Color32::TRANSPARENT, t.danger_hover_bg, hover_t)
                };
                let bd = lerp_color(with_alpha(t.danger, 70), with_alpha(t.danger, 140), hover_t);
                let fg = if enabled { t.danger } else { t.ink_disabled };
                (bg, bd, fg)
            }
            ButtonTone::PrimaryPill | ButtonTone::Solid => unreachable!(),
        };
        painter.rect(
            draw_rect,
            cr,
            fill,
            Stroke::new(1.0_f32, border),
            StrokeKind::Inside,
        );
        painter.text(draw_rect.center(), Align2::CENTER_CENTER, label, font, fg);
    }

    if response.has_focus() {
        painter.rect_stroke(
            draw_rect.expand(2.0),
            CornerRadius::same(radius.saturating_add(2)),
            Stroke::new(2.0_f32, t.accent_soft),
            StrokeKind::Outside,
        );
    }
    response
}

/// Renders a crisp `38×38` mod icon tile (actual PNG texture when available, or a clean
/// monogram fallback badge while loading / when no icon is provided).
pub fn paint_mod_icon(
    ui: &mut Ui,
    tex: Option<&TextureHandle>,
    fallback_name: &str,
    accent: Color32,
) {
    let t = crate::theme::active();
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(38.0), Sense::hover());
    let cr = t.control_radius();
    let p = ui.painter();

    if let Some(handle) = tex {
        p.rect_filled(rect, cr, t.input_bg);
        egui::Image::new((handle.id(), rect.size()))
            .corner_radius(cr)
            .paint_at(ui, rect);
        p.rect_stroke(rect, cr, Stroke::new(1.0_f32, t.border), StrokeKind::Inside);
    } else {
        let bg = if t.is_dark() {
            with_alpha(blend_over(Color32::from_rgb(20, 17, 36), accent, 0.22), 220)
        } else {
            blend_over(Color32::WHITE, accent, 0.14)
        };
        let fg = if t.is_dark() {
            blend_over(accent, Color32::WHITE, 0.35)
        } else {
            blend_over(accent, Color32::from_rgb(17, 12, 36), 0.30)
        };
        p.rect(rect, cr, bg, Stroke::new(1.0_f32, blend_over(bg, fg, 0.30)), StrokeKind::Inside);
        let initials: String = fallback_name
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .take(2)
            .filter_map(|w| w.chars().next())
            .map(|c| c.to_ascii_uppercase())
            .collect();
        let mono = if initials.is_empty() { "M".to_owned() } else { initials };
        p.text(
            rect.center(),
            Align2::CENTER_CENTER,
            mono,
            crate::theme::heading_font(14.0),
            fg,
        );
    }
}

/// Horizon 56×56px Big Square Glass Icon Button (Home hero action bar: Mods, Folder, Settings).
pub fn glass_big_icon_button(
    ui: &mut Ui,
    springs: &mut SpringBank,
    id_salt: impl std::hash::Hash,
    icon: RailIcon,
    tooltip: &str,
) -> egui::Response {
    let id = ui.make_persistent_id(("big_icon_btn", id_salt));
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(56.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let hovered = resp.hovered();
    let pressed = resp.is_pointer_button_down_on();
    let hover_t = springs.animate(ui.ctx(), id.with("h"), if hovered { 1.0 } else { 0.0 }, 1.0, 0.14);
    let t = crate::theme::active();

    let fill = if pressed {
        t.control_pressed
    } else if t.is_glass() {
        if t.is_dark() {
            lerp_color(Color32::from_rgba_unmultiplied(24, 20, 44, 152), Color32::from_rgba_unmultiplied(44, 38, 72, 180), hover_t)
        } else {
            lerp_color(Color32::from_rgba_unmultiplied(255, 255, 255, 198), Color32::from_rgba_unmultiplied(255, 255, 255, 236), hover_t)
        }
    } else {
        lerp_color(t.control_bg, t.control_hover, hover_t)
    };
    let border = lerp_color(t.border, t.border_hover, hover_t);
    let icon_col = lerp_color(t.ink_strong, t.ink_primary, hover_t);

    let p = ui.painter();
    crate::backdrop::paint_frosted_rect(p, rect, t.r_large as f32, fill, border, false);
    if resp.has_focus() {
        p.rect_stroke(
            rect.expand(2.0),
            CornerRadius::same(t.r_large.saturating_add(2)),
            Stroke::new(2.0_f32, t.accent_soft),
            StrokeKind::Outside,
        );
    }
    paint_rail_icon(p, rect.center(), icon, icon_col);
    resp.on_hover_text(tooltip)
}

/// Interactive dashboard summary tile with tactile spring press, border brighten & subtle chevron.
#[allow(clippy::too_many_arguments)]
pub fn quick_stat_tile(
    ui: &mut Ui,
    springs: &mut SpringBank,
    id_salt: impl std::hash::Hash,
    width: f32,
    dot_color: Color32,
    caption: &str,
    value: &str,
    hint: &str,
) -> egui::Response {
    let id = ui.make_persistent_id(("stat_tile", id_salt));
    let desired = Vec2::new(width.max(120.0), 66.0);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let hovered = resp.hovered();
    let pressed = resp.is_pointer_button_down_on();
    let hover_t = springs.animate(ui.ctx(), id.with("h"), if hovered { 1.0 } else { 0.0 }, 1.0, 0.14);
    let press_t = springs.animate(
        ui.ctx(),
        id.with("p"),
        if pressed { 1.0 } else { 0.0 },
        if pressed { 1.0 } else { 0.90 },
        if pressed { 0.07 } else { 0.15 },
    );

    let th = crate::theme::active();
    let scale = 1.0 - 0.02 * press_t;
    let draw = Rect::from_center_size(rect.center(), rect.size() * scale);
    let fill = if th.is_glass() {
        if th.is_dark() {
            lerp_color(th.surface_bg, Color32::from_rgba_unmultiplied(36, 31, 62, 175), hover_t)
        } else {
            lerp_color(th.surface_bg, Color32::from_rgba_unmultiplied(255, 255, 255, 234), hover_t)
        }
    } else {
        lerp_color(th.surface_bg, th.surface_hover, hover_t)
    };
    let border = lerp_color(th.border, blend_over(th.border, dot_color, 0.50), hover_t);

    let p = ui.painter();
    crate::backdrop::paint_frosted_rect(p, draw, th.r_row as f32, fill, border, true);
    if resp.has_focus() {
        p.rect_stroke(
            draw.expand(1.5),
            th.row_radius(),
            Stroke::new(1.5_f32, th.accent),
            StrokeKind::Outside,
        );
    }

    // Top row: colored status dot + uppercase caption + subtle right chevron
    let top_y = draw.top() + 16.0;
    p.circle_filled(Pos2::new(draw.left() + 15.0, top_y), 3.4, dot_color);
    p.text(
        Pos2::new(draw.left() + 25.0, top_y),
        Align2::LEFT_CENTER,
        caption.to_ascii_uppercase(),
        FontId::monospace(9.8),
        th.ink_tertiary,
    );
    let chev_x = draw.right() - 14.0 + 2.0 * hover_t;
    paint_chevron(
        p,
        Pos2::new(chev_x, top_y),
        4.2,
        0.0,
        lerp_color(th.ink_tertiary, th.ink_secondary, hover_t),
    );

    // Middle: bold value + hint (ellipsized cleanly so text never cuts mid-letter)
    let text_max_w = (draw.width() - 26.0).max(40.0);
    let val_font = FontId::proportional(13.5);
    let hint_font = FontId::proportional(10.8);
    let val_fit = ellipsize_to_width(ui, value, &val_font, text_max_w);
    let hint_fit = ellipsize_to_width(ui, hint, &hint_font, text_max_w);
    p.text(
        Pos2::new(draw.left() + 13.0, draw.top() + 34.0),
        Align2::LEFT_CENTER,
        val_fit,
        val_font,
        th.ink_primary,
    );
    p.text(
        Pos2::new(draw.left() + 13.0, draw.top() + 51.0),
        Align2::LEFT_CENTER,
        hint_fit,
        hint_font,
        lerp_color(th.ink_tertiary, th.ink_secondary, hover_t),
    );

    resp
}

/// Friendly collapsible section header with spring-rotated chevron and optional status pill.
pub fn collapsible_section_header(
    ui: &mut Ui,
    springs: &mut SpringBank,
    id_salt: impl std::hash::Hash,
    title: &str,
    badge_text: &str,
    badge_color: Color32,
    expanded: &mut bool,
) -> bool {
    let id = ui.make_persistent_id(("coll_hdr", id_salt));
    let total_w = ui.available_width().max(160.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(total_w, 30.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let toggled = resp.clicked();
    if toggled {
        *expanded = !*expanded;
    }
    let hover_t = springs.animate(ui.ctx(), id.with("h"), if resp.hovered() { 1.0 } else { 0.0 }, 1.0, 0.14);
    let rot_t = springs.animate(ui.ctx(), id.with("rot"), if *expanded { 1.0 } else { 0.0 }, 1.0, 0.18);

    let th = crate::theme::active();
    let p = ui.painter();
    if hover_t > 0.01 {
        p.rect_filled(
            rect,
            th.control_radius(),
            with_alpha(th.surface_hover, (th.surface_hover.a() as f32 * hover_t * 1.4).min(255.0) as u8),
        );
    }

    paint_chevron(
        p,
        Pos2::new(rect.left() + 10.0, rect.center().y),
        4.6,
        rot_t,
        lerp_color(th.ink_tertiary, th.ink_primary, hover_t.max(rot_t * 0.5)),
    );
    p.text(
        Pos2::new(rect.left() + 22.0, rect.center().y),
        Align2::LEFT_CENTER,
        title.to_ascii_uppercase(),
        FontId::monospace(10.2),
        lerp_color(th.ink_secondary, th.ink_primary, hover_t),
    );

    // Right status pill + subtle hint ("Show" / "Hide")
    let hint = if *expanded { "Hide" } else { "Show" };
    let hint_pos = Pos2::new(rect.right() - 8.0, rect.center().y);
    p.text(
        hint_pos,
        Align2::RIGHT_CENTER,
        hint,
        FontId::proportional(11.0),
        lerp_color(th.ink_tertiary, th.ink_secondary, hover_t),
    );

    if !badge_text.is_empty() {
        let font = FontId::monospace(9.8);
        let tw = ui.fonts(|f| f.layout_no_wrap(badge_text.to_owned(), font.clone(), Color32::WHITE).size().x);
        let pill_w = tw + 18.0;
        let pill_r = Rect::from_min_size(
            Pos2::new(rect.right() - 44.0 - pill_w, rect.center().y - 11.0),
            Vec2::new(pill_w, 22.0),
        );
        let (fg, bg) = if th.is_dark() {
            (
                blend_over(badge_color, Color32::WHITE, 0.25),
                with_alpha(blend_over(Color32::from_rgb(14, 12, 26), badge_color, 0.28), 230),
            )
        } else {
            (
                blend_over(badge_color, Color32::from_rgb(17, 12, 36), 0.35),
                blend_over(Color32::WHITE, badge_color, 0.18),
            )
        };
        p.rect(
            pill_r,
            th.pill_radius(),
            bg,
            Stroke::new(1.0_f32, blend_over(bg, fg, 0.32)),
            StrokeKind::Inside,
        );
        p.text(pill_r.center(), Align2::CENTER_CENTER, badge_text, font, fg);
    }

    toggled
}

/// Renders a floating bottom-right spring-animated toast pill (scales from 0.95 -> 1.0, auto-dismisses).
pub fn show_floating_toast(
    ctx: &egui::Context,
    springs: &mut SpringBank,
    toast: &mut Option<ToastState>,
    bottom_offset: f32,
) {
    let active = toast.as_ref().is_some_and(|t| !t.is_expired());
    let anim = springs.animate(ctx, Id::new("floating_toast_t"), if active { 1.0 } else { 0.0 }, 0.92, 0.20);
    if !active && anim < 0.02 {
        *toast = None;
        return;
    }
    let Some(t) = toast.as_ref() else {
        return;
    };
    if active {
        // Wake gently once around expiry so the toast dismisses cleanly without spinning at 60fps
        let rem = (t.duration_secs - t.created_at.elapsed().as_secs_f32()).max(0.05);
        ctx.request_repaint_after(std::time::Duration::from_secs_f32(rem.min(0.25)));
    }

    let screen = ctx.screen_rect();
    let slide_y = (1.0 - anim) * 10.0;
    let alpha = (anim.clamp(0.0, 1.0) * 255.0).round() as u8;
    let font = FontId::proportional(12.2);
    let text_w = ctx.fonts(|f| f.layout_no_wrap(t.message.clone(), font.clone(), Color32::WHITE).size().x);
    let base_w = (text_w + 42.0).clamp(140.0, (screen.width() - 36.0).max(160.0));
    let base_h = 34.0_f32;
    let scale = 0.95 + 0.05 * anim.clamp(0.0, 1.0);
    let size = Vec2::new(base_w * scale, base_h * scale);
    let anchor = Pos2::new(screen.right() - 18.0 - size.x * 0.5, screen.bottom() - bottom_offset - 16.0 - size.y * 0.5 + slide_y);
    let rect = Rect::from_center_size(anchor, size);

    let mut dismissed = false;
    egui::Area::new(Id::new("floating_toast_area"))
        .order(egui::Order::Foreground)
        .fixed_pos(rect.min)
        .interactable(true)
        .show(ctx, |ui| {
            let (_, resp) = ui.allocate_exact_size(rect.size(), Sense::click());
            if resp.hovered() {
                ctx.set_cursor_icon(CursorIcon::PointingHand);
            }
            if resp.clicked() {
                dismissed = true;
            }
            let th = crate::theme::active();
            let bg = with_alpha(blend_over(th.panel_bg, t.accent, 0.14), alpha);
            let border = with_alpha(blend_over(th.border, t.accent, 0.48), alpha);
            let r = if th.is_glass() { CornerRadius::same(17) } else { th.control_radius() };
            let p = ui.painter();
            p.rect_filled(
                rect.translate(Vec2::new(0.0, 3.0)),
                r,
                Color32::from_black_alpha((alpha as f32 * 0.30) as u8),
            );
            p.rect(
                rect,
                r,
                bg,
                Stroke::new(1.0_f32, border),
                StrokeKind::Inside,
            );
            p.circle_filled(
                Pos2::new(rect.left() + 15.0, rect.center().y),
                3.8,
                with_alpha(t.accent, alpha),
            );
            let clip = Rect::from_min_max(
                Pos2::new(rect.left() + 24.0, rect.top()),
                Pos2::new(rect.right() - 12.0, rect.bottom()),
            );
            p.with_clip_rect(clip).text(
                Pos2::new(rect.left() + 26.0, rect.center().y),
                Align2::LEFT_CENTER,
                &t.message,
                font,
                with_alpha(th.ink_primary, alpha),
            );

            // Subtle shrinking progress underline
            let frac = t.remaining_frac();
            if frac > 0.02 && active {
                let bar_w = (rect.width() - 28.0) * frac;
                let bar = Rect::from_min_size(
                    Pos2::new(rect.left() + 14.0, rect.bottom() - 2.5),
                    Vec2::new(bar_w, 1.5),
                );
                p.rect_filled(bar, CornerRadius::same(1), with_alpha(t.accent, (alpha as f32 * 0.65) as u8));
            }
        });
    if dismissed {
        *toast = None;
        ctx.request_repaint();
    }
}

/// Sidebar navigation button supporting both expanded labeled mode (`width >= 100`)
/// and compact icon-only mode (`width < 100`), with spring hover, press squash & live badges.
#[allow(clippy::too_many_arguments)]
pub fn paint_sidebar_item(
    ui: &mut Ui,
    springs: &mut SpringBank,
    rect: Rect,
    id: Id,
    icon: RailIcon,
    label: &str,
    tooltip: &str,
    active_mix: f32,
    expanded: bool,
    badge_count: Option<usize>,
    status_dot_col: Option<Color32>,
) -> egui::Response {
    let resp = ui.interact(rect, id, Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let hovered = resp.hovered();
    let pressed = resp.is_pointer_button_down_on();
    let hover_t = springs.animate(ui.ctx(), id.with("h"), if hovered { 1.0 } else { 0.0 }, 1.0, 0.13);
    let press_t = springs.animate(
        ui.ctx(),
        id.with("p"),
        if pressed { 1.0 } else { 0.0 },
        if pressed { 1.0 } else { 0.90 },
        if pressed { 0.07 } else { 0.15 },
    );

    let th = crate::theme::active();
    let p = ui.painter();
    let draw = Rect::from_center_size(rect.center(), rect.size() * (1.0 - 0.028 * press_t));
    if hover_t > 0.01 && active_mix < 0.85 {
        p.rect_filled(
            draw,
            th.control_radius(),
            with_alpha(th.surface_hover, (th.surface_hover.a() as f32 * (1.0 - active_mix) * hover_t * 1.4).min(255.0) as u8),
        );
    }
    if resp.has_focus() {
        p.rect_stroke(
            draw,
            th.control_radius(),
            Stroke::new(1.5_f32, th.accent),
            StrokeKind::Inside,
        );
    }

    let icon_col = lerp_color(
        lerp_color(th.ink_secondary, th.ink_primary, hover_t * 0.7),
        th.accent_soft,
        active_mix,
    );
    let text_col = lerp_color(
        lerp_color(th.ink_secondary, th.ink_primary, hover_t * 0.85),
        th.ink_primary,
        active_mix,
    );

    if expanded {
        let icon_center = Pos2::new(draw.left() + 20.0 + hover_t * 1.2, draw.center().y);
        paint_rail_icon(p, icon_center, icon, icon_col);
        p.text(
            Pos2::new(draw.left() + 38.0 + hover_t * 1.2, draw.center().y),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(12.8),
            text_col,
        );
        if let Some(dot) = status_dot_col {
            p.circle_filled(Pos2::new(draw.right() - 12.0, draw.center().y), 3.4, dot);
        } else if let Some(n) = badge_count
            && n > 0
        {
            let txt = n.to_string();
            let font = FontId::proportional(10.0);
            let tw = ui.fonts(|f| f.layout_no_wrap(txt.clone(), font.clone(), Color32::WHITE).size().x);
            let pw = (tw + 10.0).max(18.0);
            let pr = Rect::from_min_size(
                Pos2::new(draw.right() - pw - 8.0, draw.center().y - 8.5),
                Vec2::new(pw, 17.0),
            );
            let bg = if active_mix > 0.5 {
                with_alpha(th.accent, 42)
            } else {
                th.pill_bg
            };
            p.rect_filled(pr, CornerRadius::same(9), bg);
            p.text(
                pr.center(),
                Align2::CENTER_CENTER,
                txt,
                font,
                if active_mix > 0.5 { th.accent_soft } else { th.ink_secondary },
            );
        }
        resp
    } else {
        paint_rail_icon(p, draw.center(), icon, icon_col);
        if let Some(dot) = status_dot_col {
            p.circle_filled(Pos2::new(draw.right() - 7.0, draw.top() + 7.0), 3.0, dot);
        } else if badge_count.is_some_and(|n| n > 0) {
            p.circle_filled(
                Pos2::new(draw.right() - 7.0, draw.top() + 7.0),
                2.5,
                blend_over(CHROME, ACCENT, 0.85),
            );
        }
        resp.on_hover_text(tooltip)
    }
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

    let t = springs.animate(ui.ctx(), id.with("pos"), if *on { 1.0 } else { 0.0 }, 0.88, 0.18);
    let pressed = response.is_pointer_button_down_on();
    let press = springs.animate(
        ui.ctx(),
        id.with("press"),
        if pressed { 1.0 } else { 0.0 },
        1.0,
        if pressed { 0.08 } else { 0.14 },
    );

    let th = crate::theme::active();
    let track_off = if th.is_dark() {
        Color32::from_rgba_unmultiplied(255, 255, 255, 44)
    } else {
        Color32::from_rgb(176, 184, 210)
    };
    let track_bg = lerp_color(track_off, th.accent, t);
    let r = if th.is_glass() { CornerRadius::same(11) } else { th.control_radius() };
    let painter = ui.painter();
    painter.rect_filled(rect, r, track_bg);
    if response.has_focus() {
        painter.rect_stroke(
            rect.expand(2.0),
            r,
            Stroke::new(1.5_f32, th.accent),
            StrokeKind::Outside,
        );
    }

    let knob_h = rect.height() - 4.0;
    let knob_w = knob_h + 3.5 * press;
    let travel = (rect.width() - 4.0 - knob_w).max(0.0);
    let left = rect.left() + 2.0 + travel * t.clamp(0.0, 1.0);
    let knob_rect = Rect::from_min_size(Pos2::new(left, rect.top() + 2.0), Vec2::new(knob_w, knob_h));

    painter.rect_filled(
        knob_rect.translate(Vec2::new(0.0, 1.0)),
        CornerRadius::same((knob_h * 0.5) as u8),
        Color32::from_black_alpha(55),
    );
    painter.rect_filled(
        knob_rect,
        CornerRadius::same((knob_h * 0.5) as u8),
        Color32::WHITE,
    );

    changed
}

/// Critically-damped iOS Segmented Control (`damping 1.0, response 0.18` — crisp, zero wobble).
pub fn ios_segmented<T: Copy + PartialEq>(
    ui: &mut Ui,
    springs: &mut SpringBank,
    id_salt: impl std::hash::Hash,
    selected: &mut T,
    options: &[(T, &str)],
    seg_w: f32,
) -> bool {
    if options.is_empty() {
        return false;
    }
    let id = ui.make_persistent_id(id_salt);
    let active_idx = options.iter().position(|(v, _)| v == selected).unwrap_or(0);
    let h = 30.0_f32;
    let font = FontId::proportional(12.0);
    // Auto-measure every label so no segmented tab can EVER cut off text!
    let max_label_w = options
        .iter()
        .map(|(_, lbl)| {
            ui.fonts(|f| f.layout_no_wrap((*lbl).to_owned(), font.clone(), Color32::WHITE).size().x)
        })
        .fold(0.0_f32, f32::max);
    let eff_seg_w = seg_w.max((max_label_w + 22.0).ceil());
    let total_w = eff_seg_w * options.len() as f32 + 4.0;

    let th = crate::theme::active();
    let (outer, _) = ui.allocate_exact_size(Vec2::new(total_w, h), Sense::hover());
    let painter = ui.painter();
    let outer_r = if th.is_glass() { th.large_radius() } else { th.control_radius() };
    let track_bg = if th.is_dark() {
        th.input_bg
    } else {
        Color32::from_rgb(225, 229, 242)
    };
    painter.rect(
        outer,
        outer_r,
        track_bg,
        Stroke::new(1.0_f32, th.border),
        StrokeKind::Inside,
    );

    let thumb_idx = springs.animate(ui.ctx(), id.with("seg"), active_idx as f32, 1.0, 0.16);
    let thumb_rect = Rect::from_min_size(
        Pos2::new(outer.left() + 2.0 + thumb_idx * eff_seg_w, outer.top() + 2.0),
        Vec2::new(eff_seg_w, h - 4.0),
    );
    let thumb_r = if th.is_glass() { th.control_radius() } else { CornerRadius::same(2) };
    let (thumb_bg, thumb_border) = if th.is_dark() {
        (
            Color32::from_rgba_unmultiplied(107, 75, 255, 96),
            with_alpha(th.accent_soft, 120),
        )
    } else {
        (Color32::WHITE, Color32::from_rgb(184, 190, 216))
    };
    painter.rect(
        thumb_rect,
        thumb_r,
        thumb_bg,
        Stroke::new(1.0_f32, thumb_border),
        StrokeKind::Inside,
    );

    let mut changed = false;
    for (idx, (val, label)) in options.iter().enumerate() {
        let seg_rect = Rect::from_min_size(
            Pos2::new(outer.left() + 2.0 + idx as f32 * eff_seg_w, outer.top() + 2.0),
            Vec2::new(eff_seg_w, h - 4.0),
        );
        let resp = ui.interact(seg_rect, id.with(idx), Sense::click());
        if resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if resp.clicked() && *selected != *val {
            *selected = *val;
            changed = true;
        }
        if resp.has_focus() {
            painter.rect_stroke(
                seg_rect.shrink(0.5),
                thumb_r,
                Stroke::new(2.0_f32, th.accent_soft),
                StrokeKind::Inside,
            );
        }
        let dist = (thumb_idx - idx as f32).abs().clamp(0.0, 1.0);
        let active_col = if th.is_dark() { th.ink_primary } else { th.accent };
        let col = lerp_color(active_col, th.ink_secondary, dist);
        painter.text(seg_rect.center(), Align2::CENTER_CENTER, *label, font.clone(), col);
    }
    changed
}

/// Smooth spring progress bar (opaque valid colors, zero overbright white artifacts).
pub fn ios_progress_bar(ui: &mut Ui, springs: &mut SpringBank, target: f32, busy: bool, width: f32) {
    let id = ui.make_persistent_id("ios_progress_bar");
    let smooth = springs
        .animate(ui.ctx(), id, target.clamp(0.0, 1.0), 1.0, 0.22)
        .clamp(0.0, 1.0);
    let th = crate::theme::active();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width.max(60.0), 4.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(2), th.pill_bg);

    let fill_w = rect.width() * smooth;
    if fill_w > 1.0 {
        let fill_rect = Rect::from_min_size(rect.min, Vec2::new(fill_w, rect.height()));
        let base_col = if smooth >= 0.995 && !busy { th.live } else { th.accent };
        painter.rect_filled(fill_rect, CornerRadius::same(2), base_col);

        if busy {
            let t = (ui.input(|i| i.time) as f32 * 0.85) % 1.0;
            let sheen_w = (fill_w * 0.35).clamp(24.0, 84.0);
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
                    blend_over(base_col, Color32::WHITE, 0.35),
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
        let mut s = Spring::new(0.0, 1.0, 0.20);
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
        let mut s = Spring::new(0.0, 0.85, 0.25);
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
        let icon = horizon_window_icon().expect("assets/app_icon.png should decode");
        assert_eq!(icon.width, 256);
        assert_eq!(icon.height, 256);
        assert_eq!(icon.rgba.len(), 256 * 256 * 4);
    }

    #[test]
    fn palette_colors_have_valid_premultiplied_alpha() {
        for c in [
            CANVAS, CHROME, SURFACE, PILL_BG, CONTROL_BG, CONTROL_HOVER, INPUT_BG, HAIRLINE,
            CARD_STROKE, ACCENT, GREEN, AMBER, RED,
        ] {
            assert!(c.r() <= c.a() && c.g() <= c.a() && c.b() <= c.a());
        }
    }

    #[test]
    fn spring_bank_reset_sets_immediate_value() {
        let mut bank = SpringBank::default();
        let id = Id::new("test_tab_enter");
        assert_eq!(bank.current_or(id, 1.0), 1.0);
        bank.reset(id, 0.0);
        assert_eq!(bank.current_or(id, 1.0), 0.0);
    }

    #[test]
    fn toast_state_starts_unexpired_and_counts_down() {
        let toast = ToastState::new("Copied LAN IP", GREEN);
        assert!(!toast.is_expired());
        let rem = toast.remaining_frac();
        assert!(rem > 0.8 && rem <= 1.0);
    }
}
