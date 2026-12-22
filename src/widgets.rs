//! Small custom-painted widgets so the UI looks consistent on every platform.

use egui::text::LayoutJob;
use egui::{
    vec2, Color32, CornerRadius, CursorIcon, FontId, Label, Painter, Pos2, Rect, Response,
    Sense, Stroke, StrokeKind, TextFormat, Ui, Vec2,
};

use crate::theme::{self, Palette, SIZE_BODY, SIZE_SMALL};

pub fn with_alpha(color: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BtnKind {
    Primary,
    Secondary,
    Ghost,
    Danger,
    DangerSoft,
    AccentSoft,
}

struct BtnLook {
    bg: Color32,
    hover: Color32,
    active: Color32,
    stroke: Option<Color32>,
    fg: Color32,
}

fn look(kind: BtnKind, p: &Palette) -> BtnLook {
    match kind {
        BtnKind::Primary => BtnLook {
            bg: p.accent,
            hover: p.accent_hover,
            active: p.accent_hover,
            stroke: None,
            fg: p.on_accent,
        },
        BtnKind::Secondary => BtnLook {
            bg: p.card,
            hover: p.card_hover,
            active: p.inset,
            stroke: Some(p.border),
            fg: p.text,
        },
        BtnKind::Ghost => BtnLook {
            bg: Color32::TRANSPARENT,
            hover: p.inset,
            active: p.accent_soft,
            stroke: None,
            fg: p.text_secondary,
        },
        BtnKind::Danger => BtnLook {
            bg: p.danger,
            hover: p.danger,
            active: p.danger,
            stroke: None,
            fg: Color32::WHITE,
        },
        BtnKind::DangerSoft => BtnLook {
            bg: p.danger_soft,
            hover: p.danger_soft,
            active: p.danger_soft,
            stroke: None,
            fg: p.danger_text,
        },
        BtnKind::AccentSoft => BtnLook {
            bg: p.accent_soft,
            hover: p.accent_soft,
            active: p.accent_soft,
            stroke: None,
            fg: p.accent,
        },
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_button(
    ui: &mut Ui,
    p: &Palette,
    label: &str,
    kind: BtnKind,
    font_size: f32,
    pad_x: f32,
    pad_y: f32,
    min_h: f32,
    fixed: Option<Vec2>,
) -> Response {
    let enabled = ui.is_enabled();
    let measure = ui
        .painter()
        .layout_no_wrap(label.to_owned(), theme::font(font_size), p.text);
    let size = fixed.unwrap_or_else(|| {
        vec2(
            measure.size().x + pad_x * 2.0,
            (measure.size().y + pad_y * 2.0).max(min_h),
        )
    });
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(size, sense);
    if ui.is_rect_visible(rect) {
        let l = look(kind, p);
        let hovered = enabled && resp.hovered();
        let pressed = enabled && resp.is_pointer_button_down_on();
        let (bg, fg) = if !enabled {
            let bg = if matches!(kind, BtnKind::Primary | BtnKind::Danger) {
                p.inset
            } else {
                Color32::TRANSPARENT
            };
            (bg, p.text_muted)
        } else if pressed {
            (l.active, l.fg)
        } else if hovered {
            (l.hover, l.fg)
        } else {
            (l.bg, l.fg)
        };
        let radius = CornerRadius::same(9);
        if bg != Color32::TRANSPARENT {
            ui.painter().rect_filled(rect, radius, bg);
        }
        if let Some(stroke_color) = l.stroke {
            let stroke = if enabled { stroke_color } else { p.border };
            ui.painter()
                .rect_stroke(rect, radius, Stroke::new(1.0, stroke), StrokeKind::Inside);
        }
        let galley = ui
            .painter()
            .layout_no_wrap(label.to_owned(), theme::font(font_size), fg);
        let pos = rect.center() - galley.size() / 2.0;
        ui.painter().galley(pos, galley, fg);
    }
    if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// Standard 32px-high button.
pub fn button(ui: &mut Ui, p: &Palette, label: &str, kind: BtnKind) -> Response {
    paint_button(ui, p, label, kind, SIZE_BODY, 12.0, 6.0, 32.0, None)
}

/// Button with an exact size (used for full-width / half-width buttons).
pub fn button_sized(ui: &mut Ui, p: &Palette, label: &str, kind: BtnKind, size: Vec2) -> Response {
    paint_button(ui, p, label, kind, SIZE_BODY, 10.0, 6.0, 32.0, Some(size))
}

/// Compact 26px-high button.
pub fn button_small(ui: &mut Ui, p: &Palette, label: &str, kind: BtnKind) -> Response {
    paint_button(ui, p, label, kind, SIZE_SMALL, 9.0, 4.0, 26.0, None)
}

/// Small tab-like toggle (selected → accent soft, unselected → ghost).
pub fn tab_button(ui: &mut Ui, p: &Palette, label: &str, selected: bool) -> Response {
    let kind = if selected {
        BtnKind::AccentSoft
    } else {
        BtnKind::Ghost
    };
    paint_button(ui, p, label, kind, 12.5, 10.0, 4.0, 28.0, None)
}

/// Paint a rounded pill badge at `pos` (top-left) and return its size.
pub fn paint_badge_at(
    painter: &Painter,
    pos: Pos2,
    text: &str,
    font_size: f32,
    bg: Color32,
    fg: Color32,
) -> Vec2 {
    let galley = painter.layout_no_wrap(text.to_owned(), theme::font(font_size), fg);
    let size = vec2(galley.size().x + 12.0, (galley.size().y + 4.0).max(20.0));
    let rect = Rect::from_min_size(pos, size);
    painter.rect_filled(rect, CornerRadius::same(6), bg);
    let text_pos = rect.center() - galley.size() / 2.0;
    painter.galley(text_pos, galley, fg);
    size
}

/// A badge laid out as a widget (for use inside `ui.horizontal`).
pub fn badge(ui: &mut Ui, text: &str, font_size: f32, bg: Color32, fg: Color32) -> Response {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), theme::font(font_size), fg);
    let size = vec2(galley.size().x + 12.0, (galley.size().y + 4.0).max(20.0));
    let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter().rect_filled(rect, CornerRadius::same(6), bg);
        let text_pos = rect.center() - galley.size() / 2.0;
        ui.painter().galley(text_pos, galley, fg);
    }
    resp
}

/// Truncate `text` with an ellipsis so it fits into `max_width` pixels.
pub fn truncate_text(ui: &Ui, text: &str, font_id: FontId, max_width: f32) -> String {
    let painter = ui.painter();
    let full = painter.layout_no_wrap(text.to_owned(), font_id.clone(), Color32::WHITE);
    if full.size().x <= max_width {
        return text.to_owned();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut lo = 0usize;
    let mut hi = chars.len();
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let mut candidate: String = chars[..mid].iter().collect();
        candidate.push('…');
        let w = painter
            .layout_no_wrap(candidate, font_id.clone(), Color32::WHITE)
            .size()
            .x;
        if w <= max_width {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let mut out: String = chars[..lo].iter().collect();
    out.push('…');
    out
}

/// Build a layout job for a mail body, highlighting every occurrence of `code`.
pub fn body_layout_job(
    text: &str,
    code: Option<&str>,
    base_color: Color32,
    highlight_bg: Color32,
    highlight_fg: Color32,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = f32::INFINITY;
    let normal = TextFormat {
        font_id: theme::font(14.0),
        color: base_color,
        ..Default::default()
    };
    let highlight = TextFormat {
        font_id: theme::font_mono(14.0),
        color: highlight_fg,
        background: highlight_bg,
        ..Default::default()
    };
    match code {
        Some(code) if !code.is_empty() && text.contains(code) => {
            let mut rest = text;
            while let Some(pos) = rest.find(code) {
                if pos > 0 {
                    job.append(&rest[..pos], 0.0, normal.clone());
                }
                job.append(code, 0.0, highlight.clone());
                rest = &rest[pos + code.len()..];
            }
            if !rest.is_empty() {
                job.append(rest, 0.0, normal);
            }
        }
        _ => job.append(text, 0.0, normal),
    }
    job
}

/// A selectable, wrapping label with custom formatting (used for mail bodies).
pub fn selectable_text(ui: &mut Ui, job: LayoutJob) -> Response {
    ui.add(Label::new(job).selectable(true).wrap())
}
