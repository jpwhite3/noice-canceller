//! Custom Studio Control Center theme tokens and painted `egui` widgets.

use egui::{
    pos2, vec2, Align2, Color32, Context, CornerRadius, FontId, Frame, Key, Margin, Rect, Response,
    RichText, Role, Sense, Shadow, Stroke, StrokeKind, Ui, Vec2, WidgetInfo,
};

// Default dark palette tokens (aligned with `assets/AppIcon.icns` and `assets/social-preview.png`).
pub const CANVAS: Color32 = Color32::from_rgb(0x0C, 0x11, 0x1C);
pub const CARD_BG: Color32 = Color32::from_rgb(0x14, 0x1C, 0x2B);
pub const CARD_BG_ELEVATED: Color32 = Color32::from_rgb(0x1C, 0x26, 0x39);
pub const CARD_BORDER: Color32 = Color32::from_rgba_premultiplied(0x1E, 0x27, 0x36, 0xFF);
pub const HAIRLINE: Color32 = Color32::from_rgba_premultiplied(0x28, 0x33, 0x45, 0xFF);
pub const TRACK_BG: Color32 = Color32::from_rgb(0x0A, 0x0F, 0x1A);

pub const EMERALD: Color32 = Color32::from_rgb(0x10, 0xB9, 0x81);
pub const EMERALD_BRIGHT: Color32 = Color32::from_rgb(0x22, 0xC5, 0x5E);
pub const TEAL: Color32 = Color32::from_rgb(0x14, 0xB8, 0xA6);
pub const BLUE: Color32 = Color32::from_rgb(0x3B, 0x82, 0xF6);
pub const AMBER: Color32 = Color32::from_rgb(0xF5, 0x9E, 0x0B);
pub const AMBER_BORDER: Color32 = Color32::from_rgb(0x78, 0x4D, 0x11);
pub const RED: Color32 = Color32::from_rgb(0xEF, 0x44, 0x44);
pub const RED_BORDER: Color32 = Color32::from_rgb(0x7F, 0x1D, 0x1D);
pub const SLATE_INPUT: Color32 = Color32::from_rgb(0x64, 0x74, 0x8B);

pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(0xF8, 0xFA, 0xFC);
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(0x94, 0xA3, 0xB8);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(0x64, 0x74, 0x8B);

/// Adaptive color palette supporting macOS Dark/Light appearance and vibrancy.
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub dark: bool,
    pub canvas: Color32,
    pub card_bg: Color32,
    pub card_bg_elevated: Color32,
    pub card_border: Color32,
    pub hairline: Color32,
    pub track_bg: Color32,
    pub toggle_off: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub amber_border: Color32,
    pub red_border: Color32,
}

impl Palette {
    pub fn dark(vibrant: bool) -> Self {
        let canvas = if vibrant {
            Color32::from_rgba_unmultiplied(0x0D, 0x13, 0x20, 168)
        } else {
            CANVAS
        };
        let card_bg = if vibrant {
            Color32::from_rgba_unmultiplied(0x16, 0x1F, 0x32, 148)
        } else {
            CARD_BG
        };
        Self {
            dark: true,
            canvas,
            card_bg,
            card_bg_elevated: Color32::from_rgba_unmultiplied(0x22, 0x2D, 0x42, 225),
            card_border: Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 28),
            hairline: Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 42),
            track_bg: Color32::from_rgba_unmultiplied(0x06, 0x0A, 0x12, 185),
            toggle_off: Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 44),
            text_primary: TEXT_PRIMARY,
            text_secondary: Color32::from_rgb(0xB0, 0xBE, 0xD0),
            text_muted: Color32::from_rgb(0x88, 0x97, 0xAD),
            amber_border: AMBER_BORDER,
            red_border: RED_BORDER,
        }
    }

    pub fn light(vibrant: bool) -> Self {
        let canvas = if vibrant {
            Color32::from_rgba_unmultiplied(0xF6, 0xF8, 0xFC, 182)
        } else {
            Color32::from_rgb(0xF2, 0xF4, 0xF8)
        };
        let card_bg = if vibrant {
            Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 166)
        } else {
            Color32::WHITE
        };
        Self {
            dark: false,
            canvas,
            card_bg,
            card_bg_elevated: Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 240),
            card_border: Color32::from_rgba_unmultiplied(0x0F, 0x17, 0x2A, 24),
            hairline: Color32::from_rgba_unmultiplied(0x0F, 0x17, 0x2A, 38),
            track_bg: Color32::from_rgba_unmultiplied(0x0F, 0x17, 0x2A, 20),
            toggle_off: Color32::from_rgba_unmultiplied(0x0F, 0x17, 0x2A, 38),
            text_primary: Color32::from_rgb(0x0F, 0x17, 0x2A),
            text_secondary: Color32::from_rgb(0x47, 0x55, 0x69),
            text_muted: Color32::from_rgb(0x64, 0x74, 0x8B),
            amber_border: Color32::from_rgb(0xF5, 0x9E, 0x0B),
            red_border: Color32::from_rgb(0xEF, 0x44, 0x44),
        }
    }
}

fn palette_id() -> egui::Id {
    egui::Id::unique("noice_canceller_palette")
}

/// Returns the active adaptive [`Palette`] stored on `ctx`.
pub fn palette(ctx: &Context) -> Palette {
    ctx.data(|d| d.get_temp::<Palette>(palette_id()))
        .unwrap_or_else(|| Palette::dark(false))
}

/// Applies the signature dark slate Studio theme globally to `ctx`.
pub fn apply_studio_theme(ctx: &Context) {
    apply_studio_theme_adaptive(ctx, true, false);
}

