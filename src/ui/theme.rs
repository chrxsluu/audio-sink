use egui::{Color32, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle};
use std::sync::Arc;

pub const BG: Color32 = Color32::BLACK;
pub const INK: Color32 = Color32::WHITE;
pub const MUTE: Color32 = Color32::from_rgb(0x9a, 0x9a, 0x9a);
pub const AMBER: Color32 = Color32::from_rgb(0xff, 0xb0, 0x00);
pub const RED: Color32 = Color32::from_rgb(0xf5, 0x66, 0x6e);
pub const PAPER: Color32 = Color32::from_rgb(0xed, 0xed, 0xed);

pub const WIDTH: f32 = 340.0;
pub const PAD: f32 = 16.0;

pub fn bold() -> FontFamily {
    FontFamily::Name("bold".into())
}

pub fn body() -> FontId {
    FontId::monospace(14.0)
}

pub fn small() -> FontId {
    FontId::monospace(12.0)
}

pub fn strong(size: f32) -> FontId {
    FontId::new(size, bold())
}

pub fn apply(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert("hack-bold".into(), Arc::new(FontData::from_static(include_bytes!("../../assets/fonts/Hack-Bold.ttf"))));
    let mono = fonts.families[&FontFamily::Monospace].clone();
    fonts.families.insert(FontFamily::Proportional, mono.clone());
    fonts.families.insert(bold(), std::iter::once("hack-bold".to_string()).chain(mono).collect());
    ctx.set_fonts(fonts);

    ctx.global_style_mut(|style| {
        style.animation_time = 0.0;
        style.text_styles = [
            (TextStyle::Body, body()),
            (TextStyle::Button, body()),
            (TextStyle::Small, small()),
            (TextStyle::Monospace, body()),
            (TextStyle::Heading, strong(20.0)),
        ]
        .into();
        let v = &mut style.visuals;
        *v = egui::Visuals::dark();
        v.panel_fill = BG;
        v.window_fill = BG;
        v.extreme_bg_color = BG;
        v.override_text_color = Some(INK);
        v.weak_text_color = Some(MUTE);
        v.menu_corner_radius = egui::CornerRadius::ZERO;
        v.window_shadow = egui::epaint::Shadow::NONE;
        v.popup_shadow = egui::epaint::Shadow::NONE;
        v.window_corner_radius = egui::CornerRadius::ZERO;
        v.selection.bg_fill = INK;
        v.selection.stroke = Stroke::new(1.0, BG);
        for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active] {
            w.corner_radius = egui::CornerRadius::ZERO;
            w.bg_fill = BG;
            w.weak_bg_fill = BG;
            w.fg_stroke = Stroke::new(1.0, INK);
            w.expansion = 0.0;
        }
        style.spacing.item_spacing = egui::vec2(8.0, 0.0);
        style.spacing.scroll.bar_width = 4.0;
        style.spacing.tooltip_width = WIDTH - 2.0 * PAD;
    });
}
