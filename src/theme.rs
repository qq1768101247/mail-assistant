//! Colors, fonts and egui style for the light / dark themes.

use std::sync::Arc;

use egui::{
    Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Shadow,
    Stroke, TextStyle, Visuals,
};

use crate::models::Theme;

/// Semantic color palette for one theme.
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub dark: bool,
    pub bg: Color32,
    pub panel: Color32,
    pub card: Color32,
    pub card_hover: Color32,
    pub inset: Color32,
    pub border: Color32,
    pub border_strong: Color32,
    pub text: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub accent_soft: Color32,
    pub on_accent: Color32,
    pub success: Color32,
    pub success_soft: Color32,
    pub success_text: Color32,
    pub warn: Color32,
    pub warn_soft: Color32,
    pub warn_text: Color32,
    pub danger: Color32,
    pub danger_soft: Color32,
    pub danger_text: Color32,
    pub info_soft: Color32,
    pub info_text: Color32,
    pub shadow: Color32,
    pub overlay: Color32,
}

impl Palette {
    pub fn light() -> Self {
        Self {
            dark: false,
            bg: Color32::from_rgb(242, 244, 248),
            panel: Color32::from_rgb(255, 255, 255),
            card: Color32::from_rgb(255, 255, 255),
            card_hover: Color32::from_rgb(246, 248, 252),
            inset: Color32::from_rgb(244, 246, 251),
            border: Color32::from_rgb(226, 232, 240),
            border_strong: Color32::from_rgb(203, 213, 225),
            text: Color32::from_rgb(15, 23, 42),
            text_secondary: Color32::from_rgb(71, 85, 105),
            text_muted: Color32::from_rgb(138, 148, 166),
            accent: Color32::from_rgb(37, 99, 235),
            accent_hover: Color32::from_rgb(29, 78, 216),
            accent_soft: Color32::from_rgb(232, 240, 254),
            on_accent: Color32::from_rgb(255, 255, 255),
            success: Color32::from_rgb(22, 163, 74),
            success_soft: Color32::from_rgb(220, 252, 231),
            success_text: Color32::from_rgb(22, 101, 52),
            warn: Color32::from_rgb(217, 119, 6),
            warn_soft: Color32::from_rgb(254, 243, 199),
            warn_text: Color32::from_rgb(180, 83, 9),
            danger: Color32::from_rgb(220, 38, 38),
            danger_soft: Color32::from_rgb(254, 226, 226),
            danger_text: Color32::from_rgb(185, 28, 28),
            info_soft: Color32::from_rgb(224, 236, 255),
            info_text: Color32::from_rgb(29, 78, 216),
            shadow: Color32::from_black_alpha(16),
            overlay: Color32::from_black_alpha(70),
        }
    }

    pub fn dark() -> Self {
        Self {
            dark: true,
            bg: Color32::from_rgb(13, 18, 28),
            panel: Color32::from_rgb(20, 27, 40),
            card: Color32::from_rgb(24, 32, 47),
            card_hover: Color32::from_rgb(31, 41, 59),
            inset: Color32::from_rgb(15, 22, 34),
            border: Color32::from_rgb(38, 50, 69),
            border_strong: Color32::from_rgb(58, 74, 99),
            text: Color32::from_rgb(230, 235, 243),
            text_secondary: Color32::from_rgb(169, 180, 198),
            text_muted: Color32::from_rgb(112, 125, 148),
            accent: Color32::from_rgb(76, 141, 255),
            accent_hover: Color32::from_rgb(106, 160, 255),
            accent_soft: Color32::from_rgb(28, 44, 74),
            on_accent: Color32::from_rgb(255, 255, 255),
            success: Color32::from_rgb(52, 211, 153),
            success_soft: Color32::from_rgb(18, 51, 38),
            success_text: Color32::from_rgb(110, 231, 183),
            warn: Color32::from_rgb(245, 158, 11),
            warn_soft: Color32::from_rgb(58, 42, 16),
            warn_text: Color32::from_rgb(252, 211, 77),
            danger: Color32::from_rgb(248, 113, 113),
            danger_soft: Color32::from_rgb(59, 23, 23),
            danger_text: Color32::from_rgb(252, 165, 165),
            info_soft: Color32::from_rgb(28, 44, 74),
            info_text: Color32::from_rgb(147, 197, 253),
            shadow: Color32::from_black_alpha(110),
            overlay: Color32::from_black_alpha(130),
        }
    }

    pub fn for_theme(theme: Theme) -> Self {
        match theme {
            Theme::Light => Self::light(),
            Theme::Dark => Self::dark(),
        }
    }

    /// Brand color used for a provider's avatar / dot.
    pub fn provider_color(&self, provider: crate::models::Provider) -> Color32 {
        use crate::models::Provider;
        match provider {
            Provider::Outlook => Color32::from_rgb(37, 99, 235),
            Provider::Hotmail => Color32::from_rgb(99, 102, 241),
            Provider::Live => Color32::from_rgb(14, 165, 233),
            Provider::Msn => Color32::from_rgb(20, 184, 166),
            Provider::ICloud => Color32::from_rgb(219, 39, 119),
            Provider::Other => Color32::from_rgb(100, 116, 139),
        }
    }
}

// Font sizes used across the UI.
pub const SIZE_TINY: f32 = 11.0;
pub const SIZE_SMALL: f32 = 12.0;
pub const SIZE_BODY: f32 = 14.0;
pub const SIZE_TITLE: f32 = 16.0;
pub const SIZE_HEADING: f32 = 20.0;
pub const SIZE_BRAND: f32 = 17.0;