/// Applies an adaptive Dark/Light Studio theme honoring vibrancy preferences.
pub fn apply_studio_theme_adaptive(ctx: &Context, dark: bool, vibrant: bool) {
    let p = if dark {
        Palette::dark(vibrant)
    } else {
        Palette::light(vibrant)
    };
    ctx.data_mut(|d| d.insert_temp(palette_id(), p));

    let mut visuals = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    visuals.panel_fill = p.canvas;
    visuals.window_fill = p.card_bg_elevated;
    visuals.extreme_bg_color = p.track_bg;
    visuals.faint_bg_color = p.card_bg;
    visuals.override_text_color = Some(p.text_primary);
    visuals.selection.bg_fill = EMERALD.gamma_multiply(0.28);
    visuals.selection.stroke = Stroke::new(1.0, EMERALD);
    visuals.hyperlink_color = TEAL;

    visuals.window_corner_radius = CornerRadius::same(10);
    visuals.window_stroke = Stroke::new(1.0, p.hairline);
    visuals.window_shadow = Shadow {
        offset: [0, 8],
        blur: 24,
        spread: 0,
        color: Color32::from_black_alpha(if dark { 140 } else { 42 }),
    };
    visuals.popup_shadow = Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: Color32::from_black_alpha(if dark { 160 } else { 48 }),
    };

    let radius_ctrl = CornerRadius::same(7);
    let hover_bg = if dark {
        Color32::from_rgb(0x23, 0x30, 0x47)
    } else {
        Color32::from_rgb(0xE2, 0xE8, 0xF0)
    };
    let active_bg = if dark {
        Color32::from_rgb(0x2A, 0x39, 0x54)
    } else {
        Color32::from_rgb(0xCB, 0xD5, 0xE1)
    };

    visuals.widgets.noninteractive.bg_fill = p.card_bg;
    visuals.widgets.noninteractive.weak_bg_fill = p.card_bg;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.card_border);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.text_secondary);
    visuals.widgets.noninteractive.corner_radius = radius_ctrl;

    visuals.widgets.inactive.bg_fill = p.card_bg_elevated;
    visuals.widgets.inactive.weak_bg_fill = if dark {
        Color32::from_rgb(0x18, 0x22, 0x33)
    } else {
        Color32::from_rgb(0xF1, 0xF5, 0xF9)
    };
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, p.hairline);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, p.text_primary);
    visuals.widgets.inactive.corner_radius = radius_ctrl;

    visuals.widgets.hovered.bg_fill = hover_bg;
    visuals.widgets.hovered.weak_bg_fill = hover_bg;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, p.text_muted);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, p.text_primary);
    visuals.widgets.hovered.corner_radius = radius_ctrl;

    visuals.widgets.active.bg_fill = active_bg;
    visuals.widgets.active.weak_bg_fill = active_bg;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, EMERALD);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, p.text_primary);
    visuals.widgets.active.corner_radius = radius_ctrl;

    visuals.widgets.open.bg_fill = hover_bg;
    visuals.widgets.open.weak_bg_fill = hover_bg;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, EMERALD.gamma_multiply(0.75));
    visuals.widgets.open.fg_stroke = Stroke::new(1.0, p.text_primary);
    visuals.widgets.open.corner_radius = radius_ctrl;

    ctx.set_visuals(visuals);

    let mut style = (*ctx.global_style()).clone();
    style.spacing.item_spacing = vec2(6.0, 6.0);
    style.spacing.button_padding = vec2(8.0, 4.0);
    style.spacing.menu_margin = Margin::same(6);
    style.spacing.window_margin = Margin::same(12);
    style.spacing.scroll = egui::style::ScrollStyle::floating();
    style.interaction.tooltip_delay = 0.35;
    ctx.set_global_style(style);
}

/// Truncates `text` cleanly with a middle ellipsis (`…`) when longer than `max_chars`.
pub fn truncate_middle(text: &str, max_chars: usize) -> String {
    let count = text.chars().count();
    if count <= max_chars || max_chars < 5 {
        return text.to_owned();
    }
    let head = (max_chars - 1).div_ceil(2);
    let tail = (max_chars - 1) / 2;
    let start: String = text.chars().take(head).collect();
    let end: String = text.chars().skip(count - tail).collect();
    format!("{start}…{end}")
}

/// Truncates `text` cleanly with a trailing ellipsis (`…`) when longer than `max_chars`.
pub fn truncate_end(text: &str, max_chars: usize) -> String {
    let count = text.chars().count();
    if count <= max_chars || max_chars < 2 {
        return text.to_owned();
    }
    let head: String = text.chars().take(max_chars - 1).collect();
    format!("{head}…")
}

/// Paints a subtle native-style upward popover arrow floating above `body_rect.top()`.
pub fn draw_popover_arrow(painter: &egui::Painter, body_rect: Rect, arrow_x: f32, p: &Palette) {
    let half_w = 7.5;
    let h = 6.5;
    let cx = arrow_x.clamp(body_rect.left() + 18.0, body_rect.right() - 18.0);
    let base_y = body_rect.top() + 0.5;
    let tip_y = base_y - h;
    let pts = vec![
        pos2(cx - half_w, base_y),
        pos2(cx, tip_y),
        pos2(cx + half_w, base_y),
    ];
    painter.add(egui::Shape::convex_polygon(pts, p.canvas, Stroke::NONE));
    painter.line_segment(
        [pos2(cx - half_w, base_y), pos2(cx, tip_y)],
        Stroke::new(1.0, p.hairline),
    );
    painter.line_segment(
        [pos2(cx, tip_y), pos2(cx + half_w, base_y)],
        Stroke::new(1.0, p.hairline),
    );
}

