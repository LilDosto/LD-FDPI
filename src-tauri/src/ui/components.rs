//! Shared architectural UI primitives (monogram, modern switch, matte buttons, cards, rails).

use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, BoxShadow, ClickEvent, Div, FontWeight, Hsla, InteractiveElement, ParentElement,
    SharedString, Stateful, StatefulInteractiveElement, Styled, Window, div, px, rgb, rgba,
};
use gpui_component::Icon;
use gpui_kit_assets::IconName;

use super::theme;

/// Crisp Lucide vector icon sized and tinted for the dark matte design system.
pub fn ui_icon(icon: IconName, sz: f32, color: Hsla) -> Icon {
    Icon::default()
        .path(icon.path())
        .w(px(sz))
        .h(px(sz))
        .text_color(color)
}

/// Custom geometric LD FDPI monogram icon (crosshair shield + luminous core node).
pub fn ld_monogram(size: f32) -> Div {
    let radius = (size * 0.27).round();
    let arm_len = (size * 0.54).round();
    let stroke = (size * 0.085).max(1.5);
    let core = (size * 0.22).max(5.0);
    let inset_ring = (size * 0.68).round();

    div()
        .relative()
        .w(px(size))
        .h(px(size))
        .rounded(px(radius))
        .bg(rgb(0x0D182C))
        .border_1()
        .border_color(rgba(0x38BDF84D))
        .shadow(vec![
            BoxShadow::new(px(0.), px(1.), rgba(0xFFFFFF18).into()).inset(),
            BoxShadow::new(px(0.), px(4.), rgba(0x03112288).into()).blur_radius(px(10.)),
        ])
        .flex()
        .items_center()
        .justify_center()
        // Subtle inner precision frame
        .child(
            div()
                .absolute()
                .w(px(inset_ring))
                .h(px(inset_ring))
                .rounded(px((inset_ring * 0.28).round()))
                .border_1()
                .border_color(rgba(0x38BDF824)),
        )
        // Vertical bar
        .child(
            div()
                .absolute()
                .w(px(stroke))
                .h(px(arm_len))
                .rounded_full()
                .bg(rgba(0xE2E8F0D8)),
        )
        // Horizontal bar
        .child(
            div()
                .absolute()
                .w(px(arm_len))
                .h(px(stroke))
                .rounded_full()
                .bg(rgba(0x38BDF8E0)),
        )
        // Luminous core node
        .child(
            div()
                .w(px(core))
                .h(px(core))
                .rounded_full()
                .bg(rgb(0x22D3EE))
                .border_1()
                .border_color(rgb(0xE0F2FE))
                .shadow(vec![BoxShadow::new(px(0.), px(0.), rgba(0x22D3EEAA).into())
                    .blur_radius(px(6.))]),
        )
}

/// Unified modern toggle switch:
/// - Off: `#1E293B` track + crisp `#94A3B8` silver thumb
/// - On: `#10B981` emerald track + bright `#FFFFFF` thumb + subtle inner shadow
pub fn modern_switch(
    id: impl Into<SharedString>,
    checked: bool,
    disabled: bool,
    on_toggle: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let track_bg = if checked {
        theme::switch_on_track()
    } else {
        theme::switch_off_track()
    };
    let track_border = if checked {
        theme::switch_on_border()
    } else {
        theme::border_button()
    };
    let thumb_bg = if checked {
        rgb(0xFFFFFF)
    } else {
        rgb(0x94A3B8)
    };
    let next_val = !checked;

    div()
        .id(id.into())
        .w(px(40.))
        .h(px(22.))
        .p(px(2.))
        .rounded_full()
        .bg(track_bg)
        .border_1()
        .border_color(track_border)
        .shadow(vec![
            BoxShadow::new(px(0.), px(1.), rgba(0x00000059).into())
                .blur_radius(px(3.))
                .inset(),
        ])
        .flex()
        .flex_row()
        .items_center()
        .when(checked, |el| el.justify_end())
        .when(!checked, |el| el.justify_start())
        .when(disabled, |el| el.opacity(0.45))
        .when(!disabled, |el| {
            el.cursor_pointer()
                .hover(|s| {
                    s.border_color(if checked {
                        Hsla::from(rgba(0x6EE7B7AA))
                    } else {
                        theme::border_button_hover()
                    })
                })
                .on_click(move |_ev, window, cx| {
                    on_toggle(&next_val, window, cx);
                })
        })
        .child(
            div()
                .w(px(16.))
                .h(px(16.))
                .rounded_full()
                .bg(thumb_bg)
                .shadow(vec![
                    BoxShadow::new(px(0.), px(1.), rgba(0x00000066).into()).blur_radius(px(3.)),
                ]),
        )
}

