//! iOS/macOS-inspired spring physics, typography loader, and tactile custom widgets for `egui`.
//!
//! Uses Apple's WWDC 2018 `(damping_ratio, response)` spring parameterization so every motion
//! starts from its live presentation value, preserves velocity when interrupted mid-flight, and
//! stops requesting repaints the moment it settles (zero idle CPU).

use std::collections::HashMap;
use std::f32::consts::TAU;

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Id, Margin,
    Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, Vec2,
};

// ── Refined Apple-inspired Dark Palette ─────────────────────────────────────
pub const CANVAS: Color32 = Color32::from_rgb(12, 13, 18); // Deep obsidian canvas
pub const SIDEBAR_BG: Color32 = Color32::from_rgb(17, 19, 25); // Elevated structural chrome
pub const SURFACE: Color32 = Color32::from_rgb(24, 27, 35); // Grouped card surface
pub const SURFACE_ALT: Color32 = Color32::from_rgb(31, 35, 46); // Interactive control fill
pub const SURFACE_HOVER: Color32 = Color32::from_rgb(40, 45, 59); // Control hover fill
pub const HAIRLINE: Color32 = Color32::from_rgba_premultiplied(255, 255, 255, 18); // Subtle 1px divider
pub const BORDER_SOFT: Color32 = Color32::from_rgba_premultiplied(255, 255, 255, 26); // Card border
pub const TOP_EDGE: Color32 = Color32::from_rgba_premultiplied(255, 255, 255, 36); // Light-catching top bevel

pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(243, 245, 249);
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(146, 155, 173);
pub const TEXT_TERTIARY: Color32 = Color32::from_rgb(100, 109, 128);

pub const ACCENT: Color32 = Color32::from_rgb(108, 124, 255); // Crisp indigo-blue
pub const ACCENT_HOVER: Color32 = Color32::from_rgb(125, 140, 255);
pub const GREEN: Color32 = Color32::from_rgb(48, 209, 88); // iOS Dark System Green
pub const GREEN_HOVER: Color32 = Color32::from_rgb(66, 222, 105);
pub const AMBER: Color32 = Color32::from_rgb(255, 159, 10); // iOS Dark System Orange
pub const RED: Color32 = Color32::from_rgb(255, 69, 58); // iOS Dark System Red

// ── Physics Spring Engine (Apple WWDC 2018 damping + response) ──────────────

#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub value: f32,
    pub velocity: f32,
    pub target: f32,
    /// `1.0` = critically damped (zero overshoot); `~0.8` = subtle physical settle.
    pub damping: f32,
    /// Approximate settle responsiveness in seconds (`0.18`–`0.38`).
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

    /// Advances the spring using 4 sub-steps for unconditional stability across 30–240 Hz displays.
    /// Returns `true` while still in motion (caller should `ctx.request_repaint()`).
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

/// Persistent per-widget spring registry stored on the app so animations are interruptible
/// and never lose velocity across frames.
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

/// Loads native Windows Segoe UI Variable / Segoe UI + Cascadia Mono / Consolas fonts when
/// available so typography feels genuinely native and optically crisp.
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
    style.interaction.tooltip_delay = 0.25;
    style.animation_time = 0.14;

    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = CANVAS;
    visuals.panel_fill = CANVAS;
    visuals.extreme_bg_color = Color32::from_rgb(14, 16, 22);
    visuals.faint_bg_color = Color32::from_rgb(20, 23, 30);
    visuals.popup_shadow = egui::epaint::Shadow {
        offset: [0, 8],
        blur: 20,
        spread: 0,
        color: Color32::from_black_alpha(120),
    };

    visuals.widgets.noninteractive.bg_fill = SURFACE;
    visuals.widgets.noninteractive.weak_bg_fill = SURFACE;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, HAIRLINE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(8);

    visuals.widgets.inactive.bg_fill = SURFACE_ALT;
    visuals.widgets.inactive.weak_bg_fill = SURFACE_ALT;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_SOFT);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(8);

    visuals.widgets.hovered.bg_fill = SURFACE_HOVER;
    visuals.widgets.hovered.weak_bg_fill = SURFACE_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, TOP_EDGE);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(8);

    visuals.widgets.active.bg_fill = ACCENT;
    visuals.widgets.active.weak_bg_fill = ACCENT;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT_HOVER);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.active.corner_radius = CornerRadius::same(8);

    visuals.selection.bg_fill = with_alpha(ACCENT, 85);
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT);
    style.visuals = visuals;
    ctx.set_style(style);
}

// ── Layout & Container Primitives ───────────────────────────────────────────