/// Renders a rounded card group with a crisp hairline border and subtle glass top specular edge.
pub fn card(ui: &mut Ui, border_color: Color32, add_contents: impl FnOnce(&mut Ui)) {
    let p = palette(ui.ctx());
    let resp = Frame::new()
        .fill(p.card_bg)
        .stroke(Stroke::new(1.0, border_color))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add_contents(ui);
        });
    // Subtle top-edge specular sheen evoking Liquid Glass.
    let top_rect = resp.response.rect;
    let sheen = if p.dark {
        Color32::from_white_alpha(26)
    } else {
        Color32::from_white_alpha(180)
    };
    ui.painter().hline(
        (top_rect.left() + 12.0)..=(top_rect.right() - 12.0),
        top_rect.top() + 0.75,
        Stroke::new(1.0, sheen),
    );
}

/// Draws a subtle card-internal horizontal hairline divider.
pub fn card_divider(ui: &mut Ui) {
    let p = palette(ui.ctx());
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, 1.0), Sense::hover());
    ui.painter().hline(
        rect.left()..=rect.right(),
        rect.center().y,
        Stroke::new(1.0, p.card_border),
    );
}

/// Draws a subtle compact pill button for secondary actions (`Retry`, `Refresh`, `Test 3s`).
pub fn soft_button(ui: &mut Ui, label: &str, accent: Color32) -> Response {
    let p = palette(ui.ctx());
    let galley =
        ui.painter()
            .layout_no_wrap(label.to_owned(), FontId::proportional(11.5), p.text_primary);
    let size = vec2(galley.size().x + 18.0, 22.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
    let bg = if resp.is_pointer_button_down_on() {
        accent.gamma_multiply(0.32)
    } else if resp.hovered() {
        accent.gamma_multiply(0.24)
    } else {
        accent.gamma_multiply(0.14)
    };
    let painter = ui.painter();
    let radius = CornerRadius::same(11);
    painter.rect_filled(rect, radius, bg);
    painter.rect_stroke(
        rect,
        radius,
        Stroke::new(1.0, accent.gamma_multiply(0.45)),
        StrokeKind::Inside,
    );
    if resp.has_focus() {
        painter.rect_stroke(
            rect.expand(2.0),
            CornerRadius::same(12),
            Stroke::new(1.5, BLUE),
            StrokeKind::Outside,
        );
    }
    painter.galley(rect.center() - galley.size() * 0.5, galley, p.text_primary);
    resp
}

/// Renders a crisp monochrome vector Settings gear button (never blurry emoji).
pub fn gear_button(ui: &mut Ui, accessible_label: &str, active: bool) -> Response {
    let p = palette(ui.ctx());
    let size = vec2(26.0, 24.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::Button, true, active, accessible_label));
    let bg = if active {
        BLUE.gamma_multiply(0.22)
    } else if resp.hovered() {
        p.card_bg_elevated
    } else {
        Color32::TRANSPARENT
    };
    let border = if active {
        BLUE.gamma_multiply(0.55)
    } else if resp.hovered() {
        p.hairline
    } else {
        Color32::TRANSPARENT
    };
    let fg = if active {
        BLUE
    } else if resp.hovered() {
        p.text_primary
    } else {
        p.text_secondary
    };
    let painter = ui.painter();
    let r = CornerRadius::same(6);
    painter.rect_filled(rect, r, bg);
    painter.rect_stroke(rect, r, Stroke::new(1.0, border), StrokeKind::Inside);

    // Draw an 8-tooth vector gear centered at `rect.center()`.
    let c = rect.center();
    let ring_r = 4.6_f32;
    let tooth_in = 5.4_f32;
    let tooth_out = 7.0_f32;
    for i in 0..8 {
        let angle = (i as f32) * std::f32::consts::FRAC_PI_4;
        let dir = vec2(angle.cos(), angle.sin());
        painter.line_segment(
            [c + dir * tooth_in, c + dir * tooth_out],
            Stroke::new(1.8, fg),
        );
    }
    painter.circle_stroke(c, ring_r, Stroke::new(1.6, fg));
    painter.circle_stroke(c, 1.9, Stroke::new(1.2, fg));

    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.on_hover_text(accessible_label)
}

/// Renders a crisp monochrome vector Back chevron button.
pub fn back_button(ui: &mut Ui, accessible_label: &str) -> Response {
    let p = palette(ui.ctx());
    let size = vec2(24.0, 24.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, accessible_label));
    let bg = if resp.hovered() {
        p.card_bg_elevated
    } else {
        Color32::TRANSPARENT
    };
    let fg = if resp.hovered() {
        p.text_primary
    } else {
        p.text_secondary
    };
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(6), bg);
    let c = rect.center();
    painter.line_segment(
        [c + vec2(2.0, -4.5), c + vec2(-2.5, 0.0)],
        Stroke::new(1.8, fg),
    );
    painter.line_segment(
        [c + vec2(-2.5, 0.0), c + vec2(2.0, 4.5)],
        Stroke::new(1.8, fg),
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.on_hover_text(accessible_label)
}

