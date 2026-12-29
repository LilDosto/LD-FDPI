//! Home view: centered Hero Orb, 3-row quick toggle card, equal-width Test + Repair buttons.

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, px, rgba,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::switch::Switch;
use gpui_component::Disableable;
use gpui_kit_assets::IconName;

use super::i18n::{self, Lang};
use super::theme;
use super::{LdFdpiApp, SettingsTab, Tab, ui_icon};

pub fn render_home(app: &LdFdpiApp, lang: Lang, cx: &mut Context<LdFdpiApp>) -> AnyElement {
    let t = i18n::copy(lang);
    let snap = &app.snapshot;
    let status = &snap.status;
    let cfg = &snap.config;
    let connected = status.is_connected;
    let connecting = status.connecting || app.connecting_ui;
    let busy = app.in_flight_action || connecting;

    let (orb_border, orb_ring, orb_bg, orb_icon, orb_icon_color, orb_label, orb_label_color) =
        if connecting {
            (
                theme::amber_border(),
                gpui::Hsla::from(rgba(0xF59E0B18)),
                theme::amber_bg(),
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
                theme::emerald_border(),
                gpui::Hsla::from(rgba(0x10B9811A)),
                theme::emerald_bg(),
                IconName::ShieldCheck,
                theme::emerald_text(),
                t.action_disconnect,
                theme::emerald_text(),
            )
        } else {
            (
                theme::border_strong(),
                gpui::Hsla::from(rgba(0x22D3EE0D)),
                theme::bg_card(),
                IconName::Power,
                theme::cyan(),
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

    let orb = div()
        .id("hero-orb")
        .w(px(164.))
        .h(px(164.))
        .rounded_full()
        .bg(orb_ring)
        .border_1()
        .border_color(rgba(0xFFFFFF0A))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .when(!busy, |el| el.hover(|s| s.opacity(0.92)))
        .on_click(cx.listener(|this, _ev, _window, cx| {
            this.toggle_connection(cx);
        }))
        .child(
            div()
                .w(px(140.))
                .h(px(140.))
                .rounded_full()
                .bg(orb_bg)
                .border_2()
                .border_color(orb_border)
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_2()
                .child(ui_icon(orb_icon, 36., orb_icon_color))
                .child(
                    div()
                        .text_xs()
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(orb_label_color)
                        .child(SharedString::from(orb_label)),
                ),
        );

    let toggle_card = div()
        .w_full()
        .rounded_xl()
        .bg(theme::bg_card())
        .border_1()
        .border_color(theme::border_subtle())
        .overflow_hidden()
        .flex()
        .flex_col()
        .child(home_toggle_row(
            "home-toggle-game",
            IconName::Gamepad2,
            t.toggle_game,
            t.toggle_game_desc,
            game_badge,
            game_mode,
            busy,
            cx.listener(|this, checked: &bool, _window, cx| {
                this.set_game_mode(*checked, cx);
            }),
        ))
        .child(div().h(px(1.)).w_full().bg(theme::border_subtle()))
        .child(home_toggle_row(
            "home-toggle-compat",
            IconName::Globe,
            t.toggle_compat,
            t.toggle_compat_desc,
            None,
            compat_mode,
            busy,
            cx.listener(|this, checked: &bool, _window, cx| {
                this.set_compat_mode(*checked, cx);
            }),
        ))
        .child(div().h(px(1.)).w_full().bg(theme::border_subtle()))
        .child(home_toggle_row(
            "home-toggle-store",
            IconName::Store,
            t.toggle_store,
            t.toggle_store_desc,
            None,
            store_mode,
            app.uwp_busy,
            cx.listener(|this, checked: &bool, _window, cx| {
                this.set_uwp_loopback(*checked, cx);
            }),
        ));

    let action_row = div()
        .w_full()
        .flex()
        .flex_row()
        .gap_2()
        .child(
            div().flex_1().child(
                Button::new("home-btn-test")
                    .w_full()
                    .outline()
                    .icon(ui_icon(IconName::Activity, 15., theme::cyan()))
                    .label(t.action_test)
                    .disabled(app.verify_busy)
                    .on_click(cx.listener(|this, _ev, _window, cx| {
                        this.run_verify_connectivity(cx);
                    })),
            ),
        )
        .child(
            div().flex_1().child(
                Button::new("home-btn-repair")
                    .w_full()
                    .secondary()
                    .icon(ui_icon(IconName::Wrench, 15., theme::emerald_text()))
                    .label(t.action_repair_short)
                    .on_click(cx.listener(|this, _ev, _window, cx| {
                        this.active_tab = Tab::Settings;
                        this.settings_tab = SettingsTab::Repair;
                        cx.notify();
                    })),
            ),
        );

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
                .gap_3()
                .child(orb)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_1()
                        .child(
                            div()
                                .text_xl()
                                .font_weight(gpui::FontWeight::BOLD)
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
    title: &'static str,
    desc: &'static str,
    badge: Option<(&'static str, bool)>,
    checked: bool,
    disabled: bool,
    on_click: impl Fn(&bool, &mut gpui::Window, &mut gpui::App) + 'static,
) -> gpui::Div {
    let icon_color = if checked {
        theme::cyan()
    } else {
        theme::text_muted()
    };

    let mut title_row = div().flex().flex_row().items_center().gap_1p5().child(
        div()
            .text_sm()
            .font_weight(gpui::FontWeight::SEMIBOLD)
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
                    theme::cyan_border()
                })
                .bg(if is_emerald {
                    theme::emerald_bg()
                } else {
                    theme::cyan_bg()
                })
                .text_color(if is_emerald {
                    theme::emerald_text()
                } else {
                    theme::cyan()
                })
                .text_size(px(10.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(SharedString::from(badge_text)),
        );
    }

    div()
        .w_full()
        .px_3()
        .py_2p5()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_2p5()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_row()
                .items_center()
                .gap_2p5()
                .child(
                    div()
                        .w(px(30.))
                        .h(px(30.))
                        .rounded_lg()
                        .bg(if checked {
                            theme::cyan_bg()
                        } else {
                            theme::bg_elevated()
                        })
                        .border_1()
                        .border_color(if checked {
                            theme::cyan_border()
                        } else {
                            theme::border_subtle()
                        })
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(ui_icon(icon, 16., icon_color)),
                )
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
        .child(
            Switch::new(id)
                .checked(checked)
                .disabled(disabled)
                .on_click(on_click),
        )
}