/// Compact iOS-style uppercase section caption (`ENVIRONMENT`, `DIRECTORIES`).
pub fn section_caption(ui: &mut Ui, title: &str) {
    ui.add_space(2.0);
    ui.label(
        RichText::new(title.to_ascii_uppercase())
            .size(10.5)
            .strong()
            .color(TEXT_TERTIARY),
    );
    ui.add_space(3.0);
}

/// Elevated Apple dark-mode card with subtle top-lit hairline border.
pub fn surface_card() -> egui::Frame {
    egui::Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0_f32, BORDER_SOFT))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(14, 12))
}

/// Compact grouped inset list card (zero extra padding between hairline-divided rows).
pub fn grouped_card() -> egui::Frame {
    egui::Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0_f32, BORDER_SOFT))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(14, 6))
}

/// Hairline 1px horizontal divider inside a grouped list.
pub fn hairline_divider(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter()
        .line_segment([rect.left_center(), rect.right_center()], Stroke::new(1.0_f32, HAIRLINE));
}

/// Compact tinted iOS-style pill badge.
pub fn pill_badge(ui: &mut Ui, text: &str, color: Color32) {
    egui::Frame::new()
        .fill(with_alpha(color, 34))
        .stroke(Stroke::new(1.0_f32, with_alpha(color, 90)))
        .corner_radius(CornerRadius::same(99))
        .inner_margin(Margin::symmetric(7, 2))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(10.5).strong().color(color));
        });
}

// ── Tactile Spring-Animated Interactive Controls ────────────────────────────

#[derive(Clone, Copy)]
pub enum ButtonTone {
    PrimaryGreen,
    Accent,
    Amber,
    Danger,
    Subtle,
}

/// Apple-style tactile button with instant pointer-down scale recess (`0.965`),
/// smooth spring hover/press color interpolation, and top light-catch edge.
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
    let font_size = if min_size.y >= 36.0 { 14.0 } else if min_size.y >= 30.0 { 12.5 } else { 11.5 };
    let font = FontId::proportional(font_size);

    let text_width = ui.fonts(|f| f.layout_no_wrap(label.to_owned(), font.clone(), Color32::WHITE).size().x);
    let desired = Vec2::new((text_width + 24.0).max(min_size.x), min_size.y);
    let (rect, response) = ui.allocate_exact_size(
        desired,
        if enabled { Sense::click() } else { Sense::hover() },
    );
    if enabled && response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    let pressed = enabled && response.is_pointer_button_down_on();
    let hovered = enabled && response.hovered();

    // Snappy press-down recess (response 0.12s) + smooth hover glow (response 0.18s)
    let press_t = springs.animate(ui.ctx(), id.with("press"), if pressed { 1.0 } else { 0.0 }, 0.95, 0.12);
    let hover_t = springs.animate(ui.ctx(), id.with("hover"), if hovered { 1.0 } else { 0.0 }, 1.0, 0.18);

    let scale = 1.0 - 0.035 * press_t;
    let draw_rect = Rect::from_center_size(rect.center(), rect.size() * scale);
    let radius = (draw_rect.height() * 0.28).clamp(6.0, 10.0);

    let (base_bg, hover_bg, text_col, border_col) = match tone {
        ButtonTone::PrimaryGreen => (
            GREEN,
            GREEN_HOVER,
            Color32::from_rgb(6, 22, 11),
            with_alpha(Color32::WHITE, 50),
        ),
        ButtonTone::Accent => (
            ACCENT,
            ACCENT_HOVER,
            Color32::WHITE,
            with_alpha(Color32::WHITE, 45),
        ),
        ButtonTone::Amber => (
            AMBER,
            Color32::from_rgb(255, 179, 54),
            Color32::from_rgb(26, 15, 2),
            with_alpha(Color32::WHITE, 45),
        ),
        ButtonTone::Danger => (
            RED,
            Color32::from_rgb(255, 92, 82),
            Color32::WHITE,
            with_alpha(Color32::WHITE, 36),
        ),
        ButtonTone::Subtle => (SURFACE_ALT, SURFACE_HOVER, TEXT_PRIMARY, BORDER_SOFT),
    };

    let fill = if !enabled {
        with_alpha(SURFACE_ALT, 130)
    } else {
        let c = lerp_color(base_bg, hover_bg, hover_t);
        lerp_color(c, Color32::BLACK, press_t * 0.12)
    };
    let fg = if !enabled { TEXT_TERTIARY } else { text_col };

    let painter = ui.painter();
    painter.rect(
        draw_rect,
        CornerRadius::same(radius.round() as u8),
        fill,
        Stroke::new(1.0_f32, if enabled { border_col } else { HAIRLINE }),
        StrokeKind::Inside,
    );

    // Subtle Apple top edge light reflection on filled buttons
    if enabled && !matches!(tone, ButtonTone::Subtle) {
        let inset = radius * 0.65;
        painter.line_segment(
            [
                Pos2::new(draw_rect.left() + inset, draw_rect.top() + 1.0),
                Pos2::new(draw_rect.right() - inset, draw_rect.top() + 1.0),
            ],
            Stroke::new(1.0_f32, with_alpha(Color32::WHITE, 55)),
        );
    }

    painter.text(draw_rect.center(), Align2::CENTER_CENTER, label, font, fg);
    response
}

