//! Dark matte color palette matching LD FDPI v1.8.27 (#0B1220 / #0D1526).

use gpui::{App, Hsla, rgb, rgba};
use gpui_component::{Theme, ThemeMode};

pub fn bg_app() -> Hsla {
    rgb(0x0B1220).into()
}

pub fn bg_surface() -> Hsla {
    rgb(0x0D1526).into()
}

pub fn bg_card() -> Hsla {
    rgb(0x111B2E).into()
}

pub fn bg_elevated() -> Hsla {
    rgb(0x162238).into()
}

pub fn border_subtle() -> Hsla {
    rgba(0x1E293BFF).into()
}

pub fn border_strong() -> Hsla {
    rgba(0x334155FF).into()
}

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

pub fn cyan() -> Hsla {
    rgb(0x22D3EE).into()
}

pub fn cyan_bg() -> Hsla {
    rgba(0x06B6D424).into()
}

pub fn cyan_border() -> Hsla {
    rgba(0x22D3EE66).into()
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
    rgba(0x34D39988).into()
}

pub fn amber() -> Hsla {
    rgb(0xF59E0B).into()
}

pub fn amber_text() -> Hsla {
    rgb(0xFCD34D).into()
}

pub fn amber_bg() -> Hsla {
    rgba(0xF59E0B1E).into()
}

pub fn amber_border() -> Hsla {
    rgba(0xFBBF2466).into()
}

pub fn rose() -> Hsla {
    rgb(0xF43F5E).into()
}

pub fn rose_text() -> Hsla {
    rgb(0xFDA4AF).into()
}

pub fn rose_bg() -> Hsla {
    rgba(0xF43F5E1E).into()
}

pub fn rose_border() -> Hsla {
    rgba(0xFB718566).into()
}

pub fn apply_ld_theme(cx: &mut App) {
    Theme::change(ThemeMode::Dark, None, cx);
    let theme = Theme::global_mut(cx);
    theme.background = bg_app();
    theme.foreground = text_primary();
    theme.border = border_subtle();
    theme.input = border_strong();
    theme.secondary = bg_card();
    theme.secondary_foreground = text_secondary();
    theme.muted = bg_surface();
    theme.muted_foreground = text_muted();
    theme.accent = bg_elevated();
    theme.accent_foreground = text_primary();
    theme.primary = cyan();
    theme.primary_foreground = rgb(0x04101D).into();
    theme.danger = rose();
    theme.danger_foreground = text_primary();
    theme.success = emerald();
    theme.success_foreground = text_primary();
    theme.warning = amber();
    theme.warning_foreground = rgb(0x1F1300).into();
    theme.switch = rgb(0x334155).into();
    theme.switch_thumb = rgb(0xFFFFFF).into();
}