/// Renders an icon-only compact circular button (e.g. Settings gear / Back chevron).
pub fn icon_button(ui: &mut Ui, label: &str, accessible_label: &str, active: bool) -> Response {
    let p = palette(ui.ctx());
    let size = vec2(26.0, 24.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::Button, true, active, accessible_label));
    let bg = if active {
        BLUE.gamma_multiply(0.20)
    } else if resp.hovered() {
        p.card_bg_elevated
    } else {
        Color32::TRANSPARENT
    };
    let border = if active {
        BLUE.gamma_multiply(0.55)
    } else if resp.hovered() {
        p.hairline
    } else {
        Color32::TRANSPARENT
    };
    let text_col = if active {
        BLUE
    } else if resp.hovered() {
        p.text_primary
    } else {
        p.text_secondary
    };
    let painter = ui.painter();
    let r = CornerRadius::same(6);
    painter.rect_filled(rect, r, bg);
    painter.rect_stroke(rect, r, Stroke::new(1.0, border), StrokeKind::Inside);
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(13.0),
        text_col,
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.on_hover_text(accessible_label)
}

/// Renders an animated macOS-style pill toggle switch with AccessKit & keyboard support.
pub fn pill_toggle(
    ui: &mut Ui,
    on: &mut bool,
    on_color: Color32,
    off_color: Color32,
    size: Vec2,
) -> Response {
    pill_toggle_a11y(ui, on, on_color, off_color, size, true, "Toggle")
}

/// Renders a pill toggle switch with explicit enabled state and VoiceOver/AccessKit label.
pub fn pill_toggle_a11y(
    ui: &mut Ui,
    on: &mut bool,
    on_color: Color32,
    off_color: Color32,
    size: Vec2,
    enabled: bool,
    accessible_label: &str,
) -> Response {
    let p = palette(ui.ctx());
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, mut resp) = ui.allocate_exact_size(size, sense);
    resp.widget_info(|| WidgetInfo::selected(Role::Switch, enabled, *on, accessible_label));

    let kb_toggle = enabled
        && resp.has_focus()
        && ui.input(|i| i.key_pressed(Key::Space) || i.key_pressed(Key::Enter));
    if enabled && (resp.clicked() || kb_toggle) {
        *on = !*on;
        resp.mark_changed();
    }

    let t = ui.ctx().animate_bool_with_time(resp.id, *on, 0.14);
    let painter = ui.painter();
    let corner = CornerRadius::same((size.y * 0.5).round() as u8);

    let effective_on = if enabled {
        on_color
    } else {
        on_color.gamma_multiply(0.35)
    };
    let effective_off = if enabled {
        off_color
    } else {
        p.toggle_off.gamma_multiply(0.55)
    };
    let bg = lerp_color(effective_off, effective_on, t);
    let stroke_col = if enabled && resp.hovered() {
        lerp_color(p.text_muted, effective_on, t)
    } else {
        lerp_color(p.hairline, effective_on.gamma_multiply(0.9), t)
    };

    if enabled && t > 0.05 {
        let glow_rect = rect.expand(2.5);
        painter.rect_filled(
            glow_rect,
            CornerRadius::same(((size.y + 5.0) * 0.5).round() as u8),
            on_color.gamma_multiply(0.16 * t),
        );
    }

    painter.rect_filled(rect, corner, bg);
    painter.rect_stroke(
        rect,
        corner,
        Stroke::new(1.0, stroke_col),
        StrokeKind::Inside,
    );
    if enabled && resp.has_focus() {
        painter.rect_stroke(
            rect.expand(2.0),
            CornerRadius::same(((size.y + 4.0) * 0.5).round() as u8),
            Stroke::new(1.5, BLUE),
            StrokeKind::Outside,
        );
    }

    let pad = 2.5;
    let knob_r = (size.y - pad * 2.0) * 0.5;
    let min_x = rect.left() + pad + knob_r;
    let max_x = rect.right() - pad - knob_r;
    let knob_center = pos2(min_x + (max_x - min_x) * t, rect.center().y);

    painter.circle_filled(
        knob_center + vec2(0.0, 1.0),
        knob_r,
        Color32::from_black_alpha(if enabled { 70 } else { 30 }),
    );
    let knob_col = if enabled {
        Color32::WHITE
    } else {
        Color32::from_white_alpha(150)
    };
    painter.circle_filled(knob_center, knob_r, knob_col);

    resp
}