/// Authentic iOS spring toggle switch (`UISwitch` style with thumb glide + subtle press stretch).
pub fn ios_toggle(ui: &mut Ui, springs: &mut SpringBank, id_salt: impl std::hash::Hash, on: &mut bool) -> bool {
    let id = ui.make_persistent_id(id_salt);
    let desired = Vec2::new(40.0, 22.0);
    let (rect, response) = ui.allocate_exact_size(desired, Sense::click());
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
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

    let track_bg = lerp_color(Color32::from_rgb(54, 59, 74), GREEN, t);
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(11),
        track_bg,
        Stroke::new(1.0_f32, with_alpha(Color32::WHITE, 22)),
        StrokeKind::Inside,
    );

    // Thumb stretches slightly horizontally while held down (just like iOS UISwitch)
    let knob_h = rect.height() - 4.0;
    let knob_w = knob_h + 4.5 * press;
    let travel = (rect.width() - 4.0 - knob_w).max(0.0);
    let left = rect.left() + 2.0 + travel * t.clamp(0.0, 1.0);
    let knob_rect = Rect::from_min_size(Pos2::new(left, rect.top() + 2.0), Vec2::new(knob_w, knob_h));

    // Soft drop shadow behind thumb
    painter.rect_filled(
        knob_rect.translate(Vec2::new(0.0, 1.0)),
        CornerRadius::same((knob_h * 0.5) as u8),
        Color32::from_black_alpha(65),
    );
    painter.rect_filled(
        knob_rect,
        CornerRadius::same((knob_h * 0.5) as u8),
        Color32::WHITE,
    );

    changed
}

/// iOS Segmented Control with a single spring-gliding thumb pill behind the selected option.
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
    painter.rect(
        outer,
        CornerRadius::same(8),
        Color32::from_rgb(16, 18, 25),
        Stroke::new(1.0_f32, BORDER_SOFT),
        StrokeKind::Inside,
    );

    let thumb_idx = springs.animate(ui.ctx(), id.with("seg"), active_idx as f32, 0.85, 0.24);
    let thumb_rect = Rect::from_min_size(
        Pos2::new(outer.left() + 2.0 + thumb_idx * seg_w, outer.top() + 2.0),
        Vec2::new(seg_w, h - 4.0),
    );
    painter.rect(
        thumb_rect,
        CornerRadius::same(6),
        SURFACE_HOVER,
        Stroke::new(1.0_f32, TOP_EDGE),
        StrokeKind::Inside,
    );

    let mut changed = false;
    let font = FontId::proportional(12.0);
    for (idx, (val, label)) in options.iter().enumerate() {
        let seg_rect = Rect::from_min_size(
            Pos2::new(outer.left() + 2.0 + idx as f32 * seg_w, outer.top() + 2.0),
            Vec2::new(seg_w, h - 4.0),
        );
        let resp = ui.interact(seg_rect, id.with(idx), Sense::click());
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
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

/// Spring-interpolated slim iOS progress bar with gentle moving sheen while `busy`.
pub fn ios_progress_bar(ui: &mut Ui, springs: &mut SpringBank, target: f32, busy: bool, width: f32) {
    let id = ui.make_persistent_id("ios_progress_bar");
    let smooth = springs
        .animate(ui.ctx(), id, target.clamp(0.0, 1.0), 1.0, 0.25)
        .clamp(0.0, 1.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width.max(60.0), 6.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(3), Color32::from_rgb(30, 34, 46));

    let fill_w = rect.width() * smooth;
    if fill_w > 1.0 {
        let fill_rect = Rect::from_min_size(rect.min, Vec2::new(fill_w, rect.height()));
        let base_col = if smooth >= 0.995 && !busy { GREEN } else { ACCENT };
        painter.rect_filled(fill_rect, CornerRadius::same(3), base_col);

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
                    CornerRadius::same(3),
                    with_alpha(Color32::WHITE, 65),
                );
            }
            ui.ctx().request_repaint();
        }
    }
}

/// Shortens long Windows paths cleanly for inline display (keeping drive + tail segments).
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
        // Interrupt mid-flight back to 0.0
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
}
