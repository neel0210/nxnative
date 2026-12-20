//! Jet-black Fluent theme: palette, Segoe UI Variable fonts, visuals, and
//! the small custom widgets (buttons, segmented control, vector icons).
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin,
    Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2,
};
use std::env;
use std::fs;
use std::path::PathBuf;

// Jet-black palette (UI concept): true black window, near-black cards, logo pink/cyan accents
pub(crate) const BG: Color32 = Color32::from_rgba_premultiplied(0x00, 0x00, 0x00, 0xE6); // Mica shows through subtly
pub(crate) const CARD: Color32 = Color32::from_rgba_premultiplied(0x09, 0x09, 0x09, 0xF2);
pub(crate) const FIELD: Color32 = Color32::from_rgba_premultiplied(0x05, 0x05, 0x05, 0xF2);
pub(crate) const FIELD_HI: Color32 = Color32::from_rgb(0x16, 0x16, 0x18);
pub(crate) const FIELD_HOVER: Color32 = Color32::from_rgb(0x20, 0x20, 0x24);
// Hairlines one step brighter than before: a 1px stroke at 125-150% DPI
// otherwise antialiases into the black and reads as blur, not a border.
pub(crate) const BORDER: Color32 = Color32::from_rgb(0x2C, 0x2C, 0x33);
pub(crate) const BORDER_STRONG: Color32 = Color32::from_rgb(0x3E, 0x3E, 0x47);
pub(crate) const TEXT: Color32 = Color32::from_rgb(0xF5, 0xF5, 0xF7);
pub(crate) const MUTED: Color32 = Color32::from_rgb(0xB4, 0xB4, 0xBC);
pub(crate) const FAINT: Color32 = Color32::from_rgb(0x8B, 0x8B, 0x95);
pub(crate) const ACCENT: Color32 = Color32::from_rgb(0xFF, 0x2E, 0x63);
pub(crate) const ACCENT_HI: Color32 = Color32::from_rgb(0xFF, 0x4D, 0x7E);
pub(crate) const ACCENT_BG: Color32 = Color32::from_rgb(0x2A, 0x0E, 0x18);
pub(crate) const CYAN: Color32 = Color32::from_rgb(0x22, 0xC3, 0xEE);
pub(crate) const OK: Color32 = Color32::from_rgb(0x2E, 0xD9, 0x6B);
pub(crate) const WARN: Color32 = Color32::from_rgb(0xFF, 0x9F, 0x0A);
pub(crate) const WARN_BG: Color32 = Color32::from_rgb(0x1D, 0x15, 0x08);
pub(crate) const WARN_BORDER: Color32 = Color32::from_rgb(0x52, 0x3B, 0x18);
pub(crate) const BAD: Color32 = Color32::from_rgb(0xFF, 0x45, 0x3A);
pub(crate) const BAD_BG: Color32 = Color32::from_rgb(0x22, 0x0D, 0x0D);
pub(crate) const RESULT_BG: Color32 = Color32::from_rgb(0x0A, 0x1F, 0x12);
pub(crate) const RESULT_BORDER: Color32 = Color32::from_rgb(0x1E, 0x4D, 0x2E);

pub(crate) const FONT_SEMI: &str = "semibold";

pub(crate) fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(FONT_SEMI.into()))
}