/// Renders a segmented control where `current = None` draws no active thumb (honest `Custom` state).
pub fn segmented_control_optional<T: Copy + PartialEq>(
    ui: &mut Ui,
    id_salt: &str,
    current: &mut Option<T>,
    options: &[(T, &str, &str)],
    height: f32,
    width: f32,
    enabled: bool,
) -> bool {
    if options.is_empty() {
        return false;
    }

    let p = palette(ui.ctx());
    let (outer, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let seg_count = options.len();
    let pad = 2.0;
    let seg_w = (outer.width() - pad * 2.0) / seg_count as f32;
    let outer_radius = CornerRadius::same((height * 0.5).min(8.0).round() as u8);
    let inner_radius = CornerRadius::same(((height - pad * 2.0) * 0.5).min(6.0).round() as u8);

    let painter = ui.painter();
    painter.rect_filled(
        outer,
        outer_radius,
        if enabled {
            p.track_bg
        } else {
            p.track_bg.gamma_multiply(0.55)
        },
    );
    painter.rect_stroke(
        outer,
        outer_radius,
        Stroke::new(1.0, p.card_border),
        StrokeKind::Inside,
    );

    let active_idx = current.and_then(|cur| options.iter().position(|(val, _, _)| *val == cur));
    let anim_id = ui.make_persistent_id(id_salt);
    if let Some(idx) = active_idx {
        let anim_pos = ui.ctx().animate_value_with_time(anim_id, idx as f32, 0.14);
        let thumb_rect = Rect::from_min_size(
            pos2(outer.left() + pad + anim_pos * seg_w, outer.top() + pad),
            vec2(seg_w, height - pad * 2.0),
        );
        painter.rect_filled(
            thumb_rect,
            inner_radius,
            if enabled {
                p.card_bg_elevated
            } else {
                p.card_bg_elevated.gamma_multiply(0.45)
            },
        );
        painter.rect_stroke(
            thumb_rect,
            inner_radius,
            Stroke::new(
                1.0,
                if p.dark {
                    Color32::from_white_alpha(if enabled { 34 } else { 10 })
                } else {
                    p.hairline
                },
            ),
            StrokeKind::Inside,
        );
    }

    let mut changed = false;
    for (idx, (val, label, tooltip)) in options.iter().enumerate() {
        let seg_rect = Rect::from_min_size(
            pos2(outer.left() + pad + idx as f32 * seg_w, outer.top() + pad),
            vec2(seg_w, height - pad * 2.0),
        );
        let sense = if enabled {
            Sense::click()
        } else {
            Sense::hover()
        };
        let resp = ui.interact(seg_rect, anim_id.with(idx), sense);
        let is_selected = active_idx == Some(idx);
        resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, enabled, is_selected, label));

        let text_color = if !enabled {
            p.text_muted.gamma_multiply(0.55)
        } else if is_selected {
            p.text_primary
        } else if resp.hovered() {
            p.text_primary.gamma_multiply(0.88)
        } else {
            p.text_secondary
        };

        painter.text(
            seg_rect.center(),
            Align2::CENTER_CENTER,
            *label,
            FontId::proportional(11.5),
            text_color,
        );

        let resp = if tooltip.is_empty() {
            resp
        } else {
            resp.on_hover_text(*tooltip)
        };
        if enabled && resp.clicked() && !is_selected {
            *current = Some(*val);
            changed = true;
        }
    }

    changed
}

/// Renders a crisp macOS segmented pill control with a smooth sliding thumb.
pub fn segmented_control<T: Copy + PartialEq>(
    ui: &mut Ui,
    id_salt: &str,
    current: &mut T,
    options: &[(T, &str, &str)],
    height: f32,
    width: f32,
) -> bool {
    segmented_control_a11y(ui, id_salt, current, options, height, width, true)
}

/// Renders a segmented control with explicit enabled state and AccessKit radio roles.
pub fn segmented_control_a11y<T: Copy + PartialEq>(
    ui: &mut Ui,
    id_salt: &str,
    current: &mut T,
    options: &[(T, &str, &str)],
    height: f32,
    width: f32,
    enabled: bool,
) -> bool {
    if options.is_empty() {
        return false;
    }

    let p = palette(ui.ctx());
    let (outer, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let seg_count = options.len();
    let pad = 2.0;
    let seg_w = (outer.width() - pad * 2.0) / seg_count as f32;
    let outer_radius = CornerRadius::same((height * 0.5).min(8.0).round() as u8);
    let inner_radius = CornerRadius::same(((height - pad * 2.0) * 0.5).min(6.0).round() as u8);

    let painter = ui.painter();
    painter.rect_filled(
        outer,
        outer_radius,
        if enabled {
            p.track_bg
        } else {
            p.track_bg.gamma_multiply(0.55)
        },
    );
    painter.rect_stroke(
        outer,
        outer_radius,
        Stroke::new(1.0, p.card_border),
        StrokeKind::Inside,
    );

    let active_idx = options
        .iter()
        .position(|(val, _, _)| val == current)
        .unwrap_or(0);
    let anim_id = ui.make_persistent_id(id_salt);
    let anim_pos = ui
        .ctx()
        .animate_value_with_time(anim_id, active_idx as f32, 0.14);

    let thumb_rect = Rect::from_min_size(
        pos2(outer.left() + pad + anim_pos * seg_w, outer.top() + pad),
        vec2(seg_w, height - pad * 2.0),
    );
    painter.rect_filled(
        thumb_rect,
        inner_radius,
        if enabled {
            p.card_bg_elevated
        } else {
            p.card_bg_elevated.gamma_multiply(0.45)
        },
    );
    painter.rect_stroke(
        thumb_rect,
        inner_radius,
        Stroke::new(
            1.0,
            if p.dark {
                Color32::from_white_alpha(if enabled { 28 } else { 10 })
            } else {
                p.hairline
            },
        ),
        StrokeKind::Inside,
    );

    let mut changed = false;
    for (idx, (val, label, tooltip)) in options.iter().enumerate() {
        let seg_rect = Rect::from_min_size(
            pos2(outer.left() + pad + idx as f32 * seg_w, outer.top() + pad),
            vec2(seg_w, height - pad * 2.0),
        );
        let sense = if enabled {
            Sense::click()
        } else {
            Sense::hover()
        };
        let resp = ui.interact(seg_rect, anim_id.with(idx), sense);
        let is_selected = *val == *current;
        resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, enabled, is_selected, label));

        let text_color = if !enabled {
            p.text_muted.gamma_multiply(0.55)
        } else if is_selected {
            p.text_primary
        } else if resp.hovered() {
            p.text_primary.gamma_multiply(0.85)
        } else {
            p.text_secondary
        };

        painter.text(
            seg_rect.center(),
            Align2::CENTER_CENTER,
            *label,
            FontId::proportional(11.5),
            text_color,
        );

        let resp = if tooltip.is_empty() {
            resp
        } else {
            resp.on_hover_text(*tooltip)
        };
        if enabled && resp.has_focus() {
            painter.rect_stroke(
                seg_rect,
                inner_radius,
                Stroke::new(1.5, BLUE),
                StrokeKind::Inside,
            );
            let step = ui.input(|i| {
                if i.key_pressed(Key::ArrowRight) {
                    1_isize
                } else if i.key_pressed(Key::ArrowLeft) {
                    -1_isize
                } else {
                    0
                }
            });
            if step != 0 {
                let next_idx = (active_idx as isize + step).rem_euclid(seg_count as isize) as usize;
                *current = options[next_idx].0;
                changed = true;
            }
        }
        if enabled && resp.clicked() && !is_selected {
            *current = *val;
            changed = true;
        }
    }

    changed
}