/// Elevated matte surface card (`#111A2E`, 1px crisp border, soft top highlight & drop shadow).
pub fn surface_card() -> Div {
    div()
        .w_full()
        .rounded_xl()
        .bg(theme::bg_card())
        .border_1()
        .border_color(theme::border_subtle())
        .shadow(theme::card_shadows())
        .overflow_hidden()
        .flex()
        .flex_col()
}

/// Refined uppercase section header (`10.5px`, slate-blue, generous tracking feel).
pub fn section_header(label: &'static str) -> Div {
    div()
        .px_3()
        .pt_2p5()
        .pb_1p5()
        .text_size(px(10.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme::text_section())
        .child(SharedString::from(label))
}

/// Thin internal hairline divider (`rgba(255,255,255,0.05)`).
pub fn hairline() -> Div {
    div().h(px(1.)).w_full().bg(theme::border_divider())
}

/// Dark recessed rail container for category tabs & segmented controls.
pub fn segmented_rail() -> Div {
    div()
        .w_full()
        .p(px(3.))
        .rounded_xl()
        .bg(theme::bg_rail())
        .border_1()
        .border_color(rgba(0xFFFFFF0F))
        .shadow(theme::terminal_shadows())
        .flex()
        .flex_row()
        .gap(px(3.))
}

/// Active/inactive pill button inside a `segmented_rail()`.
pub fn rail_pill(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    active: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id.into())
        .flex_1()
        .h(px(28.))
        .px_2()
        .rounded_lg()
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(11.))
        .font_weight(if active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .text_color(if active {
            theme::text_primary()
        } else {
            theme::text_muted()
        })
        .when(active, |el| {
            el.bg(theme::bg_elevated())
                .border_1()
                .border_color(theme::sky_pill_border())
                .shadow(theme::pill_shadows())
        })
        .when(!active, |el| {
            el.border_1()
                .border_color(gpui::transparent_black())
                .hover(|s| s.bg(theme::bg_row_hover()).text_color(theme::text_secondary()))
        })
        .cursor_pointer()
        .on_click(on_click)
        .child(label.into())
}

/// Equalized secondary matte button (`#111A2E`, 1px border, subtle top highlight, hover glow).
pub fn matte_button(
    id: impl Into<SharedString>,
    icon: Option<(IconName, Hsla)>,
    label: impl Into<SharedString>,
    disabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id.into())
        .w_full()
        .h(px(34.))
        .px_3()
        .rounded_xl()
        .bg(theme::bg_card())
        .border_1()
        .border_color(theme::border_button())
        .shadow(theme::button_shadows())
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .gap_1p5()
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme::text_primary())
        .when(disabled, |el| el.opacity(0.5))
        .when(!disabled, |el| {
            el.cursor_pointer()
                .hover(|s| {
                    s.bg(theme::bg_button_hover())
                        .border_color(theme::border_button_hover())
                })
                .active(|s| s.bg(theme::bg_button_active()))
                .on_click(on_click)
        })
        .when_some(icon, |el, (name, color)| el.child(ui_icon(name, 14., color)))
        .child(label.into())
}