pub(crate) fn load_system_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let fonts_dir =
        PathBuf::from(env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into())).join("Fonts");

    let regular = ["SegUIVar.ttf", "segoeui.ttf"]
        .iter()
        .find_map(|f| fs::read(fonts_dir.join(f)).ok());
    let semi = ["seguisb.ttf", "SegUIVar.ttf", "segoeuib.ttf"]
        .iter()
        .find_map(|f| fs::read(fonts_dir.join(f)).ok());
    let mono = ["CascadiaMono.ttf", "consola.ttf"]
        .iter()
        .find_map(|f| fs::read(fonts_dir.join(f)).ok());

    if let Some(bytes) = regular {
        fonts
            .font_data
            .insert("sys_ui".to_owned(), FontData::from_owned(bytes).into());
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "sys_ui".to_owned());
    }
    if let Some(bytes) = semi {
        fonts
            .font_data
            .insert("sys_semi".to_owned(), FontData::from_owned(bytes).into());
        fonts.families.insert(
            FontFamily::Name(FONT_SEMI.into()),
            vec!["sys_semi".to_owned()],
        );
    } else {
        let fallback = fonts
            .families
            .get(&FontFamily::Proportional)
            .cloned()
            .unwrap_or_default();
        fonts
            .families
            .insert(FontFamily::Name(FONT_SEMI.into()), fallback);
    }
    if let Some(bytes) = mono {
        fonts
            .font_data
            .insert("sys_mono".to_owned(), FontData::from_owned(bytes).into());
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .insert(0, "sys_mono".to_owned());
    }
    ctx.set_fonts(fonts);
}

pub(crate) fn apply_visuals(ctx: &egui::Context, system_accent: Option<Color32>) {
    // Windows accent for selection/focus; brand pink stays primary.
    let accent = system_accent.unwrap_or(ACCENT);
    let mut v = egui::Visuals::dark();
    v.window_fill = CARD;
    v.panel_fill = BG;
    v.extreme_bg_color = FIELD;
    v.faint_bg_color = Color32::from_rgb(0x0D, 0x0D, 0x0F);
    v.window_corner_radius = CornerRadius::same(8); // Fluent overlay radius
    v.menu_corner_radius = CornerRadius::same(8);
    v.window_shadow = egui::Shadow {
        offset: [0, 8],
        blur: 24,
        spread: 0,
        color: Color32::from_black_alpha(140),
    };
    v.popup_shadow = egui::Shadow {
        offset: [0, 4],
        blur: 16,
        spread: 0,
        color: Color32::from_black_alpha(120),
    };
    v.hyperlink_color = CYAN;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    v.widgets.inactive.bg_fill = FIELD_HI;
    v.widgets.inactive.weak_bg_fill = FIELD_HI;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_STRONG);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    v.widgets.inactive.corner_radius = CornerRadius::same(4);
    v.widgets.hovered.bg_fill = FIELD_HOVER;
    v.widgets.hovered.weak_bg_fill = FIELD_HOVER;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(0x52, 0x52, 0x5E));
    v.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, TEXT);
    v.widgets.hovered.corner_radius = CornerRadius::same(4);
    v.widgets.active.bg_fill = ACCENT;
    v.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    v.widgets.active.corner_radius = CornerRadius::same(4);
    v.selection.bg_fill = ACCENT_BG;
    v.selection.stroke = Stroke::new(1.0_f32, accent);
    v.override_text_color = Some(TEXT);
    ctx.set_visuals(v);

    let mut style = (*ctx.style()).clone();
    // Fluent 4px spacing grid.
    style.spacing.item_spacing = Vec2::new(8.0, 8.0);
    style.spacing.button_padding = Vec2::new(12.0, 6.0);
    style.spacing.interact_size = Vec2::new(40.0, 32.0); // Fluent control height
                                                         // Windows 11 overlay scrollbars: thin at rest, expand on hover.
    style.spacing.scroll.floating = true;
    style.spacing.scroll.bar_width = 12.0;
    style.spacing.scroll.floating_width = 4.0;
    style.spacing.scroll.floating_allocated_width = 8.0;
    style.spacing.scroll.handle_min_length = 40.0;
    style.spacing.scroll.bar_inner_margin = 2.0;
    style.spacing.scroll.bar_outer_margin = 2.0;
    // Fluent type ramp (Segoe UI Variable): Body 14, Caption 12, Subtitle 20.
    use egui::{FontFamily as FF, TextStyle as TS};
    style.text_styles = [
        (TS::Small, FontId::new(12.0, FF::Proportional)),
        (TS::Body, FontId::new(14.0, FF::Proportional)),
        (TS::Button, FontId::new(14.0, FF::Proportional)),
        (TS::Heading, FontId::new(20.0, FF::Name(FONT_SEMI.into()))),
        (TS::Monospace, FontId::new(12.0, FF::Monospace)),
    ]
    .into();
    style.animation_time = 0.12; // Fluent micro-interactions, no laggy tweens
    ctx.set_style(style);
}

