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
    #[cfg(any(windows, target_os = "macos"))]
    {
        let mut fonts = FontDefinitions::default();
        #[cfg(windows)]
        let ui_candidates = [
            r"C:\Windows\Fonts\SegUIVar.ttf",
            r"C:\Windows\Fonts\segoeui.ttf",
        ];
        #[cfg(target_os = "macos")]
        let ui_candidates = [
            "/System/Library/Fonts/SFNS.ttf",
            "/System/Library/Fonts/SFCompact.ttf",
            "/System/Library/Fonts/Supplemental/Arial.ttf",
        ];
        if let Some(bytes) = ui_candidates.iter().find_map(|p| std::fs::read(p).ok()) {
            fonts
                .font_data
                .insert("native_ui".to_owned(), FontData::from_owned(bytes).into());
            if let Some(fam) = fonts.families.get_mut(&FontFamily::Proportional) {
                fam.insert(0, "native_ui".to_owned());
            }
        }
        #[cfg(windows)]
        let mono_candidates = [
            r"C:\Windows\Fonts\CascadiaMono.ttf",
            r"C:\Windows\Fonts\consola.ttf",
        ];
        #[cfg(target_os = "macos")]
        let mono_candidates = [
            "/System/Library/Fonts/SFNSMono.ttf",
            "/System/Library/Fonts/Supplemental/Andale Mono.ttf",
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
    style.spacing.button_padding = Vec2::new(10.0, 6.0);
    style.spacing.interact_size.y = 28.0;
    style.spacing.combo_height = 240.0;
    style.interaction.tooltip_delay = 0.22;
    style.animation_time = 0.12;

    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = CANVAS;
    visuals.panel_fill = CANVAS;
    visuals.extreme_bg_color = INPUT_BG;
    visuals.faint_bg_color = SURFACE;
    visuals.window_stroke = Stroke::new(1.0_f32, CARD_STROKE);
    visuals.popup_shadow = egui::epaint::Shadow {
        offset: [0, 8],
        blur: 20,
        spread: 0,
        color: Color32::from_black_alpha(130),
    };

    visuals.widgets.noninteractive.bg_fill = SURFACE;
    visuals.widgets.noninteractive.weak_bg_fill = SURFACE;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, HAIRLINE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(8);

    visuals.widgets.inactive.bg_fill = CONTROL_BG;
    visuals.widgets.inactive.weak_bg_fill = CONTROL_BG;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, CARD_STROKE);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(8);

    visuals.widgets.hovered.bg_fill = CONTROL_HOVER;
    visuals.widgets.hovered.weak_bg_fill = CONTROL_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(56, 76, 114));
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(8);

    visuals.widgets.active.bg_fill = CONTROL_HOVER;
    visuals.widgets.active.weak_bg_fill = CONTROL_HOVER;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.active.corner_radius = CornerRadius::same(8);

    visuals.selection.bg_fill = blend_over(INPUT_BG, ACCENT, 0.35);
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT);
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

    let is_close = matches!(kind, WinCtrl::Close);
    let bg_target = if is_close {
        Color32::from_rgb(212, 58, 62)
    } else {
        CONTROL_HOVER
    };
    if hover > 0.01 {
        let scale = 1.0 - 0.05 * press;
        let draw = Rect::from_center_size(rect.center(), rect.size() * scale);
        ui.painter().rect_filled(
            draw,
            CornerRadius::same(6),
            blend_over(CHROME, bg_target, hover),
        );
    }
    let fg = lerp_color(TEXT_SECONDARY, Color32::WHITE, hover);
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
            p.rect_filled(front, CornerRadius::same(1), blend_over(CHROME, bg_target, hover));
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

    let draw = Rect::from_center_size(rect.center(), rect.size() * (1.0 - 0.05 * press));
    let bg = lerp_color(CONTROL_BG, CONTROL_HOVER, hover);
    let border = lerp_color(Color32::from_rgb(42, 58, 92), Color32::from_rgb(76, 102, 152), hover);
    ui.painter().rect(
        draw,
        CornerRadius::same(14),
        bg,
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );

    let fg = if !enabled {
        TEXT_TERTIARY
    } else {
        lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, hover.max(1.0 - spin_t))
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
    egui::Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0_f32, CARD_STROKE))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(16, 14))
}

pub fn grouped_card() -> egui::Frame {
    egui::Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0_f32, CARD_STROKE))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(16, 8))
}

