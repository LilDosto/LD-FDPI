//! Linear / macOS Sequoia inspired dark matte design system for LD FDPI v2.0.1.

use gpui::{App, BoxShadow, Hsla, px, rgb, rgba};
use gpui_component::{Theme, ThemeMode};

// --- Surfaces ---
pub fn bg_app() -> Hsla {
    rgb(0x0B1220).into()
}

pub fn bg_surface() -> Hsla {
    rgb(0x0E1729).into()
}

pub fn bg_nav() -> Hsla {
    rgb(0x0D1526).into()
}

pub fn bg_card() -> Hsla {
    rgb(0x111A2E).into()
}

pub fn bg_card_elevated() -> Hsla {
    rgb(0x131D33).into()
}

pub fn bg_elevated() -> Hsla {
    rgb(0x162238).into()
}

pub fn bg_rail() -> Hsla {
    rgb(0x0A1120).into()
}

pub fn bg_terminal() -> Hsla {
    rgb(0x080E1A).into()
}

pub fn bg_input() -> Hsla {
    rgb(0x0E1729).into()
}

pub fn bg_row_hover() -> Hsla {
    rgba(0xFFFFFF08).into()
}

pub fn bg_button_hover() -> Hsla {
    rgb(0x17233B).into()
}

pub fn bg_button_active() -> Hsla {
    rgb(0x0E1628).into()
}

pub fn backdrop() -> Hsla {
    rgba(0x040810B8).into()
}

// --- Borders ---
pub fn border_subtle() -> Hsla {
    rgba(0xFFFFFF12).into()
}

pub fn border_divider() -> Hsla {
    rgba(0xFFFFFF0D).into()
}

pub fn border_button() -> Hsla {
    rgba(0xFFFFFF17).into()
}

pub fn border_button_hover() -> Hsla {
    rgba(0xFFFFFF2E).into()
}

pub fn border_modal() -> Hsla {
    rgba(0xFFFFFF22).into()
}

pub fn border_strong() -> Hsla {
    rgb(0x334155).into()
}

// --- Text ---
pub fn text_primary() -> Hsla {
    rgb(0xF1F5F9).into()
}

pub fn text_secondary() -> Hsla {
    rgb(0xCBD5E1).into()
}

pub fn text_muted() -> Hsla {
    rgb(0x94A3B8).into()
}

pub fn text_dim() -> Hsla {
    rgb(0x64748B).into()
}

pub fn text_section() -> Hsla {
    rgb(0x7C8DA6).into()
}

// --- Accents ---
pub fn sky() -> Hsla {
    rgb(0x38BDF8).into()
}

pub fn sky_pill_bg() -> Hsla {
    rgba(0x38BDF81A).into()
}

pub fn sky_pill_border() -> Hsla {
    rgba(0x38BDF847).into()
}

pub fn cyan() -> Hsla {
    rgb(0x22D3EE).into()
}

pub fn cyan_bg() -> Hsla {
    rgba(0x06B6D41F).into()
}

pub fn cyan_border() -> Hsla {
    rgba(0x22D3EE52).into()
}

pub fn emerald() -> Hsla {
    rgb(0x10B981).into()
}

pub fn emerald_text() -> Hsla {
    rgb(0x6EE7B7).into()
}

pub fn emerald_bg() -> Hsla {
    rgba(0x10B9811F).into()
}

pub fn emerald_border() -> Hsla {
    rgba(0x34D39966).into()
}

pub fn amber() -> Hsla {
    rgb(0xF59E0B).into()
}

pub fn amber_text() -> Hsla {
    rgb(0xFCD34D).into()
}

pub fn amber_bg() -> Hsla {
    rgba(0xF59E0B1A).into()
}

pub fn amber_border() -> Hsla {
    rgba(0xFBBF2459).into()
}

pub fn rose() -> Hsla {
    rgb(0xF43F5E).into()
}

pub fn rose_text() -> Hsla {
    rgb(0xFDA4AF).into()
}

pub fn rose_bg() -> Hsla {
    rgba(0xF43F5E1A).into()
}

pub fn rose_border() -> Hsla {
    rgba(0xFB718559).into()
}

// --- Switch Tokens ---
pub fn switch_off_track() -> Hsla {
    rgb(0x1E293B).into()
}

pub fn switch_off_thumb() -> Hsla {
    rgb(0x94A3B8).into()
}

pub fn switch_on_track() -> Hsla {
    rgb(0x10B981).into()
}

pub fn switch_on_border() -> Hsla {
    rgba(0x34D3997A).into()
}

// --- Elevation Shadows ---
pub fn card_shadows() -> Vec<BoxShadow> {
    vec![
        BoxShadow::new(px(0.), px(1.), rgba(0xFFFFFF0A).into()).inset(),
        BoxShadow::new(px(0.), px(6.), rgba(0x02061266).into())
            .blur_radius(px(18.))
            .spread_radius(px(-4.)),
    ]
}

pub fn button_shadows() -> Vec<BoxShadow> {
    vec![
        BoxShadow::new(px(0.), px(1.), rgba(0xFFFFFF0C).into()).inset(),
        BoxShadow::new(px(0.), px(2.), rgba(0x0206124A).into())
            .blur_radius(px(6.))
            .spread_radius(px(-1.)),
    ]
}

pub fn pill_shadows() -> Vec<BoxShadow> {
    vec![
        BoxShadow::new(px(0.), px(1.), rgba(0xFFFFFF10).into()).inset(),
        BoxShadow::new(px(0.), px(2.), rgba(0x02061255).into()).blur_radius(px(5.)),
    ]
}

pub fn terminal_shadows() -> Vec<BoxShadow> {
    vec![BoxShadow::new(px(0.), px(2.), rgba(0x00000059).into())
        .blur_radius(px(6.))
        .inset()]
}

pub fn modal_shadows() -> Vec<BoxShadow> {
    vec![
        BoxShadow::new(px(0.), px(1.), rgba(0xFFFFFF14).into()).inset(),
        BoxShadow::new(px(0.), px(20.), rgba(0x01040BCC).into())
            .blur_radius(px(48.))
            .spread_radius(px(-6.)),
    ]
}

pub fn toast_shadows() -> Vec<BoxShadow> {
    vec![
        BoxShadow::new(px(0.), px(1.), rgba(0xFFFFFF10).into()).inset(),
        BoxShadow::new(px(0.), px(10.), rgba(0x020612A6).into())
            .blur_radius(px(28.))
            .spread_radius(px(-4.)),
    ]
}

pub fn apply_ld_theme(cx: &mut App) {
    Theme::change(ThemeMode::Dark, None, cx);
    let theme = Theme::global_mut(cx);
    theme.background = bg_app();
    theme.foreground = text_primary();
    theme.border = border_subtle();
    theme.input = rgba(0xFFFFFF16).into();
    theme.ring = rgba(0x38BDF866).into();
    theme.caret = sky();
    theme.selection = rgba(0x38BDF838).into();
    theme.secondary = bg_card();
    theme.secondary_foreground = text_secondary();
    theme.muted = bg_surface();
    theme.muted_foreground = text_muted();
    theme.accent = bg_elevated();
    theme.accent_foreground = text_primary();
    theme.primary = emerald();
    theme.primary_foreground = rgb(0x031811).into();
    theme.danger = rose();
    theme.danger_foreground = text_primary();
    theme.success = emerald();
    theme.success_foreground = text_primary();
    theme.warning = amber();
    theme.warning_foreground = rgb(0x1F1300).into();
    theme.switch = switch_off_track();
    theme.switch_thumb = rgb(0xFFFFFF).into();
}