// ---- Crisp vector icon helpers (no Unicode tofu boxes) ----

pub(crate) fn draw_check(p: &egui::Painter, c: Pos2, r: f32, col: Color32) {
    let s = Stroke::new(1.9_f32, col);
    p.line_segment(
        [
            c + Vec2::new(-r * 0.55, r * 0.05),
            c + Vec2::new(-r * 0.12, r * 0.48),
        ],
        s,
    );
    p.line_segment(
        [
            c + Vec2::new(-r * 0.12, r * 0.48),
            c + Vec2::new(r * 0.62, -r * 0.42),
        ],
        s,
    );
}

pub(crate) fn draw_x(p: &egui::Painter, c: Pos2, r: f32, col: Color32) {
    let s = Stroke::new(1.6_f32, col);
    p.line_segment([c + Vec2::new(-r, -r), c + Vec2::new(r, r)], s);
    p.line_segment([c + Vec2::new(-r, r), c + Vec2::new(r, -r)], s);
}

pub(crate) fn draw_warn_tri(p: &egui::Painter, c: Pos2, r: f32, col: Color32) {
    let pts = vec![
        c + Vec2::new(0.0, -r * 0.9),
        c + Vec2::new(r * 0.95, r * 0.75),
        c + Vec2::new(-r * 0.95, r * 0.75),
    ];
    p.add(egui::Shape::closed_line(pts, Stroke::new(1.5_f32, col)));
    p.line_segment(
        [c + Vec2::new(0.0, -r * 0.25), c + Vec2::new(0.0, r * 0.25)],
        Stroke::new(1.5_f32, col),
    );
    p.circle_filled(c + Vec2::new(0.0, r * 0.48), 1.0, col);
}

pub(crate) fn draw_chevron(p: &egui::Painter, c: Pos2, r: f32, down: bool, col: Color32) {
    let s = Stroke::new(1.6_f32, col);
    if down {
        p.line_segment(
            [c + Vec2::new(-r, -r * 0.35), c + Vec2::new(0.0, r * 0.45)],
            s,
        );
        p.line_segment(
            [c + Vec2::new(0.0, r * 0.45), c + Vec2::new(r, -r * 0.35)],
            s,
        );
    } else {
        p.line_segment(
            [c + Vec2::new(-r * 0.35, -r), c + Vec2::new(r * 0.45, 0.0)],
            s,
        );
        p.line_segment(
            [c + Vec2::new(r * 0.45, 0.0), c + Vec2::new(-r * 0.35, r)],
            s,
        );
    }
}

pub(crate) fn draw_plus_circle(p: &egui::Painter, c: Pos2, r: f32, fill: Color32, fg: Color32) {
    p.circle_filled(c, r, fill);
    let arm = r * 0.42;
    let s = Stroke::new(2.0_f32, fg);
    p.line_segment([c + Vec2::new(-arm, 0.0), c + Vec2::new(arm, 0.0)], s);
    p.line_segment([c + Vec2::new(0.0, -arm), c + Vec2::new(0.0, arm)], s);
}

pub(crate) fn draw_dashed_rect(p: &egui::Painter, rect: Rect, col: Color32, dash: f32, gap: f32) {
    let s = Stroke::new(1.2_f32, col);
    let step = dash + gap;
    // Top & bottom
    let mut x = rect.left() + 8.0;
    while x < rect.right() - 8.0 {
        let x2 = (x + dash).min(rect.right() - 8.0);
        p.line_segment([Pos2::new(x, rect.top()), Pos2::new(x2, rect.top())], s);
        p.line_segment(
            [Pos2::new(x, rect.bottom()), Pos2::new(x2, rect.bottom())],
            s,
        );
        x += step;
    }
    // Left & right
    let mut y = rect.top() + 8.0;
    while y < rect.bottom() - 8.0 {
        let y2 = (y + dash).min(rect.bottom() - 8.0);
        p.line_segment([Pos2::new(rect.left(), y), Pos2::new(rect.left(), y2)], s);
        p.line_segment([Pos2::new(rect.right(), y), Pos2::new(rect.right(), y2)], s);
        y += step;
    }
}

