//! Home view: atmospheric ambient glow, 3-layer architectural Hero Orb,
//! elevated 3-row quick toggle card, equalized matte Test + Repair buttons.

use std::time::Duration;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    Animation, AnimationExt, AnyElement, BoxShadow, Context, FontWeight, Hsla,
    InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement,
    Styled, div, pulsating_between, px, rgb, rgba,
};
use gpui_kit_assets::IconName;

use super::components::{hairline, icon_badge, matte_button, modern_switch, surface_card, ui_icon};
use super::i18n::{self, Lang};
use super::theme;
use super::{LdFdpiApp, SettingsTab, Tab};

pub fn render_home(app: &LdFdpiApp, lang: Lang, cx: &mut Context<LdFdpiApp>) -> AnyElement {
    let t = i18n::copy(lang);
    let snap = &app.snapshot;
    let status = &snap.status;
    let cfg = &snap.config;
    let connected = status.is_connected;
    let connecting = status.connecting || app.connecting_ui;
    let has_error = status.last_error.as_deref().is_some_and(|s| !s.is_empty());
    let busy = app.in_flight_action || connecting;

    let (
        ambient_color,
        outer_ring_border,
        orb_border,
        orb_hover_border,
        orb_bg,
        orb_glow,
        orb_icon,
        orb_icon_color,
        orb_label,
        orb_label_color,
    ): (Hsla, Hsla, Hsla, Hsla, Hsla, Hsla, IconName, Hsla, &'static str, Hsla) = if connecting {
        (
            rgba(0xF59E0B1A).into(),
            rgba(0xF59E0B55).into(),
            rgba(0xFBBF2488).into(),
            rgba(0xFDE68AAA).into(),
            rgb(0x16171F).into(),
            rgba(0xF59E0B33).into(),
            IconName::RefreshCw,
            theme::amber_text(),
            if cfg.auto_connect && !app.manual_connect_started {
                t.status_auto_connecting
            } else {
                t.status_connecting
            },
            theme::amber_text(),
        )
    } else if connected {
        (
            rgba(0x10B9811A).into(),
            rgba(0x10B98159).into(),
            rgba(0x34D3998C).into(),
            rgba(0x6EE7B7BF).into(),
            rgb(0x0D1E22).into(),
            rgba(0x10B98133).into(),
            IconName::ShieldCheck,
            theme::emerald_text(),
            t.action_disconnect,
            theme::emerald_text(),
        )
    } else if has_error {
        (
            rgba(0xF43F5E16).into(),
            rgba(0xF43F5E40).into(),
            rgba(0xFB718566).into(),
            rgba(0xFDA4AF99).into(),
            rgb(0x161322).into(),
            rgba(0xF43F5E24).into(),
            IconName::Power,
            theme::rose_text(),
            t.action_connect,
            theme::text_primary(),
        )
    } else {
        (
            rgba(0x38BDF812).into(),
            rgba(0x38BDF82E).into(),
            rgba(0xFFFFFF24).into(),
            rgba(0x38BDF870).into(),
            rgb(0x101A2E).into(),
            rgba(0x38BDF81C).into(),
            IconName::Power,
            theme::sky(),
            t.action_connect,
            theme::text_primary(),
        )
    };

    let status_title = if connecting {
        t.status_connecting
    } else if connected {
        t.status_connected
    } else {
        t.status_disconnected
    };

    let status_sub = if connected {
        t.hero_connected_sub
    } else {
        t.hero_disconnected_sub
    };

    // Layer 1: Wide soft ambient glow behind the orb
    let ambient_layer = div()
        .absolute()
        .w(px(196.))
        .h(px(196.))
        .rounded_full()
        .bg(rgba(0x00000000))
        .shadow(vec![
            BoxShadow::new(px(0.), px(0.), ambient_color)
                .blur_radius(px(72.))
                .spread_radius(px(18.)),
        ]);

    // Layer 2: Outer breathing architectural ring
    let base_outer_ring = div()
        .w(px(178.))
        .h(px(178.))
        .rounded_full()
        .border_1()
        .border_color(outer_ring_border)
        .bg(rgba(0xFFFFFF03));

    let outer_ring: AnyElement = if connecting {
        base_outer_ring
            .with_animation(
                "orb-ring-connecting",
                Animation::new(Duration::from_millis(1000))
                    .repeat()
                    .with_easing(pulsating_between(0.28, 1.0)),
                |el, delta| el.opacity(delta),
            )
            .into_any_element()
    } else if connected {
        base_outer_ring
            .with_animation(
                "orb-ring-connected",
                Animation::new(Duration::from_millis(2800))
                    .repeat()
                    .with_easing(pulsating_between(0.38, 1.0)),
                |el, delta| el.opacity(delta),
            )
            .into_any_element()
    } else {
        base_outer_ring.into_any_element()
    };

    // Layer 3: Middle matte/glass housing + inner icon & crisp typography
    let orb_core = div()
        .id("hero-orb")
        .absolute()
        .w(px(148.))
        .h(px(148.))
        .rounded_full()
        .bg(orb_bg)
        .border_2()
        .border_color(orb_border)
        .shadow(vec![
            // Subtle glass top highlight
            BoxShadow::new(px(0.), px(1.), rgba(0xFFFFFF1C).into())
                .blur_radius(px(1.))
                .inset(),
            // Soft inner bottom depth
            BoxShadow::new(px(0.), px(-4.), rgba(0x00000044).into())
                .blur_radius(px(12.))
                .inset(),
            // Colored aura
            BoxShadow::new(px(0.), px(0.), orb_glow)
                .blur_radius(px(28.))
                .spread_radius(px(2.)),
            // Grounding drop shadow
            BoxShadow::new(px(0.), px(12.), rgba(0x02061288).into())
                .blur_radius(px(28.))
                .spread_radius(px(-6.)),
        ])
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_2p5()
        .when(!busy, |el| {
            el.cursor_pointer()
                .hover(move |s| s.border_color(orb_hover_border).bg(rgb(0x132238)))
                .active(|s| s.opacity(0.90))
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _ev, _window, cx| {
                        cx.stop_propagation();
                        this.toggle_connection(cx);
                    }),
                )
        })
        .child(
            div()
                .w(px(124.))
                .h(px(124.))
                .rounded_full()
                .border_1()
                .border_color(rgba(0xFFFFFF0D))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_2()
                .child(ui_icon(orb_icon, 36., orb_icon_color))
                .child(
                    div()
                        .text_size(px(11.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(orb_label_color)
                        .child(SharedString::from(orb_label)),
                ),
        );

    let orb_stack = div()
        .relative()
        .w(px(200.))
        .h(px(200.))
        .flex()
        .items_center()
        .justify_center()
        .child(ambient_layer)
        .child(outer_ring)
        .child(orb_core);

    let game_mode = cfg.connection_mode == "game";
    let compat_mode = cfg.quic_block;
    let store_mode = cfg.uwp_loopback;

    let game_badge: Option<(&'static str, bool)> = if connected && game_mode {
        if status.tun_active {
            Some((t.tun_badge, true))
        } else {
            Some((t.proxy_badge, false))
        }
    } else {
        None
    };

    let toggle_card = surface_card()
        .child(home_toggle_row(
            "home-toggle-game",
            IconName::Gamepad2,
            theme::emerald(),
            theme::emerald_bg(),
            theme::emerald_border(),
            t.toggle_game,
            t.toggle_game_desc,
            game_badge,
            game_mode,
            busy,
            cx.listener(|this, checked: &bool, _window, cx| {
                this.set_game_mode(*checked, cx);
            }),
        ))
        .child(hairline())
        .child(home_toggle_row(
            "home-toggle-compat",
            IconName::Globe,
            theme::sky(),
            theme::sky_pill_bg(),
            theme::sky_pill_border(),
            t.toggle_compat,
            t.toggle_compat_desc,
            None,
            compat_mode,
            busy,
            cx.listener(|this, checked: &bool, _window, cx| {
                this.set_compat_mode(*checked, cx);
            }),
        ))
        .child(hairline())
        .child(home_toggle_row(
            "home-toggle-store",
            IconName::Store,
            theme::cyan(),
            theme::cyan_bg(),
            theme::cyan_border(),
            t.toggle_store,
            t.toggle_store_desc,
            None,
            store_mode,
            app.uwp_busy,
            cx.listener(|this, checked: &bool, _window, cx| {
                this.set_uwp_loopback(*checked, cx);
            }),
        ));

    // Equalized matte buttons — only icon tint differs
    let action_row = div()
        .w_full()
        .flex()
        .flex_row()
        .gap_2()
        .child(div().flex_1().child(matte_button(
            "home-btn-test",
            Some((IconName::Activity, theme::cyan())),
            t.action_test,
            app.verify_busy,
            cx.listener(|this, _ev, _window, cx| {
                this.run_verify_connectivity(cx);
            }),
        )))
        .child(div().flex_1().child(matte_button(
            "home-btn-repair",
            Some((IconName::Wrench, theme::amber_text())),
            t.action_repair_short,
            false,
            cx.listener(|this, _ev, _window, cx| {
                this.active_tab = Tab::Settings;
                this.settings_tab = SettingsTab::Repair;
                cx.notify();
            }),
        )));

    div()
        .size_full()
        .px_4()
        .py_3()
        .flex()
        .flex_col()
        .justify_between()
        .gap_3()
        .child(
            div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_2()
                .child(orb_stack)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_1()
                        .child(
                            div()
                                .text_size(px(21.))
                                .font_weight(FontWeight::BOLD)
                                .text_color(theme::text_primary())
                                .child(SharedString::from(status_title)),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme::text_muted())
                                .text_center()
                                .child(SharedString::from(status_sub)),
                        ),
                ),
        )
        .child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap_2p5()
                .child(toggle_card)
                .child(action_row),
        )
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn home_toggle_row(
    id: &'static str,
    icon: IconName,
    accent: Hsla,
    accent_bg: Hsla,
    accent_border: Hsla,
    title: &'static str,
    desc: &'static str,
    badge: Option<(&'static str, bool)>,
    checked: bool,
    disabled: bool,
    on_toggle: impl Fn(&bool, &mut gpui::Window, &mut gpui::App) + 'static,
) -> gpui::Stateful<gpui::Div> {
    let mut title_row = div().flex().flex_row().items_center().gap_1p5().child(
        div()
            .text_size(px(13.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(theme::text_primary())
            .truncate()
            .child(SharedString::from(title)),
    );
    if let Some((badge_text, is_emerald)) = badge {
        title_row = title_row.child(
            div()
                .px_1p5()
                .py(px(1.))
                .rounded_md()
                .border_1()
                .border_color(if is_emerald {
                    theme::emerald_border()
                } else {
                    theme::sky_pill_border()
                })
                .bg(if is_emerald {
                    theme::emerald_bg()
                } else {
                    theme::sky_pill_bg()
                })
                .text_color(if is_emerald {
                    theme::emerald_text()
                } else {
                    theme::sky()
                })
                .text_size(px(9.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(SharedString::from(badge_text)),
        );
    }

    div()
        .id(SharedString::from(format!("row-{id}")))
        .w_full()
        .px_3()
        .py_2p5()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_2p5()
        .hover(|s| s.bg(theme::bg_row_hover()))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_row()
                .items_center()
                .gap_2p5()
                .child(icon_badge(
                    icon,
                    32.,
                    16.,
                    if checked {
                        accent_bg
                    } else {
                        theme::bg_surface()
                    },
                    if checked {
                        accent_border
                    } else {
                        theme::border_subtle()
                    },
                    if checked {
                        accent
                    } else {
                        theme::text_muted()
                    },
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(1.))
                        .child(title_row)
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(theme::text_muted())
                                .truncate()
                                .child(SharedString::from(desc)),
                        ),
                ),
        )
        .child(modern_switch(id, checked, disabled, on_toggle))
}