pub fn font(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn font_mono(size: f32) -> FontId {
    FontId::monospace(size)
}

/// Install a CJK-capable fallback font (egui's built-in fonts have no Chinese glyphs).
pub fn setup_fonts(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    if let Some((name, data)) = load_cjk_font() {
        fonts.font_data.insert(name.clone(), Arc::new(data));
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .push(name.clone());
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .push(name);
    }
    ctx.set_fonts(fonts);
}

fn load_cjk_font() -> Option<(String, FontData)> {
    // (path, face index) candidates, most preferred first.
    let win_dir = std::env::var("WINDIR")
        .or_else(|_| std::env::var("SystemRoot"))
        .unwrap_or_else(|_| "C:\\Windows".to_string());
    let win_fonts = format!("{win_dir}\\Fonts");

    let candidates: Vec<(String, u32)> = vec![
        (format!("{win_fonts}\\msyh.ttc"), 0),     // Microsoft YaHei
        (format!("{win_fonts}\\msyh.ttf"), 0),
        (format!("{win_fonts}\\Deng.ttf"), 0),     // DengXian
        (format!("{win_fonts}\\simhei.ttf"), 0),   // SimHei
        (format!("{win_fonts}\\simsun.ttc"), 0),   // SimSun
        (format!("{win_fonts}\\NotoSansSC-VF.ttf"), 0),
        ("/System/Library/Fonts/PingFang.ttc".to_string(), 0),
        ("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc".to_string(), 0),
        ("/usr/share/fonts/truetype/wqy/wqy-microhei.ttc".to_string(), 0),
    ];

    for (path, index) in candidates {
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        if bytes.len() < 1024 {
            continue;
        }
        let mut data = FontData::from_owned(bytes);
        data.index = index;
        return Some((format!("cjk-{index}-{}", sanitize_font_name(&path)), data));
    }
    None
}

fn sanitize_font_name(path: &str) -> String {
    path.rsplit(['/', '\\'])
        .next()
        .unwrap_or("font")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect()
}

/// Apply palette + typography to the egui context.
pub fn apply(ctx: &Context, theme: Theme) -> Palette {
    let p = Palette::for_theme(theme);
    let mut v = if p.dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };

    v.override_text_color = Some(p.text);
    v.panel_fill = p.bg;
    v.window_fill = p.card;
    v.window_stroke = Stroke::new(1.0, p.border);
    v.window_corner_radius = CornerRadius::same(14);
    v.menu_corner_radius = CornerRadius::same(10);
    v.extreme_bg_color = p.inset;
    v.faint_bg_color = p.inset;
    v.code_bg_color = p.inset;
    v.hyperlink_color = p.accent;
    v.selection.bg_fill = p.accent.gamma_multiply(0.35);
    v.selection.stroke = Stroke::new(1.0, p.accent);
    v.window_shadow = Shadow {
        offset: [0, 10],
        blur: 28,
        spread: 0,
        color: p.shadow,
    };
    v.popup_shadow = Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: p.shadow,
    };

    let radius = CornerRadius::same(10);
    v.widgets.noninteractive.bg_fill = p.card;
    v.widgets.noninteractive.weak_bg_fill = p.card;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
    v.widgets.noninteractive.corner_radius = radius;
    v.widgets.noninteractive.expansion = 0.0;

    v.widgets.inactive.bg_fill = p.inset;
    v.widgets.inactive.weak_bg_fill = p.inset;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, p.border);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, p.text);
    v.widgets.inactive.corner_radius = radius;
    v.widgets.inactive.expansion = 0.0;

    v.widgets.hovered.bg_fill = p.card_hover;
    v.widgets.hovered.weak_bg_fill = p.card_hover;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, p.border_strong);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, p.text);
    v.widgets.hovered.corner_radius = radius;
    v.widgets.hovered.expansion = 0.0;

    v.widgets.active.bg_fill = p.accent_soft;
    v.widgets.active.weak_bg_fill = p.accent_soft;
    v.widgets.active.bg_stroke = Stroke::new(1.0, p.accent);
    v.widgets.active.fg_stroke = Stroke::new(1.0, p.accent);
    v.widgets.active.corner_radius = radius;
    v.widgets.active.expansion = 0.0;

    v.widgets.open.bg_fill = p.card_hover;
    v.widgets.open.weak_bg_fill = p.card_hover;
    v.widgets.open.bg_stroke = Stroke::new(1.0, p.border_strong);
    v.widgets.open.fg_stroke = Stroke::new(1.0, p.text);
    v.widgets.open.corner_radius = radius;
    v.widgets.open.expansion = 0.0;

    ctx.all_styles_mut(|style| {
        style.text_styles.insert(TextStyle::Small, font(SIZE_SMALL));
        style.text_styles.insert(TextStyle::Body, font(SIZE_BODY));
        style.text_styles.insert(TextStyle::Button, font(SIZE_BODY));
        style.text_styles.insert(TextStyle::Heading, font(SIZE_HEADING));
        style.text_styles.insert(TextStyle::Monospace, font_mono(13.0));
        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        style.spacing.button_padding = egui::vec2(12.0, 6.0);
        style.spacing.interact_size.y = 30.0;
        style.spacing.scroll = egui::style::ScrollStyle::thin();
        style.spacing.window_margin = Margin::same(0);
    });
    ctx.set_visuals(v);
    p
}