/// Renders a sleek capsule slider with filled accent track and floating circular thumb.
pub fn capsule_slider(
    ui: &mut Ui,
    id_salt: &str,
    value: &mut f32,
    min: f32,
    max: f32,
    accent: Color32,
) -> Response {
    capsule_slider_a11y(ui, id_salt, value, min, max, None, accent, true, id_salt)
}

/// Studio slider with default tick, double-click reset, scroll-wheel fine tune,
/// keyboard arrows, focus ring, and AccessKit `Slider` metadata.
#[allow(clippy::too_many_arguments)]
pub fn capsule_slider_a11y(
    ui: &mut Ui,
    id_salt: &str,
    value: &mut f32,
    min: f32,
    max: f32,
    default_value: Option<f32>,
    accent: Color32,
    enabled: bool,
    accessible_label: &str,
) -> Response {
    let p = palette(ui.ctx());
    let width = ui.available_width().max(60.0);
    let height = 18.0;
    let id = ui.make_persistent_id(id_salt);
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let sense = if enabled {
        Sense::click_and_drag()
    } else {
        Sense::hover()
    };
    let mut resp = ui.interact(rect, id, sense);
    resp.widget_info(|| WidgetInfo::slider(enabled, *value as f64, accessible_label));

    let thumb_r = 7.0_f32;
    let track_h = 6.0_f32;
    let usable_left = rect.left() + thumb_r;
    let usable_right = rect.right() - thumb_r;
    let usable_w = (usable_right - usable_left).max(1.0);

    if enabled {
        if resp.double_clicked() {
            if let Some(def) = default_value {
                if (def - *value).abs() > f32::EPSILON {
                    *value = def.clamp(min, max);
                    resp.mark_changed();
                }
            }
        } else if resp.clicked() || resp.dragged() {
            if let Some(pointer) = resp.interact_pointer_pos() {
                let frac = ((pointer.x - usable_left) / usable_w).clamp(0.0, 1.0);
                let next = (min + frac * (max - min)).round();
                if (next - *value).abs() > f32::EPSILON {
                    *value = next;
                    resp.mark_changed();
                }
            }
        }

        // Scroll-wheel fine tuning while hovered.
        if resp.hovered() {
            let scroll_y = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll_y.abs() > 0.5 {
                let delta = if scroll_y > 0.0 { 2.0 } else { -2.0 };
                let next = (*value + delta).clamp(min, max).round();
                if (next - *value).abs() > f32::EPSILON {
                    *value = next;
                    resp.mark_changed();
                }
            }
        }

        // Keyboard fine tuning while focused.
        if resp.has_focus() {
            let (left, right, shift) = ui.input(|i| {
                (
                    i.key_pressed(Key::ArrowLeft),
                    i.key_pressed(Key::ArrowRight),
                    i.modifiers.shift,
                )
            });
            let step = if shift { 1.0 } else { 5.0 };
            if left || right {
                let dir = if right { 1.0 } else { -1.0 };
                let next = (*value + dir * step).clamp(min, max).round();
                if (next - *value).abs() > f32::EPSILON {
                    *value = next;
                    resp.mark_changed();
                }
            }
        }
    }

    let frac = ((*value - min) / (max - min).max(1e-6)).clamp(0.0, 1.0);
    let thumb_x = usable_left + usable_w * frac;
    let center_y = rect.center().y;

    let painter = ui.painter();
    let track_rect = Rect::from_min_max(
        pos2(rect.left(), center_y - track_h * 0.5),
        pos2(rect.right(), center_y + track_h * 0.5),
    );
    let track_radius = CornerRadius::same(3);
    painter.rect_filled(track_rect, track_radius, p.track_bg);
    painter.rect_stroke(
        track_rect,
        track_radius,
        Stroke::new(1.0, p.card_border),
        StrokeKind::Inside,
    );

    // Subtle default detent tick on the track.
    if let Some(def) = default_value {
        let def_frac = ((def - min) / (max - min).max(1e-6)).clamp(0.0, 1.0);
        let dx = usable_left + usable_w * def_frac;
        painter.line_segment(
            [
                pos2(dx, track_rect.top() - 2.0),
                pos2(dx, track_rect.bottom() + 2.0),
            ],
            Stroke::new(1.0, p.text_muted.gamma_multiply(0.5)),
        );
    }

    let eff_accent = if enabled {
        accent
    } else {
        accent.gamma_multiply(0.4)
    };
    if frac > 0.0 {
        let fill_rect = Rect::from_min_max(
            track_rect.min,
            pos2(thumb_x.max(track_rect.left() + 3.0), track_rect.max.y),
        );
        painter.rect_filled(fill_rect, track_radius, eff_accent);
    }

    let active_scale = if enabled && resp.dragged() {
        1.12
    } else if enabled && resp.hovered() {
        1.06
    } else {
        1.0
    };
    let r = thumb_r * active_scale;
    let center = pos2(thumb_x, center_y);

    if enabled && (resp.hovered() || resp.dragged()) {
        painter.circle_filled(center, r + 3.5, accent.gamma_multiply(0.22));
    }
    if enabled && resp.has_focus() {
        painter.circle_stroke(center, r + 2.5, Stroke::new(1.5, BLUE));
    }
    painter.circle_filled(
        center + vec2(0.0, 1.0),
        r,
        Color32::from_black_alpha(if enabled { 90 } else { 35 }),
    );
    painter.circle_filled(
        center,
        r,
        if enabled {
            Color32::WHITE
        } else {
            p.toggle_off
        },
    );
    painter.circle_stroke(center, r, Stroke::new(1.5, eff_accent));

    if let Some(def) = default_value {
        resp.on_hover_text(format!(
            "{accessible_label} · Double-click to reset ({def:.0}%)"
        ))
    } else {
        resp
    }
}

