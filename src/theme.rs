//! Centralized Horizon Design Tokens (`theme`):
//! - Switchable Appearance (`Dark` / `Light`) with WCAG AA contrast
//! - Switchable Visual Style (`Glass` / `Blocks`) sharing identical state & backend
//! - Exact Horizon Glass opacity ladder (`ink`, `fill`, `edge`) and corner radius hierarchy
//! - Bricolage Grotesque SemiBold for headings, Geist for UI, Geist Mono for tabular metadata/logs

use std::cell::Cell;

use eframe::egui::{Color32, CornerRadius, FontFamily, FontId};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Appearance {
    #[default]
    Dark,
    Light,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UiStyle {
    #[default]
    Glass,
    Blocks,
}

/// Exact Glass corner radius hierarchy (px).
#[allow(dead_code)]
pub mod radius {
    pub const MODAL: u8 = 28;
    pub const PANEL: u8 = 20;
    pub const POPOVER: u8 = 16;
    pub const LARGE: u8 = 14;
    pub const ROW: u8 = 12;
    pub const CONTROL: u8 = 10;
    pub const SMALL: u8 = 9;
}

/// Exact Dark/Light opacity ladder for text ink (`white/NN` in Dark, `#100a1f/NN` in Light).
#[allow(dead_code)]
pub mod ink_alpha {
    pub const FULL: f32 = 1.00;
    pub const STRONG: f32 = 0.80;
    pub const BODY: f32 = 0.70;
    pub const MUTED: f32 = 0.65;
    pub const NOTE: f32 = 0.60;
    pub const QUIET: f32 = 0.55;
    pub const PLACEHOLDER: f32 = 0.40;
    pub const DISABLED: f32 = 0.35;
}

/// Exact Dark/Light opacity ladder for glass fills (`white/NN` in Dark, `#100a1f/NN` in Light).
#[allow(dead_code)]
pub mod fill_alpha {
    pub const HOVER: f32 = 0.05;
    pub const ROW_HOVER: f32 = 0.06;
    pub const FIELD: f32 = 0.07;
    pub const BUTTON: f32 = 0.08;
    pub const SELECTED: f32 = 0.10;
    pub const FIELD_FOCUS: f32 = 0.11;
    pub const ACTIVE: f32 = 0.12;
    pub const BIG_ICON_HOVER: f32 = 0.13;
    pub const BUTTON_HOVER: f32 = 0.14;
    pub const BUTTON_PRESSED: f32 = 0.18;
}

/// Complete resolved token set for the active `(Appearance, UiStyle)` combination.
#[derive(Clone, Copy, Debug)]
#[allow(dead_code)]
pub struct ThemeTokens {
    pub appearance: Appearance,
    pub style: UiStyle,
    pub reduced_motion: bool,

    // Surfaces
    pub page_bg: Color32,
    pub chrome_bg: Color32,
    pub panel_bg: Color32,
    pub surface_bg: Color32,
    pub surface_hover: Color32,
    pub control_bg: Color32,
    pub control_hover: Color32,
    pub control_pressed: Color32,
    pub input_bg: Color32,
    pub input_focus_bg: Color32,
    pub pill_bg: Color32,
    pub hairline: Color32,
    pub border: Color32,
    pub border_hover: Color32,
    pub scrim: Color32,

    // Ink hierarchy (WCAG AA contrast in both Dark & Light)
    pub ink_primary: Color32,
    pub ink_strong: Color32,
    pub ink_secondary: Color32,
    pub ink_tertiary: Color32,
    pub ink_disabled: Color32,

    // Semantic & single primary accent (#6B4BFF dark, WCAG-AA darkened light)
    pub accent: Color32,
    pub accent_shift: Color32,
    pub accent_hover: Color32,
    pub accent_soft: Color32,
    pub on_accent: Color32,
    pub solid_bg: Color32,
    pub on_solid: Color32,
    pub live: Color32,
    pub warn: Color32,
    pub danger: Color32,
    pub danger_hover_bg: Color32,

    // Radii
    pub r_modal: u8,
    pub r_panel: u8,
    pub r_popover: u8,
    pub r_large: u8,
    pub r_row: u8,
    pub r_control: u8,
    pub r_small: u8,
    pub r_pill: u8,
}

impl ThemeTokens {
    /// White in Dark mode, deep Horizon ink `#100a1f` in Light mode, at `alpha` (`0.0..=1.0`).
    #[inline]
    pub fn ink_at(&self, alpha: f32) -> Color32 {
        let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
        if self.is_dark() {
            Color32::from_rgba_unmultiplied(255, 255, 255, a)
        } else {
            Color32::from_rgba_unmultiplied(16, 10, 31, a)
        }
    }

    pub fn resolve(appearance: Appearance, style: UiStyle, reduced_motion: bool) -> Self {
        let dark = appearance == Appearance::Dark;
        let ink = |a: f32| {
            let alpha = (a.clamp(0.0, 1.0) * 255.0).round() as u8;
            if dark {
                Color32::from_rgba_unmultiplied(255, 255, 255, alpha)
            } else {
                Color32::from_rgba_unmultiplied(17, 12, 36, alpha)
            }
        };

        match (appearance, style) {
            (Appearance::Dark, UiStyle::Glass) => Self {
                appearance,
                style,
                reduced_motion,
                page_bg: Color32::from_rgb(10, 9, 25),
                // Calibrated dark frosted glass tints painted OVER real Gaussian-blurred `frosted_tex`
                chrome_bg: Color32::from_rgba_unmultiplied(15, 12, 28, 164),
                panel_bg: Color32::from_rgba_unmultiplied(17, 14, 34, 152),
                surface_bg: Color32::from_rgba_unmultiplied(19, 16, 38, 142),
                surface_hover: ink(fill_alpha::ROW_HOVER),
                control_bg: ink(fill_alpha::BUTTON),
                control_hover: ink(fill_alpha::BUTTON_HOVER),
                control_pressed: ink(fill_alpha::BUTTON_PRESSED),
                // Deep recessed dark glass for TextEdit & ComboBox (never muddy gray!)
                input_bg: Color32::from_rgba_unmultiplied(10, 8, 22, 208),
                input_focus_bg: Color32::from_rgba_unmultiplied(15, 12, 32, 228),
                pill_bg: Color32::from_rgba_unmultiplied(26, 22, 48, 210),
                hairline: ink(0.11),
                border: ink(0.15),
                border_hover: ink(0.28),
                scrim: Color32::from_rgba_unmultiplied(7, 5, 15, 138),
                ink_primary: Color32::WHITE,
                ink_strong: Color32::from_rgb(240, 238, 250),
                ink_secondary: Color32::from_rgb(206, 202, 228),
                ink_tertiary: Color32::from_rgb(162, 157, 190),
                ink_disabled: Color32::from_rgb(112, 108, 138),
                accent: Color32::from_rgb(107, 75, 255),       // #6B4BFF
                accent_shift: Color32::from_rgb(142, 108, 255), // smooth 135deg shift
                accent_hover: Color32::from_rgb(122, 92, 255),
                accent_soft: Color32::from_rgb(184, 168, 255),
                on_accent: Color32::WHITE,
                solid_bg: Color32::WHITE,
                on_solid: Color32::from_rgb(16, 10, 31),
                live: Color32::from_rgb(74, 222, 128),        // #4ADE80
                warn: Color32::from_rgb(251, 191, 36),        // #FBBF24
                danger: Color32::from_rgb(255, 138, 138),     // #FF8A8A
                danger_hover_bg: Color32::from_rgba_unmultiplied(255, 107, 107, 36),
                r_modal: radius::MODAL,
                r_panel: radius::PANEL,
                r_popover: radius::POPOVER,
                r_large: radius::LARGE,
                r_row: radius::ROW,
                r_control: radius::CONTROL,
                r_small: radius::SMALL,
                r_pill: 99,
            },
            (Appearance::Light, UiStyle::Glass) => Self {
                appearance,
                style,
                reduced_motion,
                page_bg: Color32::from_rgb(224, 228, 242),
                // Luminous frosted white glass painted OVER real Gaussian-blurred daylight sky
                chrome_bg: Color32::from_rgba_unmultiplied(248, 249, 255, 192),
                panel_bg: Color32::from_rgba_unmultiplied(255, 255, 255, 206),
                surface_bg: Color32::from_rgba_unmultiplied(255, 255, 255, 212),
                surface_hover: Color32::from_rgba_unmultiplied(17, 12, 36, 16),
                control_bg: Color32::from_rgba_unmultiplied(238, 241, 250, 232),
                control_hover: Color32::from_rgba_unmultiplied(226, 230, 246, 246),
                control_pressed: Color32::from_rgba_unmultiplied(212, 218, 240, 252),
                input_bg: Color32::from_rgba_unmultiplied(255, 255, 255, 248),
                input_focus_bg: Color32::WHITE,
                pill_bg: Color32::from_rgba_unmultiplied(228, 231, 245, 240),
                hairline: Color32::from_rgba_unmultiplied(17, 12, 36, 36),
                border: Color32::from_rgba_unmultiplied(17, 12, 36, 56),
                border_hover: Color32::from_rgba_unmultiplied(17, 12, 36, 98),
                scrim: Color32::from_rgba_unmultiplied(17, 12, 36, 105),
                // Razor-sharp WCAG AAA/AA dark ink on frosted white glass
                ink_primary: Color32::from_rgb(17, 12, 36),   // #110C24 (15:1 contrast)
                ink_strong: Color32::from_rgb(30, 24, 54),    // #1E1836
                ink_secondary: Color32::from_rgb(56, 48, 84), // #383054 (9.4:1 contrast)
                ink_tertiary: Color32::from_rgb(90, 82, 120), // #5A5278 (6.0:1 contrast)
                ink_disabled: Color32::from_rgb(132, 126, 158),
                accent: Color32::from_rgb(83, 53, 224),       // WCAG AA > 5.8:1 on white
                accent_shift: Color32::from_rgb(112, 78, 245),
                accent_hover: Color32::from_rgb(96, 66, 236),
                accent_soft: Color32::from_rgb(83, 53, 224),
                on_accent: Color32::WHITE,
                solid_bg: Color32::from_rgb(17, 12, 36),
                on_solid: Color32::WHITE,
                live: Color32::from_rgb(18, 114, 54),
                warn: Color32::from_rgb(164, 74, 8),
                danger: Color32::from_rgb(198, 28, 28),
                danger_hover_bg: Color32::from_rgba_unmultiplied(220, 38, 38, 30),
                r_modal: radius::MODAL,
                r_panel: radius::PANEL,
                r_popover: radius::POPOVER,
                r_large: radius::LARGE,
                r_row: radius::ROW,
                r_control: radius::CONTROL,
                r_small: radius::SMALL,
                r_pill: 99,
            },
            (Appearance::Dark, UiStyle::Blocks) => Self {
                appearance,
                style,
                reduced_motion,
                page_bg: Color32::from_rgb(14, 15, 24),
                chrome_bg: Color32::from_rgb(18, 20, 31),
                panel_bg: Color32::from_rgb(22, 24, 37),
                surface_bg: Color32::from_rgb(26, 29, 44),
                surface_hover: Color32::from_rgb(35, 39, 58),
                control_bg: Color32::from_rgb(32, 36, 54),
                control_hover: Color32::from_rgb(44, 49, 72),
                control_pressed: Color32::from_rgb(52, 58, 84),
                input_bg: Color32::from_rgb(15, 17, 27),
                input_focus_bg: Color32::from_rgb(20, 22, 36),
                pill_bg: Color32::from_rgb(34, 38, 56),
                hairline: Color32::from_rgb(42, 46, 68),
                border: Color32::from_rgb(56, 62, 90),
                border_hover: Color32::from_rgb(84, 92, 128),
                scrim: Color32::from_rgba_unmultiplied(7, 5, 15, 160),
                ink_primary: Color32::from_rgb(245, 246, 252),
                ink_strong: Color32::from_rgb(214, 218, 236),
                ink_secondary: Color32::from_rgb(168, 174, 200),
                ink_tertiary: Color32::from_rgb(122, 129, 158),
                ink_disabled: Color32::from_rgb(88, 94, 120),
                accent: Color32::from_rgb(107, 75, 255),
                accent_shift: Color32::from_rgb(132, 102, 255),
                accent_hover: Color32::from_rgb(122, 92, 255),
                accent_soft: Color32::from_rgb(179, 163, 255),
                on_accent: Color32::WHITE,
                solid_bg: Color32::WHITE,
                on_solid: Color32::from_rgb(16, 10, 31),
                live: Color32::from_rgb(74, 222, 128),
                warn: Color32::from_rgb(242, 196, 107),
                danger: Color32::from_rgb(255, 138, 138),
                danger_hover_bg: Color32::from_rgba_unmultiplied(255, 107, 107, 31),
                r_modal: 6,
                r_panel: 4,
                r_popover: 4,
                r_large: 4,
                r_row: 3,
                r_control: 3,
                r_small: 3,
                r_pill: 4,
            },
            (Appearance::Light, UiStyle::Blocks) => Self {
                appearance,
                style,
                reduced_motion,
                page_bg: Color32::from_rgb(228, 232, 242),
                chrome_bg: Color32::from_rgb(218, 223, 236),
                panel_bg: Color32::from_rgb(248, 249, 253),
                surface_bg: Color32::from_rgb(255, 255, 255),
                surface_hover: Color32::from_rgb(234, 238, 248),
                control_bg: Color32::from_rgb(236, 239, 248),
                control_hover: Color32::from_rgb(220, 225, 240),
                control_pressed: Color32::from_rgb(204, 210, 232),
                input_bg: Color32::from_rgb(255, 255, 255),
                input_focus_bg: Color32::from_rgb(252, 252, 255),
                pill_bg: Color32::from_rgb(224, 229, 243),
                hairline: Color32::from_rgb(202, 208, 226),
                border: Color32::from_rgb(178, 186, 210),
                border_hover: Color32::from_rgb(134, 144, 178),
                scrim: Color32::from_rgba_unmultiplied(17, 12, 36, 120),
                ink_primary: Color32::from_rgb(17, 12, 36),
                ink_strong: Color32::from_rgb(30, 24, 54),
                ink_secondary: Color32::from_rgb(56, 48, 84),
                ink_tertiary: Color32::from_rgb(90, 82, 120),
                ink_disabled: Color32::from_rgb(134, 128, 160),
                accent: Color32::from_rgb(83, 53, 224),
                accent_shift: Color32::from_rgb(112, 78, 245),
                accent_hover: Color32::from_rgb(96, 66, 236),
                accent_soft: Color32::from_rgb(83, 53, 224),
                on_accent: Color32::WHITE,
                solid_bg: Color32::from_rgb(17, 12, 36),
                on_solid: Color32::WHITE,
                live: Color32::from_rgb(18, 114, 54),
                warn: Color32::from_rgb(164, 74, 8),
                danger: Color32::from_rgb(198, 28, 28),
                danger_hover_bg: Color32::from_rgba_unmultiplied(220, 38, 38, 30),
                r_modal: 6,
                r_panel: 4,
                r_popover: 4,
                r_large: 4,
                r_row: 3,
                r_control: 3,
                r_small: 3,
                r_pill: 4,
            },
        }
    }

    #[inline]
    pub fn is_glass(&self) -> bool {
        self.style == UiStyle::Glass
    }

    #[inline]
    pub fn is_dark(&self) -> bool {
        self.appearance == Appearance::Dark
    }

    #[inline]
    pub fn panel_radius(&self) -> CornerRadius {
        CornerRadius::same(self.r_panel)
    }

    #[inline]
    pub fn large_radius(&self) -> CornerRadius {
        CornerRadius::same(self.r_large)
    }

    #[inline]
    pub fn row_radius(&self) -> CornerRadius {
        CornerRadius::same(self.r_row)
    }

    #[inline]
    pub fn control_radius(&self) -> CornerRadius {
        CornerRadius::same(self.r_control)
    }

    #[inline]
    pub fn pill_radius(&self) -> CornerRadius {
        CornerRadius::same(self.r_pill)
    }
}

thread_local! {
    static ACTIVE: Cell<ThemeTokens> = Cell::new(ThemeTokens::resolve(Appearance::Dark, UiStyle::Glass, false));
}

pub fn set_active(tokens: ThemeTokens) {
    ACTIVE.set(tokens);
}

#[inline]
pub fn active() -> ThemeTokens {
    ACTIVE.get()
}

/// Bricolage Grotesque SemiBold for page, instance, and dialog headings.
#[inline]
pub fn heading_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bricolage".into()))
}