pub(crate) fn primary_button(
    ui: &mut egui::Ui,
    label: &str,
    enabled: bool,
    width: f32,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 32.0), Sense::click());
    let hovered = enabled && resp.hovered();
    let fill = if !enabled {
        FIELD_HI
    } else if resp.is_pointer_button_down_on() {
        Color32::from_rgb(0xD6, 0x1F, 0x4E)
    } else if hovered {
        ACCENT_HI
    } else {
        ACCENT
    };
    let fg = if enabled { Color32::WHITE } else { FAINT };
    ui.painter().rect_filled(rect, CornerRadius::same(4), fill);
    if enabled && resp.has_focus() {
        // Fluent focus visual: outer ring + inner ring.
        ui.painter().rect_stroke(
            rect.expand(2.0),
            CornerRadius::same(6),
            Stroke::new(2.0_f32, TEXT),
            StrokeKind::Outside,
        );
        ui.painter().rect_stroke(
            rect.shrink(2.0),
            CornerRadius::same(3),
            Stroke::new(1.0_f32, Color32::BLACK),
            StrokeKind::Inside,
        );
    }
    if !enabled {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(4),
            Stroke::new(1.0_f32, BORDER),
            StrokeKind::Inside,
        );
    }
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        semibold(13.0),
        fg,
    );
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

pub(crate) fn secondary_button(ui: &mut egui::Ui, label: &str, enabled: bool) -> egui::Response {
    let btn = egui::Button::new(RichText::new(label).size(12.0).color(if enabled {
        TEXT
    } else {
        FAINT
    }))
    .fill(if enabled { FIELD_HI } else { FIELD })
    .stroke(Stroke::new(
        1.0_f32,
        if enabled { BORDER_STRONG } else { BORDER },
    ))
    .corner_radius(CornerRadius::same(4))
    .min_size(Vec2::new(0.0, 32.0));
    ui.add_enabled(enabled, btn)
}

pub(crate) fn segmented_control(ui: &mut egui::Ui, split: &mut bool, enabled: bool) -> bool {
    let width = 198.0;
    let height = 28.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(6), FIELD);
    p.rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(1.0_f32, BORDER),
        StrokeKind::Inside,
    );

    let half = (width - 4.0) / 2.0;
    let active_idx = if *split { 1.0 } else { 0.0 };
    let thumb = Rect::from_min_size(
        Pos2::new(rect.left() + 2.0 + active_idx * half, rect.top() + 2.0),
        Vec2::new(half, height - 4.0),
    );
    p.rect_filled(
        thumb,
        CornerRadius::same(5),
        Color32::from_rgb(0x2B, 0x2B, 0x31),
    );
    p.rect_stroke(
        thumb,
        CornerRadius::same(5),
        Stroke::new(1.0_f32, Color32::from_rgb(0x3D, 0x3D, 0x47)),
        StrokeKind::Inside,
    );

    let left_c = Pos2::new(rect.left() + 2.0 + half * 0.5, rect.center().y);
    let right_c = Pos2::new(rect.left() + 2.0 + half * 1.5, rect.center().y);
    p.text(
        left_c,
        Align2::CENTER_CENTER,
        "Single IPA",
        if !*split {
            semibold(12.0)
        } else {
            FontId::proportional(12.0)
        },
        if !*split { TEXT } else { MUTED },
    );
    p.text(
        right_c,
        Align2::CENTER_CENTER,
        "App + Data",
        if *split {
            semibold(12.0)
        } else {
            FontId::proportional(12.0)
        },
        if *split { TEXT } else { MUTED },
    );

    if enabled && resp.clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let new_split = pos.x > rect.center().x;
            if new_split != *split {
                *split = new_split;
                return true;
            }
        }
    }
    false
}

pub(crate) fn card_frame(fill: Color32, stroke: Color32) -> egui::Frame {
    egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, stroke))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(16))
}