/// Renders a clickable keyboard shortcut keycap badge (`⌃⌥B`) with crisp bevel and activation pulse.
pub fn keycap(ui: &mut Ui, label: &str, pulse: f32) -> Response {
    let p = palette(ui.ctx());
    let pulse_t = pulse.clamp(0.0, 1.0);
    let galley =
        ui.painter()
            .layout_no_wrap(label.to_owned(), FontId::monospace(10.5), p.text_primary);
    let size = vec2(galley.size().x + 14.0, 21.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    resp.widget_info(|| {
        WidgetInfo::labeled(Role::Button, true, format!("Toggle bypass ({label})"))
    });
    let resting_bg = if p.dark {
        Color32::from_white_alpha(if resp.hovered() { 34 } else { 20 })
    } else {
        Color32::from_black_alpha(if resp.hovered() { 22 } else { 12 })
    };
    let resting_border = if p.dark {
        Color32::from_white_alpha(if resp.hovered() { 70 } else { 44 })
    } else {
        Color32::from_black_alpha(if resp.hovered() { 55 } else { 32 })
    };
    let bg = lerp_color(resting_bg, EMERALD.gamma_multiply(0.38), pulse_t);
    let border = lerp_color(resting_border, EMERALD, pulse_t);
    let text_col = lerp_color(
        if resp.hovered() {
            p.text_primary
        } else {
            p.text_secondary
        },
        p.text_primary,
        pulse_t,
    );

    let painter = ui.painter();
    let radius = CornerRadius::same(5);
    painter.rect_filled(rect, radius, bg);
    painter.rect_stroke(rect, radius, Stroke::new(1.0, border), StrokeKind::Inside);
    // Subtle lower keycap lip for physical depth.
    painter.hline(
        (rect.left() + 4.0)..=(rect.right() - 4.0),
        rect.bottom() - 1.5,
        Stroke::new(1.0, Color32::from_black_alpha(if p.dark { 70 } else { 20 })),
    );
    painter.galley(rect.center() - galley.size() * 0.5, galley, text_col);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.on_hover_text(format!("Click or press {label} to toggle bypass"))
}

/// Ballistic meter smoother with instant-ish attack, gentle release, and falling peak hold.
#[derive(Clone, Copy, Debug)]
pub struct MeterBallistics {
    pub rms_db: f32,
    pub peak_hold_db: f32,
    peak_hold_timer: f32,
}

impl Default for MeterBallistics {
    fn default() -> Self {
        Self {
            rms_db: -60.0,
            peak_hold_db: -60.0,
            peak_hold_timer: 0.0,
        }
    }
}

impl MeterBallistics {
    /// Advances smoothed RMS and peak-hold levels toward raw dBFS inputs.
    pub fn update(&mut self, raw_rms_db: f32, raw_peak_db: f32, dt_secs: f32) {
        let dt = dt_secs.clamp(0.001, 0.25);
        let target_rms = if raw_rms_db.is_finite() {
            raw_rms_db.clamp(-60.0, 0.0)
        } else {
            -60.0
        };
        let target_peak = if raw_peak_db.is_finite() {
            raw_peak_db.clamp(-60.0, 0.0)
        } else {
            -60.0
        };

        if target_rms >= self.rms_db {
            let alpha = 1.0 - (-dt / 0.030).exp();
            self.rms_db += (target_rms - self.rms_db) * alpha;
        } else {
            self.rms_db = (self.rms_db - dt * 42.0).max(target_rms);
        }

        if target_peak >= self.peak_hold_db {
            self.peak_hold_db = target_peak;
            self.peak_hold_timer = 0.55;
        } else if self.peak_hold_timer > 0.0 {
            self.peak_hold_timer = (self.peak_hold_timer - dt).max(0.0);
        } else {
            self.peak_hold_db = (self.peak_hold_db - dt * 28.0).max(target_peak);
        }
    }
}

/// Formats a dBFS level concisely for tabular meter readouts.
pub fn format_db_readout(db: f32) -> String {
    if !db.is_finite() || db <= -59.5 {
        "—".to_owned()
    } else {
        format!("{:.0} dB", db.clamp(-60.0, 0.0))
    }
}

/// Computes live noise reduction in dB when raw input exceeds cleaned output.
pub fn suppression_delta_db(in_rms_db: f32, out_rms_db: f32, active: bool) -> Option<f32> {
    if !active || !in_rms_db.is_finite() || !out_rms_db.is_finite() || in_rms_db <= -55.0 {
        return None;
    }
    let delta = in_rms_db - out_rms_db;
    if delta >= 2.0 {
        Some(delta.min(48.0))
    } else {
        None
    }
}

/// Renders a dual overlaid studio meter: translucent raw input behind cleaned output,
/// giving immediate visual proof of noise being suppressed.
pub fn draw_dual_suppression_meter(
    ui: &mut Ui,
    in_rms_db: f32,
    out_rms_db: f32,
    out_peak_db: f32,
    accent: Color32,
    active: bool,
    to_fraction: fn(f32) -> f32,
) {
    let p = palette(ui.ctx());
    let total_w = ui.available_width();
    let readout_w = 56.0;
    let gap = 8.0;
    let bar_w = (total_w - readout_w - gap).max(60.0);
    let bar_h = 8.0;

    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(bar_w, 14.0), Sense::hover());
        let bar_rect = Rect::from_center_size(rect.center(), vec2(bar_w, bar_h));
        let radius = CornerRadius::same(4);
        let painter = ui.painter();

        painter.rect_filled(bar_rect, radius, p.track_bg);

        // Translucent raw-input ghost bar behind cleaned output (shows noise removed!).
        let in_frac = to_fraction(in_rms_db);
        if in_frac > 0.0 {
            let ghost_w = (bar_rect.width() * in_frac).max(3.0);
            let ghost_rect = Rect::from_min_size(bar_rect.min, vec2(ghost_w, bar_rect.height()));
            let ghost_col = if p.dark {
                Color32::from_white_alpha(62)
            } else {
                SLATE_INPUT.gamma_multiply(0.32)
            };
            painter.rect_filled(ghost_rect, radius, ghost_col);
        }

        // Foreground cleaned output bar.
        let out_frac = to_fraction(out_rms_db);
        if out_frac > 0.0 {
            let fill_color = if out_rms_db >= -3.0 {
                RED
            } else if out_rms_db >= -12.0 {
                AMBER
            } else {
                accent
            };
            let fill_w = (bar_rect.width() * out_frac).max(3.0);
            let fill_rect = Rect::from_min_size(bar_rect.min, vec2(fill_w, bar_rect.height()));
            painter.rect_filled(fill_rect, radius, fill_color);
        }

        for tick_db in [-36.0_f32, -18.0, -6.0] {
            let x = bar_rect.left() + bar_rect.width() * to_fraction(tick_db);
            painter.line_segment(
                [pos2(x, bar_rect.top()), pos2(x, bar_rect.bottom())],
                Stroke::new(1.0, Color32::from_black_alpha(95)),
            );
        }

        let peak_frac = to_fraction(out_peak_db);
        if peak_frac > 0.02 {
            let peak_x = bar_rect.left() + bar_rect.width() * peak_frac;
            let peak_col = if out_peak_db >= -1.0 {
                RED
            } else if p.dark {
                Color32::from_white_alpha(220)
            } else {
                p.text_primary.gamma_multiply(0.75)
            };
            painter.line_segment(
                [
                    pos2(peak_x, bar_rect.top() - 1.5),
                    pos2(peak_x, bar_rect.bottom() + 1.5),
                ],
                Stroke::new(1.5, peak_col),
            );
        }

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let (readout, col) =
                if let Some(cut_db) = suppression_delta_db(in_rms_db, out_rms_db, active) {
                    (format!("−{cut_db:.0} dB"), accent)
                } else if out_peak_db >= -1.0 {
                    (format_db_readout(out_peak_db), RED)
                } else {
                    (format_db_readout(out_peak_db), p.text_muted)
                };
            ui.add_sized(
                [readout_w, 14.0],
                egui::Label::new(RichText::new(readout).monospace().size(10.5).color(col)),
            );
        });
    });
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_unmultiplied(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        mix(a.a(), b.a()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meter_ballistics_attacks_fast_and_decays_smoothly() {
        let mut b = MeterBallistics::default();
        b.update(-12.0, -6.0, 0.016);
        assert!(b.rms_db > -50.0);
        assert_eq!(b.peak_hold_db, -6.0);

        b.update(-60.0, -60.0, 0.10);
        assert_eq!(b.peak_hold_db, -6.0);

        for _ in 0..8 {
            b.update(-60.0, -60.0, 0.10);
        }
        assert!(b.peak_hold_db < -10.0);
        assert!(b.rms_db <= -55.0);
    }

    #[test]
    fn format_db_readout_handles_silence_and_values() {
        assert_eq!(format_db_readout(-60.0), "—");
        assert_eq!(format_db_readout(f32::NAN), "—");
        assert_eq!(format_db_readout(-18.2), "-18 dB");
        assert_eq!(format_db_readout(0.0), "0 dB");
    }

    #[test]
    fn suppression_delta_db_reports_only_active_meaningful_reduction() {
        assert_eq!(suppression_delta_db(-20.0, -34.0, true), Some(14.0));
        assert_eq!(suppression_delta_db(-20.0, -34.0, false), None);
        assert_eq!(suppression_delta_db(-58.0, -60.0, true), None);
        assert_eq!(suppression_delta_db(-20.0, -19.0, true), None);
    }

    #[test]
    fn truncate_helpers_shorten_long_names_cleanly() {
        assert_eq!(truncate_end("MacBook Mic", 20), "MacBook Mic");
        assert_eq!(
            truncate_end("Shure MV7+ USB Microphone", 14),
            "Shure MV7+ US…"
        );
        assert!(truncate_middle("Ben's AirPods Pro (Hands-Free)", 18).contains('…'));
        assert!(
            truncate_middle("Ben's AirPods Pro (Hands-Free)", 18)
                .chars()
                .count()
                <= 18
        );
    }
}
