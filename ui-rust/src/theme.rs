use eframe::egui::{self, Color32, FontFamily, FontId, Rounding, Stroke, TextStyle, Vec2, Visuals};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    System,
    Light,
    Dark,
}

impl Default for ThemeMode {
    fn default() -> Self {
        ThemeMode::System
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceEffect {
    Off,
    Translucent,
}

impl Default for SurfaceEffect {
    fn default() -> Self {
        SurfaceEffect::Off
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub background: Color32,
    pub surface: Color32,
    pub card: Color32,
    pub card_high: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub faint: Color32,
    pub border: Color32,
    pub primary: Color32,
    pub primary_text: Color32,
    pub primary_container: Color32,
    pub secondary: Color32,
    pub tertiary: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub error: Color32,
}

impl Palette {
    pub fn light() -> Self {
        Self {
            background: rgb(0xF6FAFA),
            surface: rgb(0xFEFFFF),
            card: rgb(0xFFFFFF),
            card_high: rgb(0xF0F4F4),
            text: rgb(0x1D2020),
            muted: rgb(0x454D4C),
            faint: rgb(0x6F7978),
            border: rgb(0xDFE3E3),
            primary: rgb(0x73CCC9),
            primary_text: rgb(0x002524),
            primary_container: rgb(0xDDF5F3),
            secondary: rgb(0x496362),
            tertiary: rgb(0x456276),
            success: rgb(0x2C7164),
            warning: rgb(0x8A5A12),
            error: rgb(0xB3261E),
        }
    }

    pub fn dark() -> Self {
        Self {
            background: rgb(0x131616),
            surface: rgb(0x192121),
            card: rgb(0x1C2323),
            card_high: rgb(0x263131),
            text: rgb(0xF2FBFB),
            muted: rgb(0xC0CDCC),
            faint: rgb(0x8C9B9A),
            border: rgb(0x404848),
            primary: rgb(0x73CCC9),
            primary_text: rgb(0x002524),
            primary_container: rgb(0x00504E),
            secondary: rgb(0xA5C6C4),
            tertiary: rgb(0xADCAE1),
            success: rgb(0x8AD5BD),
            warning: rgb(0xF2C47E),
            error: rgb(0xF2B8B5),
        }
    }

    pub fn with_alpha(color: Color32, alpha: u8) -> Color32 {
        Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
    }
}

fn rgb(value: u32) -> Color32 {
    Color32::from_rgb(((value >> 16) & 255) as u8, ((value >> 8) & 255) as u8, (value & 255) as u8)
}

pub fn apply(ctx: &egui::Context, mode: ThemeMode, font_scale: f32) -> Palette {
    let dark = match mode {
        ThemeMode::Dark => true,
        ThemeMode::Light => false,
        ThemeMode::System => matches!(ctx.system_theme(), Some(egui::Theme::Dark)),
    };
    let palette = if dark { Palette::dark() } else { Palette::light() };
    let mut visuals = if dark { Visuals::dark() } else { Visuals::light() };
    visuals.panel_fill = palette.background;
    visuals.window_fill = palette.surface;
    visuals.faint_bg_color = palette.card_high;
    visuals.extreme_bg_color = palette.background;
    visuals.code_bg_color = palette.card_high;
    visuals.hyperlink_color = palette.tertiary;
    visuals.warn_fg_color = palette.warning;
    visuals.error_fg_color = palette.error;
    visuals.override_text_color = Some(palette.text);
    visuals.selection.bg_fill = Palette::with_alpha(palette.primary, 110);
    visuals.selection.stroke = Stroke::new(1.0_f32, palette.primary);
    visuals.widgets.noninteractive.bg_fill = palette.card;
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, palette.text);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, palette.border);
    visuals.widgets.inactive.bg_fill = palette.card_high;
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, palette.text);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, palette.border);
    visuals.widgets.hovered.bg_fill = palette.primary_container;
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, palette.text);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, palette.primary);
    visuals.widgets.active.bg_fill = palette.primary;
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, palette.primary_text);
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, palette.primary);
    visuals.widgets.open.bg_fill = palette.primary_container;
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, palette.text);
    visuals.window_rounding = Rounding::same(16.0);
    visuals.window_stroke = Stroke::new(1.0_f32, palette.border);
    ctx.set_visuals(visuals);
    ctx.style_mut(|style| {
        style.spacing.item_spacing = Vec2::new(10.0, 10.0);
        style.spacing.button_padding = Vec2::new(13.0, 8.0);
        style.spacing.interact_size = Vec2::new(40.0, 34.0);
        style.spacing.indent = 18.0;
        style.spacing.scroll = egui::style::ScrollStyle {
            floating: true,
            bar_width: 8.0,
            handle_min_length: 24.0,
            bar_inner_margin: 3.0,
            bar_outer_margin: 0.0,
            ..Default::default()
        };
        let sizes = [
            (TextStyle::Small, 11.0),
            (TextStyle::Body, 14.0),
            (TextStyle::Monospace, 12.0),
            (TextStyle::Button, 13.0),
            (TextStyle::Heading, 23.0),
            (TextStyle::Name("PanelTitle".into()), 17.0),
            (TextStyle::Name("Metric".into()), 27.0),
            (TextStyle::Name("Caption".into()), 11.5),
        ];
        for (name, size) in sizes {
            style.text_styles.insert(name, FontId::new(size * font_scale, FontFamily::Proportional));
        }
    });
    palette
}
