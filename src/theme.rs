use crate::config::ThemeMode;
use egui::{Color32, CornerRadius, Stroke, Style, Visuals};

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub bg: Color32,
    pub surface: Color32,
    pub surface_hover: Color32,
    pub header_bg: Color32,
    pub header_text: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub slider_track: Color32,
    pub slider_header_track: Color32,
    pub slider_thumb: Color32,
    pub border: Color32,
    pub badge_bg: Color32,
    pub warning_bg: Color32,
    pub warning_text: Color32,
}

impl Palette {
    pub fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self {
                bg: Color32::from_rgb(24, 24, 24),
                surface: Color32::from_rgb(34, 34, 34),
                surface_hover: Color32::from_rgb(46, 46, 46),
                header_bg: Color32::from_rgb(0, 78, 140),
                header_text: Color32::from_rgb(255, 255, 255),
                text: Color32::from_rgb(242, 242, 242),
                muted: Color32::from_rgb(160, 160, 160),
                accent: Color32::from_rgb(0, 132, 232),
                accent_hover: Color32::from_rgb(42, 160, 255),
                slider_track: Color32::from_rgb(82, 82, 82),
                slider_header_track: Color32::from_rgb(76, 134, 180),
                slider_thumb: Color32::from_rgb(0, 142, 245),
                border: Color32::from_rgb(56, 56, 56),
                badge_bg: Color32::from_rgb(48, 48, 48),
                warning_bg: Color32::from_rgb(66, 48, 14),
                warning_text: Color32::from_rgb(255, 214, 102),
            },
            ThemeMode::Light => Self {
                bg: Color32::from_rgb(243, 243, 243),
                surface: Color32::from_rgb(255, 255, 255),
                surface_hover: Color32::from_rgb(235, 235, 235),
                header_bg: Color32::from_rgb(0, 103, 192),
                header_text: Color32::from_rgb(255, 255, 255),
                text: Color32::from_rgb(26, 26, 26),
                muted: Color32::from_rgb(96, 96, 96),
                accent: Color32::from_rgb(0, 103, 192),
                accent_hover: Color32::from_rgb(20, 125, 215),
                slider_track: Color32::from_rgb(196, 196, 196),
                slider_header_track: Color32::from_rgb(96, 163, 220),
                slider_thumb: Color32::from_rgb(0, 103, 192),
                border: Color32::from_rgb(212, 212, 212),
                badge_bg: Color32::from_rgb(228, 228, 228),
                warning_bg: Color32::from_rgb(255, 244, 206),
                warning_text: Color32::from_rgb(138, 83, 0),
            },
        }
    }
}

pub fn apply_theme(ctx: &egui::Context, mode: ThemeMode) -> Palette {
    let p = Palette::for_mode(mode);
    let mut visuals = match mode {
        ThemeMode::Dark => Visuals::dark(),
        ThemeMode::Light => Visuals::light(),
    };

    visuals.window_fill = p.bg;
    visuals.panel_fill = p.bg;
    visuals.faint_bg_color = p.surface;
    visuals.extreme_bg_color = p.surface;
    visuals.window_stroke = Stroke::new(1.0_f32, p.border);
    visuals.window_corner_radius = CornerRadius::same(8);

    visuals.widgets.noninteractive.bg_fill = p.surface;
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.border);

    visuals.widgets.inactive.bg_fill = p.surface;
    visuals.widgets.inactive.weak_bg_fill = p.surface;
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, p.text);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, p.border);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(4);

    visuals.widgets.hovered.bg_fill = p.surface_hover;
    visuals.widgets.hovered.weak_bg_fill = p.surface_hover;
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, p.text);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, p.accent);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(4);

    visuals.widgets.active.bg_fill = p.accent;
    visuals.widgets.active.weak_bg_fill = p.accent;
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, p.accent_hover);
    visuals.widgets.active.corner_radius = CornerRadius::same(4);

    visuals.selection.bg_fill = p.accent;
    visuals.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);

    let mut style = Style::default();
    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(8.0, 4.0);
    ctx.set_style(style);

    p
}