/// Renders a `surface_card()` that ALWAYS spans the full available width cleanly (never shrinks
/// to content width on rows that only contain short horizontal controls).
pub fn full_surface_card(ui: &mut Ui, add_contents: impl FnOnce(&mut Ui)) {
    let w = (ui.available_width() - 34.0).max(120.0);
    surface_card().show(ui, |ui| {
        ui.set_min_width(w);
        ui.set_max_width(w);
        add_contents(ui);
    });
}

/// Renders a `grouped_card()` that ALWAYS spans the full available width cleanly so stacked cards
/// align flush left-to-right on every tab and window size.
pub fn full_grouped_card(ui: &mut Ui, add_contents: impl FnOnce(&mut Ui)) {
    let w = (ui.available_width() - 34.0).max(120.0);
    grouped_card().show(ui, |ui| {
        ui.set_min_width(w);
        ui.set_max_width(w);
        add_contents(ui);
    });
}

/// Clean elevated hero card with subtle accent border for primary status & CTA.
pub fn full_hero_card(ui: &mut Ui, accent: Color32, add_contents: impl FnOnce(&mut Ui)) {
    let w = (ui.available_width() - 38.0).max(120.0);
    let fill = blend_over(SURFACE, accent, 0.06);
    let rim = blend_over(CARD_STROKE, accent, 0.28);
    egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, rim))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::symmetric(18, 16))
        .show(ui, |ui| {
            ui.set_min_width(w);
            ui.set_max_width(w);
            add_contents(ui);
        });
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
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter()
        .line_segment([rect.left_center(), rect.right_center()], Stroke::new(1.0_f32, HAIRLINE));
}

pub fn pill_chip(ui: &mut Ui, text: &str, fg: Color32, bg: Color32) {
    egui::Frame::new()
        .fill(bg)
        .stroke(Stroke::new(1.0_f32, blend_over(bg, fg, 0.22)))
        .corner_radius(CornerRadius::same(99))
        .inner_margin(Margin::symmetric(9, 2))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(10.5).strong().color(fg));
        });
}