/// Compact matte icon-only or short toolbar button (`h=28px`).
pub fn compact_button(
    id: impl Into<SharedString>,
    icon: Option<(IconName, Hsla)>,
    label: Option<&'static str>,
    disabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id.into())
        .h(px(28.))
        .px_2p5()
        .rounded_lg()
        .bg(theme::bg_card())
        .border_1()
        .border_color(theme::border_button())
        .shadow(theme::button_shadows())
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .gap_1p5()
        .text_size(px(11.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme::text_secondary())
        .when(disabled, |el| el.opacity(0.5))
        .when(!disabled, |el| {
            el.cursor_pointer()
                .hover(|s| {
                    s.bg(theme::bg_button_hover())
                        .border_color(theme::border_button_hover())
                        .text_color(theme::text_primary())
                })
                .active(|s| s.bg(theme::bg_button_active()))
                .on_click(on_click)
        })
        .when_some(icon, |el, (name, color)| el.child(ui_icon(name, 13., color)))
        .when_some(label, |el, txt| el.child(SharedString::from(txt)))
}

/// Primary emerald architectural action button.
pub fn primary_button(
    id: impl Into<SharedString>,
    icon: Option<IconName>,
    label: impl Into<SharedString>,
    disabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id.into())
        .w_full()
        .h(px(36.))
        .px_3()
        .rounded_xl()
        .bg(rgb(0x10B981))
        .border_1()
        .border_color(rgba(0x6EE7B770))
        .shadow(vec![
            BoxShadow::new(px(0.), px(1.), rgba(0xFFFFFF40).into()).inset(),
            BoxShadow::new(px(0.), px(4.), rgba(0x10B9813D).into()).blur_radius(px(12.)),
        ])
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .gap_1p5()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(0x031811))
        .when(disabled, |el| el.opacity(0.55))
        .when(!disabled, |el| {
            el.cursor_pointer()
                .hover(|s| s.bg(rgb(0x14CB8E)))
                .active(|s| s.bg(rgb(0x0EA572)))
                .on_click(on_click)
        })
        .when_some(icon, |el, name| {
            el.child(ui_icon(name, 14., rgb(0x031811).into()))
        })
        .child(label.into())
}

/// Matte rose danger button for destructive actions (e.g., 2-step reset).
pub fn danger_button(
    id: impl Into<SharedString>,
    icon: Option<IconName>,
    label: impl Into<SharedString>,
    armed: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id.into())
        .w_full()
        .h(px(34.))
        .px_3()
        .rounded_xl()
        .bg(if armed {
            rgba(0xE11D4840).into()
        } else {
            theme::rose_bg()
        })
        .border_1()
        .border_color(if armed {
            rgba(0xFB7185AA).into()
        } else {
            theme::rose_border()
        })
        .shadow(theme::button_shadows())
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .gap_1p5()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme::rose_text())
        .cursor_pointer()
        .hover(|s| {
            s.bg(rgba(0xF43F5E30))
                .border_color(rgba(0xFB718599))
        })
        .active(|s| s.bg(rgba(0xE11D4838)))
        .on_click(on_click)
        .when_some(icon, |el, name| el.child(ui_icon(name, 13., theme::rose_text())))
        .child(label.into())
}

/// Square rounded icon badge for cards & rows.
pub fn icon_badge(
    icon: IconName,
    box_size: f32,
    icon_size: f32,
    bg: Hsla,
    border: Hsla,
    color: Hsla,
) -> Div {
    div()
        .w(px(box_size))
        .h(px(box_size))
        .rounded_lg()
        .bg(bg)
        .border_1()
        .border_color(border)
        .flex()
        .items_center()
        .justify_center()
        .child(ui_icon(icon, icon_size, color))
}

/// Monospace dark terminal box (`#080E1A`, 1px border, subtle inner shadow).
pub fn terminal_box() -> Div {
    div()
        .w_full()
        .rounded_lg()
        .bg(theme::bg_terminal())
        .border_1()
        .border_color(theme::border_subtle())
        .shadow(theme::terminal_shadows())
}