/// Monospace font for tabular live-updating numbers, versions, paths, and indices (`Geist Mono`).
#[inline]
pub fn mono_font(size: f32) -> FontId {
    FontId::monospace(size)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn relative_luminance(c: Color32) -> f32 {
        let lin = |u: u8| {
            let s = f32::from(u) / 255.0;
            if s <= 0.03928 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.2126 * 0.0 + 0.0722 * lin(c.b())
    }

    fn contrast_ratio(a: Color32, b: Color32) -> f32 {
        let (l1, l2) = (relative_luminance(a), relative_luminance(b));
        (l1.max(l2) + 0.05) / (l1.min(l2) + 0.05)
    }

    #[test]
    fn wcag_aa_contrast_holds_for_dark_and_light_accents() {
        let dark = ThemeTokens::resolve(Appearance::Dark, UiStyle::Glass, false);
        let light = ThemeTokens::resolve(Appearance::Light, UiStyle::Glass, false);
        assert!(contrast_ratio(dark.accent, dark.on_accent) >= 4.5);
        assert!(contrast_ratio(light.accent, light.on_accent) >= 4.5);
        assert!(contrast_ratio(light.accent, Color32::WHITE) >= 4.5);
        assert_eq!(dark.r_panel, 20);
        assert_eq!(dark.r_large, 14);
        assert_eq!(dark.r_row, 12);
        assert_eq!(dark.r_control, 10);
    }
}