pub fn pill_badge(ui: &mut Ui, text: &str, color: Color32) {
    pill_chip(ui, text, color, blend_over(SURFACE, color, 0.14));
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
            let bg_rect = self.row_rect.expand2(Vec2::new(8.0, 3.0));
            ui.painter().rect_filled(
                bg_rect,
                CornerRadius::same(8),
                blend_over(SURFACE, CONTROL_BG, 0.72 * h),
            );
        }
    }

    pub fn left(&self, ui: &mut Ui, f: impl FnOnce(&mut Ui, f32)) {
        let mut left_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(self.left_rect)
                .layout(Layout::left_to_right(Align::Center)),
        );
        left_ui.set_clip_rect(self.left_rect.intersect(ui.clip_rect()));
        f(&mut left_ui, self.left_rect.width());
    }

    pub fn right(&self, ui: &mut Ui, f: impl FnOnce(&mut Ui)) {
        if let Some(right_rect) = self.right_rect {
            let mut right_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(right_rect)
                    .layout(Layout::right_to_left(Align::Center)),
            );
            right_ui.set_clip_rect(right_rect.intersect(ui.clip_rect()));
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
        let height = 66.0_f32;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(total_w, height), Sense::hover());

        let left_rect = Rect::from_min_size(rect.min, Vec2::new(left_w, height));
        let mut left_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(left_rect)
                .layout(Layout::top_down(Align::LEFT)),
        );
        left_ui.spacing_mut().item_spacing.y = 4.0;
        left_ui.set_clip_rect(left_rect.intersect(ui.clip_rect()));
        left_ui.add(egui::Label::new(RichText::new(title).size(27.0).strong().color(TEXT_PRIMARY)).truncate());
        left_ui.add(egui::Label::new(RichText::new(subtitle).size(13.0).color(TEXT_SECONDARY)).truncate());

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
    /// Luminous full-pill primary CTA (top-right on every page)
    PrimaryPill,
    /// Raised action chip with subtle surface & crisp 1px chip border (Rebuild, Verify, Download, Browse)
    Chip,
    /// Quieter outlined chip for secondary row actions (Open, Copy IP)
    ChipSoft,
    /// Destructive action chip (Cancel)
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
    let is_pill = matches!(tone, ButtonTone::PrimaryPill | ButtonTone::Chip | ButtonTone::ChipSoft | ButtonTone::Danger);
    let font_size = if matches!(tone, ButtonTone::PrimaryPill) {
        13.5
    } else {
        11.8
    };
    let font = FontId::proportional(font_size);

    let text_width = ui.fonts(|f| {
        f.layout_no_wrap(label.to_owned(), font.clone(), Color32::WHITE)
            .size()
            .x
    });
    let pad = if matches!(tone, ButtonTone::PrimaryPill) { 24.0 } else { 14.0 };
    // Respect exact `size.x` so sibling buttons stay uniform; only grow minimally if text is longer.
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

    // Asymmetric timing: snappy instant press-down (70ms), smooth spring release (150ms)
    let press_t = springs.animate(
        ui.ctx(),
        id.with("press"),
        if pressed { 1.0 } else { 0.0 },
        if pressed { 1.0 } else { 0.90 },
        if pressed { 0.07 } else { 0.15 },
    );
    let hover_t = springs.animate(ui.ctx(), id.with("hover"), if hovered { 1.0 } else { 0.0 }, 1.0, 0.14);

    let scale = 1.0 - 0.032 * press_t;
    let draw_rect = Rect::from_center_size(rect.center(), rect.size() * scale);
    let radius = if is_pill {
        (draw_rect.height() * 0.5).round() as u8
    } else {
        8
    };

    let (base_bg, hover_bg, base_border, hover_border, text_col) = match tone {
        ButtonTone::PrimaryPill => (
            ACCENT,
            ACCENT_HOVER,
            ACCENT_HOVER,
            Color32::from_rgb(205, 196, 255),
            ON_ACCENT,
        ),
        ButtonTone::Chip => (
            CONTROL_BG,
            CONTROL_HOVER,
            Color32::from_rgb(42, 58, 92),
            Color32::from_rgb(70, 94, 142),
            TEXT_PRIMARY,
        ),
        ButtonTone::ChipSoft => (
            Color32::from_rgb(20, 30, 51),
            CONTROL_BG,
            Color32::from_rgb(34, 48, 76),
            Color32::from_rgb(56, 76, 116),
            TEXT_SECONDARY,
        ),
        ButtonTone::Danger => (
            RED,
            Color32::from_rgb(252, 138, 138),
            RED,
            Color32::from_rgb(255, 170, 170),
            Color32::from_rgb(28, 8, 8),
        ),
    };

    let fill = if !enabled {
        blend_over(SURFACE, CONTROL_BG, 0.35)
    } else {
        let c = lerp_color(base_bg, hover_bg, hover_t);
        lerp_color(c, Color32::BLACK, press_t * 0.08)
    };
    let border = if !enabled {
        HAIRLINE
    } else {
        lerp_color(base_border, hover_border, hover_t)
    };
    let fg = if !enabled {
        TEXT_TERTIARY
    } else if matches!(tone, ButtonTone::ChipSoft) {
        lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, hover_t)
    } else {
        text_col
    };

    let painter = ui.painter();
    if enabled && matches!(tone, ButtonTone::PrimaryPill) && hover_t > 0.02 {
        let glow_rect = draw_rect.expand(2.5 * hover_t);
        painter.rect_filled(
            glow_rect,
            CornerRadius::same(radius.saturating_add(3)),
            blend_over(CANVAS, ACCENT, 0.22 * hover_t),
        );
    }
    painter.rect(
        draw_rect,
        CornerRadius::same(radius),
        fill,
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );
    painter.text(draw_rect.center(), Align2::CENTER_CENTER, label, font, fg);
    response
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

    let scale = 1.0 - 0.02 * press_t;
    let draw = Rect::from_center_size(rect.center(), rect.size() * scale);
    let fill = lerp_color(SURFACE, CONTROL_BG, hover_t * 0.65);
    let border = lerp_color(CARD_STROKE, blend_over(CARD_STROKE, dot_color, 0.45), hover_t);

    let p = ui.painter();
    p.rect(
        draw,
        CornerRadius::same(11),
        fill,
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );

    // Top row: colored status dot + uppercase caption + subtle right chevron
    let top_y = draw.top() + 16.0;
    p.circle_filled(Pos2::new(draw.left() + 15.0, top_y), 3.4, dot_color);
    p.text(
        Pos2::new(draw.left() + 25.0, top_y),
        Align2::LEFT_CENTER,
        caption.to_ascii_uppercase(),
        FontId::proportional(10.0),
        TEXT_TERTIARY,
    );
    let chev_x = draw.right() - 14.0 + 2.0 * hover_t;
    paint_chevron(
        p,
        Pos2::new(chev_x, top_y),
        4.2,
        0.0,
        lerp_color(TEXT_TERTIARY, TEXT_SECONDARY, hover_t),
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
        TEXT_PRIMARY,
    );
    p.text(
        Pos2::new(draw.left() + 13.0, draw.top() + 51.0),
        Align2::LEFT_CENTER,
        hint_fit,
        hint_font,
        lerp_color(TEXT_TERTIARY, TEXT_SECONDARY, hover_t),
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

    let p = ui.painter();
    if hover_t > 0.01 {
        p.rect_filled(
            rect,
            CornerRadius::same(8),
            blend_over(CANVAS, SURFACE, 0.85 * hover_t),
        );
    }

    paint_chevron(
        p,
        Pos2::new(rect.left() + 10.0, rect.center().y),
        4.6,
        rot_t,
        lerp_color(TEXT_TERTIARY, TEXT_PRIMARY, hover_t.max(rot_t * 0.5)),
    );
    p.text(
        Pos2::new(rect.left() + 22.0, rect.center().y),
        Align2::LEFT_CENTER,
        title.to_ascii_uppercase(),
        FontId::proportional(10.8),
        lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, hover_t),
    );

    // Right status pill + subtle hint ("Show" / "Hide")
    let hint = if *expanded { "Hide" } else { "Show" };
    let hint_pos = Pos2::new(rect.right() - 8.0, rect.center().y);
    p.text(
        hint_pos,
        Align2::RIGHT_CENTER,
        hint,
        FontId::proportional(11.0),
        lerp_color(TEXT_TERTIARY, TEXT_SECONDARY, hover_t),
    );

    if !badge_text.is_empty() {
        let font = FontId::proportional(10.0);
        let tw = ui.fonts(|f| f.layout_no_wrap(badge_text.to_owned(), font.clone(), Color32::WHITE).size().x);
        let pill_w = tw + 16.0;
        let pill_r = Rect::from_min_size(
            Pos2::new(rect.right() - 44.0 - pill_w, rect.center().y - 9.0),
            Vec2::new(pill_w, 18.0),
        );
        let bg = blend_over(CANVAS, badge_color, 0.16);
        p.rect(
            pill_r,
            CornerRadius::same(99),
            bg,
            Stroke::new(1.0_f32, blend_over(bg, badge_color, 0.25)),
            StrokeKind::Inside,
        );
        p.text(pill_r.center(), Align2::CENTER_CENTER, badge_text, font, badge_color);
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
            let bg = with_alpha(blend_over(SURFACE, t.accent, 0.12), alpha);
            let border = with_alpha(blend_over(CARD_STROKE, t.accent, 0.48), alpha);
            let p = ui.painter();
            p.rect_filled(
                rect.translate(Vec2::new(0.0, 3.0)),
                CornerRadius::same(17),
                Color32::from_black_alpha((alpha as f32 * 0.35) as u8),
            );
            p.rect(
                rect,
                CornerRadius::same(17),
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
                with_alpha(TEXT_PRIMARY, alpha),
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

    let p = ui.painter();
    let draw = Rect::from_center_size(rect.center(), rect.size() * (1.0 - 0.028 * press_t));
    if hover_t > 0.01 && active_mix < 0.85 {
        p.rect_filled(
            draw,
            CornerRadius::same(10),
            blend_over(CHROME, CONTROL_BG, (1.0 - active_mix) * hover_t * 0.9),
        );
    }

    let icon_col = lerp_color(
        lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, hover_t * 0.7),
        ACCENT,
        active_mix,
    );
    let text_col = lerp_color(
        lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, hover_t * 0.85),
        TEXT_PRIMARY,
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
                blend_over(CHROME, ACCENT, 0.28)
            } else {
                PILL_BG
            };
            p.rect_filled(pr, CornerRadius::same(9), bg);
            p.text(
                pr.center(),
                Align2::CENTER_CENTER,
                txt,
                font,
                if active_mix > 0.5 { ACCENT_HOVER } else { TEXT_SECONDARY },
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

    let track_bg = lerp_color(Color32::from_rgb(38, 49, 74), ACCENT, t);
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(11), track_bg);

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
    let h = 28.0_f32;
    let total_w = seg_w * options.len() as f32 + 4.0;

    let (outer, _) = ui.allocate_exact_size(Vec2::new(total_w, h), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(outer, CornerRadius::same(8), INPUT_BG);

    let thumb_idx = springs.animate(ui.ctx(), id.with("seg"), active_idx as f32, 1.0, 0.18);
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
        let col = lerp_color(TEXT_PRIMARY, TEXT_SECONDARY, dist);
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
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width.max(60.0), 4.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(2), PILL_BG);

    let fill_w = rect.width() * smooth;
    if fill_w > 1.0 {
        let fill_rect = Rect::from_min_size(rect.min, Vec2::new(fill_w, rect.height()));
        let base_col = if smooth >= 0.995 && !busy { GREEN } else { ACCENT };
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
