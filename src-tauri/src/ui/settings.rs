//! Settings tab: dark search bar, recessed 4-tab rail, refined uppercase section headers,
//! unified modern switches & segmented controls, terminal repair/CLI blocks.

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, ClipboardItem, Context, FontWeight, InteractiveElement, IntoElement,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, div, px,
};
use gpui_component::input::Input;
use gpui_kit_assets::IconName;

use crate::core;
use crate::engine;

use super::components::{
    compact_button, danger_button, hairline, icon_badge, matte_button, modern_switch,
    primary_button, rail_pill, section_header, segmented_rail, surface_card, terminal_box, ui_icon,
};
use super::i18n::{self, ISP_PROFILES, Lang};
use super::theme;
use super::{LdFdpiApp, SettingsTab, UpdateState};

pub fn render_settings(app: &LdFdpiApp, lang: Lang, cx: &mut Context<LdFdpiApp>) -> AnyElement {
    let t = i18n::copy(lang);
    let query = app
        .settings_search
        .read(cx)
        .value()
        .to_string()
        .trim()
        .to_lowercase();

    let tabs = [
        (SettingsTab::General, IconName::Settings, t.tab_general),
        (SettingsTab::Connection, IconName::Wifi, t.tab_connection),
        (SettingsTab::Repair, IconName::ShieldCheck, t.tab_repair),
        (SettingsTab::Advanced, IconName::SlidersHorizontal, t.tab_advanced),
    ];

    let mut tab_rail = segmented_rail();
    for (tab, icon, label) in tabs {
        let active = app.settings_tab == tab;
        tab_rail = tab_rail.child(
            div()
                .id(SharedString::from(format!("settings-tab-{label}")))
                .flex_1()
                .py_1p5()
                .px_1()
                .rounded_lg()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_0p5()
                .cursor_pointer()
                .when(active, |el| {
                    el.bg(theme::bg_elevated())
                        .border_1()
                        .border_color(theme::sky_pill_border())
                        .shadow(theme::pill_shadows())
                })
                .when(!active, |el| {
                    el.border_1()
                        .border_color(gpui::transparent_black())
                        .hover(|s| s.bg(theme::bg_row_hover()))
                })
                .on_click(cx.listener(move |this, _ev, _window, cx| {
                    this.settings_tab = tab;
                    this.reset_confirm_pending = false;
                    cx.notify();
                }))
                .child(ui_icon(
                    icon,
                    14.,
                    if active {
                        theme::sky()
                    } else {
                        theme::text_muted()
                    },
                ))
                .child(
                    div()
                        .text_size(px(10.))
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
                        .child(SharedString::from(label)),
                ),
        );
    }

    let body: AnyElement = if !query.is_empty() {
        render_search_results(lang, &query, cx)
    } else {
        match app.settings_tab {
            SettingsTab::General => render_general(app, lang, cx),
            SettingsTab::Connection => render_connection(app, lang, cx),
            SettingsTab::Repair => render_repair(app, lang, cx),
            SettingsTab::Advanced => render_advanced(app, lang, cx),
        }
    };

    div()
        .size_full()
        .px_3()
        .py_2p5()
        .flex()
        .flex_col()
        .gap_2p5()
        .child(
            div()
                .rounded_lg()
                .bg(theme::bg_input())
                .child(
                    Input::new(&app.settings_search)
                        .h(px(34.))
                        .prefix(ui_icon(IconName::Search, 14., theme::text_dim()))
                        .cleanable(true),
                ),
        )
        .when(query.is_empty(), |el| el.child(tab_rail))
        .child(
            div()
                .id("settings-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .pb_2()
                .child(body),
        )
        .into_any_element()
}

fn render_search_results(
    lang: Lang,
    query: &str,
    cx: &mut Context<LdFdpiApp>,
) -> AnyElement {
    let t = i18n::copy(lang);
    let hits = |title: &str, desc: &str| {
        title.to_lowercase().contains(query) || desc.to_lowercase().contains(query)
    };

    let entries: Vec<(&'static str, &'static str, SettingsTab)> = vec![
        (t.auto_start, t.auto_start_desc, SettingsTab::General),
        (t.auto_connect, t.auto_connect_desc, SettingsTab::General),
        (t.minimize_to_tray, t.minimize_to_tray_desc, SettingsTab::General),
        (t.language, t.language_desc, SettingsTab::General),
        (t.wizard, t.wizard_desc, SettingsTab::General),
        (t.update_title, t.update_check, SettingsTab::General),
        (t.isp_label, t.isp_desc, SettingsTab::Connection),
        (t.power_title, t.power_desc, SettingsTab::Connection),
        (t.compat_long, t.compat_long_desc, SettingsTab::Connection),
        (t.power_auto, t.power_auto_desc, SettingsTab::Connection),
        (t.dns_title, t.dns_desc, SettingsTab::Connection),
        (t.toggle_game, t.game_long_desc, SettingsTab::Connection),
        (t.store_long, t.store_long_desc, SettingsTab::Connection),
        (t.captive_title, t.captive_desc, SettingsTab::Connection),
        (t.repair_title, t.repair_desc, SettingsTab::Repair),
        (t.repair_report, t.repair_report_desc, SettingsTab::Repair),
        (t.repair_diag, t.repair_diag_desc, SettingsTab::Repair),
        (t.adv_chunk, t.adv_chunk_desc, SettingsTab::Advanced),
        (t.adv_ports, t.adv_cli, SettingsTab::Advanced),
        (t.adv_backup, t.adv_reset, SettingsTab::Advanced),
    ];

    let mut list = div().w_full().flex().flex_col().gap_1p5();
    let mut found = 0usize;
    for (title, desc, target) in entries {
        if !hits(title, desc) {
            continue;
        }
        found += 1;
        let tab_label = match target {
            SettingsTab::General => t.tab_general,
            SettingsTab::Connection => t.tab_connection,
            SettingsTab::Repair => t.tab_repair,
            SettingsTab::Advanced => t.tab_advanced,
        };
        list = list.child(
            div()
                .id(SharedString::from(format!("search-hit-{title}")))
                .w_full()
                .px_3()
                .py_2()
                .rounded_xl()
                .bg(theme::bg_card())
                .border_1()
                .border_color(theme::border_subtle())
                .shadow(theme::button_shadows())
                .cursor_pointer()
                .hover(|s| {
                    s.bg(theme::bg_card_elevated())
                        .border_color(theme::border_button_hover())
                })
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .on_click(cx.listener(move |this, _ev, window, cx| {
                    this.settings_tab = target;
                    this.settings_search.update(cx, |s, cx| {
                        s.set_value("", window, cx);
                    });
                    cx.notify();
                }))
                .child(row_text(title, desc))
                .child(
                    div()
                        .px_2()
                        .py(px(2.))
                        .rounded_md()
                        .bg(theme::sky_pill_bg())
                        .border_1()
                        .border_color(theme::sky_pill_border())
                        .text_size(px(10.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme::sky())
                        .child(SharedString::from(tab_label)),
                ),
        );
    }

    if found == 0 {
        list = list.child(
            div()
                .py_10()
                .flex()
                .flex_col()
                .items_center()
                .gap_1p5()
                .child(ui_icon(IconName::Search, 20., theme::text_dim()))
                .child(
                    div()
                        .text_xs()
                        .text_color(theme::text_dim())
                        .text_center()
                        .child(SharedString::from(if lang.is_tr() {
                            "Eşleşen ayar bulunamadı."
                        } else {
                            "No matching settings found."
                        })),
                ),
        );
    }

    list.into_any_element()
}

fn render_general(app: &LdFdpiApp, lang: Lang, cx: &mut Context<LdFdpiApp>) -> AnyElement {
    let t = i18n::copy(lang);
    let cfg = &app.snapshot.config;

    let startup_card = surface_card()
        .child(section_header(t.group_startup))
        .child(switch_row(
            "set-auto-start",
            t.auto_start,
            t.auto_start_desc,
            cfg.auto_start,
            false,
            cx.listener(|this, checked: &bool, _window, cx| {
                let val = *checked;
                this.mutate_config(move |c| c.auto_start = val, false, cx);
            }),
        ))
        .child(hairline())
        .child(switch_row(
            "set-auto-connect",
            t.auto_connect,
            t.auto_connect_desc,
            cfg.auto_connect,
            false,
            cx.listener(|this, checked: &bool, _window, cx| {
                let val = *checked;
                this.mutate_config(move |c| c.auto_connect = val, false, cx);
            }),
        ))
        .child(hairline())
        .child(switch_row(
            "set-minimize-tray",
            t.minimize_to_tray,
            t.minimize_to_tray_desc,
            cfg.minimize_to_tray,
            false,
            cx.listener(|this, checked: &bool, _window, cx| {
                let val = *checked;
                this.mutate_config(move |c| c.minimize_to_tray = val, false, cx);
            }),
        ));

    let lang_row = div()
        .id("row-set-lang")
        .w_full()
        .px_3()
        .py_2p5()
        .hover(|s| s.bg(theme::bg_row_hover()))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_2()
        .child(row_text(t.language, t.language_desc))
        .child(
            div().w(px(108.)).child(
                segmented_rail()
                    .child(rail_pill(
                        "lang-tr",
                        "TR",
                        lang.is_tr(),
                        cx.listener(|this, _ev, window, cx| {
                            this.change_language("tr", window, cx);
                        }),
                    ))
                    .child(rail_pill(
                        "lang-en",
                        "EN",
                        !lang.is_tr(),
                        cx.listener(|this, _ev, window, cx| {
                            this.change_language("en", window, cx);
                        }),
                    )),
            ),
        );

    let wizard_row = div()
        .id("row-set-wizard")
        .w_full()
        .px_3()
        .py_2p5()
        .hover(|s| s.bg(theme::bg_row_hover()))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_2()
        .child(row_text(t.wizard, t.wizard_desc))
        .child(compact_button(
            "set-open-wizard",
            Some((IconName::Sparkles, theme::sky())),
            Some(t.action_open),
            false,
            cx.listener(|this, _ev, _window, cx| {
                this.wizard_isp = this.snapshot.config.isp_profile.clone();
                this.show_first_run = true;
                cx.notify();
            }),
        ));

    let update_panel = render_update_panel(app, lang, cx);

    let app_card = surface_card()
        .child(section_header(t.group_app_update))
        .child(lang_row)
        .child(hairline())
        .child(wizard_row)
        .child(hairline())
        .child(update_panel);

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap_2p5()
        .child(startup_card)
        .child(app_card)
        .into_any_element()
}

fn render_update_panel(app: &LdFdpiApp, lang: Lang, cx: &mut Context<LdFdpiApp>) -> gpui::Div {
    let t = i18n::copy(lang);
    let version_line = format!("{}: v{}", t.update_current, core::APP_VERSION);

    let (status_text, status_color, button_el) = match &app.update_state {
        UpdateState::Idle => (
            version_line,
            theme::text_muted(),
            compact_button(
                "upd-check",
                Some((IconName::RefreshCw, theme::sky())),
                Some(t.update_check),
                false,
                cx.listener(|this, _ev, _window, cx| {
                    this.check_for_updates(cx);
                }),
            )
            .into_any_element(),
        ),
        UpdateState::Checking => (
            t.update_checking.to_string(),
            theme::sky(),
            compact_button(
                "upd-checking",
                Some((IconName::RefreshCw, theme::text_muted())),
                Some(t.update_checking),
                true,
                |_ev, _w, _cx| {},
            )
            .into_any_element(),
        ),
        UpdateState::UpToDate => (
            format!("{} (v{})", t.update_up_to_date, core::APP_VERSION),
            theme::emerald_text(),
            compact_button(
                "upd-recheck",
                Some((IconName::Check, theme::emerald_text())),
                Some(t.update_check),
                false,
                cx.listener(|this, _ev, _window, cx| {
                    this.check_for_updates(cx);
                }),
            )
            .into_any_element(),
        ),
        UpdateState::Available(info) => {
            let info_clone = info.clone();
            (
                format!("{}: v{}", t.update_available, info.version),
                theme::emerald_text(),
                div()
                    .w(px(130.))
                    .child(primary_button(
                        "upd-install",
                        Some(IconName::Download),
                        t.update_install,
                        false,
                        cx.listener(move |this, _ev, _window, cx| {
                            this.install_update(info_clone.clone(), cx);
                        }),
                    ))
                    .into_any_element(),
            )
        }
        UpdateState::Downloading(pct) => (
            format!("{} ({pct}%)", t.update_downloading),
            theme::amber_text(),
            compact_button(
                "upd-downloading",
                None,
                None,
                true,
                |_ev, _w, _cx| {},
            )
            .child(SharedString::from(format!("{pct}%")))
            .into_any_element(),
        ),
        UpdateState::Error(_err) => (
            t.update_failed.to_string(),
            theme::rose_text(),
            compact_button(
                "upd-retry",
                Some((IconName::RefreshCw, theme::rose_text())),
                Some(t.update_retry),
                false,
                cx.listener(|this, _ev, _window, cx| {
                    this.check_for_updates(cx);
                }),
            )
            .into_any_element(),
        ),
    };

    let progress_pct = match &app.update_state {
        UpdateState::Downloading(p) => Some(*p),
        _ => None,
    };

    div()
        .w_full()
        .px_3()
        .py_2p5()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(1.))
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme::text_primary())
                                .child(SharedString::from(t.update_title)),
                        )
                        .child(
                            div()
                                .text_size(px(10.))
                                .text_color(status_color)
                                .child(SharedString::from(status_text)),
                        ),
                )
                .child(button_el),
        )
        .when_some(progress_pct, |el, pct| {
            el.child(
                div()
                    .w_full()
                    .h(px(6.))
                    .rounded_full()
                    .bg(theme::bg_rail())
                    .border_1()
                    .border_color(theme::border_subtle())
                    .overflow_hidden()
                    .child(
                        div()
                            .h_full()
                            .w(gpui::relative((pct.min(100) as f32) / 100.0))
                            .rounded_full()
                            .bg(theme::emerald()),
                    ),
            )
        })
        .when(matches!(app.update_state, UpdateState::Error(_)), |el| {
            el.child(
                div()
                    .id("upd-fallback-link")
                    .text_size(px(10.))
                    .text_color(theme::sky())
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.85))
                    .on_click(cx.listener(|this, _ev, _window, cx| {
                        if let Err(e) = crate::updater::open_download_page() {
                            this.set_toast(e, true, cx);
                        }
                    }))
                    .child(SharedString::from("https://ttmadethat.shop/ld-fdpi")),
            )
        })
}

fn render_connection(app: &LdFdpiApp, lang: Lang, cx: &mut Context<LdFdpiApp>) -> AnyElement {
    let t = i18n::copy(lang);
    let cfg = &app.snapshot.config;
    let busy = app.in_flight_action || app.snapshot.status.connecting || app.connecting_ui;

    // 1. ISP Profile Card
    let mut isp_grid = div().w_full().flex().flex_row().flex_wrap().gap_1p5();
    for profile in ISP_PROFILES {
        let active = cfg.isp_profile == profile.id;
        let id = profile.id;
        isp_grid = isp_grid.child(option_chip(
            format!("set-isp-{id}"),
            profile.name(lang).to_string(),
            active,
            cx.listener(move |this, _ev, _window, cx| {
                this.apply_isp_profile(id, cx);
            }),
        ));
    }

    let isp_card = surface_card()
        .child(section_header(t.group_isp))
        .child(
            div()
                .w_full()
                .px_3()
                .pb_3()
                .pt_0p5()
                .flex()
                .flex_col()
                .gap_2()
                .child(row_text(t.isp_label, t.isp_desc))
                .child(isp_grid),
        );

    // 2. Access & Compatibility
    let power_row = div()
        .w_full()
        .px_3()
        .py_2p5()
        .flex()
        .flex_col()
        .gap_2()
        .child(row_text(t.power_title, t.power_desc))
        .child(
            segmented_rail()
                .child(rail_pill(
                    "pow-0",
                    t.power_turbo,
                    cfg.bypass_mode == 0,
                    cx.listener(|this, _ev, _window, cx| {
                        this.mutate_config(|c| c.bypass_mode = 0, true, cx);
                    }),
                ))
                .child(rail_pill(
                    "pow-1",
                    t.power_balanced,
                    cfg.bypass_mode == 1,
                    cx.listener(|this, _ev, _window, cx| {
                        this.mutate_config(|c| c.bypass_mode = 1, true, cx);
                    }),
                ))
                .child(rail_pill(
                    "pow-2",
                    t.power_strong,
                    cfg.bypass_mode == 2,
                    cx.listener(|this, _ev, _window, cx| {
                        this.mutate_config(|c| c.bypass_mode = 2, true, cx);
                    }),
                )),
        );

    let auto_row = div()
        .w_full()
        .px_3()
        .py_2p5()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .child(row_text(t.power_auto, t.power_auto_desc))
                .child(modern_switch(
                    "set-auto-opt",
                    cfg.auto_optimize,
                    false,
                    cx.listener(|this, checked: &bool, _window, cx| {
                        let val = *checked;
                        this.mutate_config(move |c| c.auto_optimize = val, false, cx);
                    }),
                )),
        )
        .child(matte_button(
            "set-test-bypass",
            Some((IconName::Gauge, theme::sky())),
            if app.bypass_busy {
                t.power_testing
            } else {
                t.power_test_now
            },
            app.bypass_busy || busy,
            cx.listener(|this, _ev, _window, cx| {
                this.run_auto_bypass_test(cx);
            }),
        ));

    // DoH providers (plain names, zero raw URLs)
    let providers = [
        ("auto", t.dns_auto),
        ("cloudflare", "Cloudflare"),
        ("google", "Google"),
        ("adguard", "AdGuard"),
    ];
    let mut doh_chips = div().w_full().flex().flex_row().flex_wrap().gap_1p5();
    for (id, label) in providers {
        let active = cfg.doh_provider == id;
        let lat_suffix = app
            .doh_latencies
            .get(id)
            .and_then(|o| *o)
            .map(|ms| format!(" · {ms}ms"));
        let full_label = match lat_suffix {
            Some(s) => format!("{label}{s}"),
            None => label.to_string(),
        };
        doh_chips = doh_chips.child(option_chip(
            format!("set-doh-{id}"),
            full_label,
            active,
            cx.listener(move |this, _ev, _window, cx| {
                this.mutate_config(|c| c.doh_provider = id.to_string(), true, cx);
            }),
        ));
    }

    let dns_row = div()
        .w_full()
        .px_3()
        .py_2p5()
        .flex()
        .flex_col()
        .gap_2()
        .child(row_text(t.dns_title, t.dns_desc))
        .child(doh_chips)
        .child(
            div()
                .flex()
                .flex_row()
                .gap_2()
                .child(div().flex_1().child(matte_button(
                    "set-doh-ping",
                    Some((IconName::Activity, theme::cyan())),
                    t.dns_ping,
                    app.doh_busy,
                    cx.listener(|this, _ev, _window, cx| {
                        this.run_doh_benchmark(false, cx);
                    }),
                )))
                .child(div().flex_1().child(matte_button(
                    "set-doh-fastest",
                    Some((IconName::Zap, theme::emerald_text())),
                    t.dns_fastest,
                    app.doh_busy,
                    cx.listener(|this, _ev, _window, cx| {
                        this.run_doh_benchmark(true, cx);
                    }),
                ))),
        );

    let access_card = surface_card()
        .child(section_header(t.group_access))
        .child(power_row)
        .child(hairline())
        .child(switch_row(
            "set-compat-mode",
            t.compat_long,
            t.compat_long_desc,
            cfg.quic_block,
            busy,
            cx.listener(|this, checked: &bool, _window, cx| {
                this.set_compat_mode(*checked, cx);
            }),
        ))
        .child(hairline())
        .child(auto_row)
        .child(hairline())
        .child(dns_row);

    // 3. Games & Apps
    let game_mode = cfg.connection_mode == "game";
    let games_card = surface_card()
        .child(section_header(t.group_games_apps))
        .child(switch_row(
            "set-game-mode",
            t.toggle_game,
            t.game_long_desc,
            game_mode,
            busy,
            cx.listener(|this, checked: &bool, _window, cx| {
                this.set_game_mode(*checked, cx);
            }),
        ))
        .child(hairline())
        .child(switch_row(
            "set-uwp",
            t.store_long,
            t.store_long_desc,
            cfg.uwp_loopback,
            app.uwp_busy,
            cx.listener(|this, checked: &bool, _window, cx| {
                this.set_uwp_loopback(*checked, cx);
            }),
        ))
        .child(hairline())
        .child(
            div()
                .id("row-set-captive")
                .w_full()
                .px_3()
                .py_2p5()
                .hover(|s| s.bg(theme::bg_row_hover()))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .child(row_text(t.captive_title, t.captive_desc))
                .child(compact_button(
                    "set-captive-btn",
                    Some((IconName::Wifi, theme::sky())),
                    Some(t.captive_btn),
                    app.captive_busy,
                    cx.listener(|this, _ev, _window, cx| {
                        this.run_captive_check(cx);
                    }),
                )),
        );

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap_2p5()
        .child(isp_card)
        .child(access_card)
        .child(games_card)
        .into_any_element()
}

fn render_repair(app: &LdFdpiApp, lang: Lang, cx: &mut Context<LdFdpiApp>) -> AnyElement {
    let t = i18n::copy(lang);

    let mut repair_card = surface_card()
        .p_3()
        .gap_2p5()
        .child(
            div()
                .flex()
                .flex_row()
                .items_start()
                .gap_2p5()
                .child(icon_badge(
                    IconName::Wrench,
                    34.,
                    17.,
                    theme::emerald_bg(),
                    theme::emerald_border(),
                    theme::emerald_text(),
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::BOLD)
                                .text_color(theme::text_primary())
                                .child(SharedString::from(t.repair_title)),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme::text_muted())
                                .child(SharedString::from(t.repair_desc)),
                        ),
                ),
        )
        .child(primary_button(
            "rep-full-btn",
            Some(IconName::Wrench),
            if app.repair_busy {
                t.repair_running
            } else {
                t.repair_btn
            },
            app.repair_busy,
            cx.listener(|this, _ev, _window, cx| {
                this.run_full_repair(cx);
            }),
        ));

    if let Some(report) = &app.repair_report {
        let mut steps_box = terminal_box()
            .p_2()
            .font_family("Consolas")
            .flex()
            .flex_col()
            .gap_1();
        for step in &report.steps {
            steps_box = steps_box.child(
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap_1p5()
                    .child(ui_icon(
                        if step.ok {
                            IconName::CircleCheck
                        } else {
                            IconName::CircleAlert
                        },
                        13.,
                        if step.ok {
                            theme::emerald_text()
                        } else {
                            theme::amber_text()
                        },
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(10.))
                            .text_color(theme::text_secondary())
                            .child(SharedString::from(format!("{}: {}", step.name, step.detail))),
                    ),
            );
        }
        repair_card = repair_card.child(steps_box);
    }

    repair_card = repair_card.child(
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap_1p5()
            .child(
                div()
                    .id("rep-more-toggle")
                    .w_full()
                    .px_2p5()
                    .py_2()
                    .rounded_lg()
                    .bg(theme::bg_rail())
                    .border_1()
                    .border_color(theme::border_subtle())
                    .hover(|s| {
                        s.bg(theme::bg_row_hover())
                            .border_color(theme::border_button_hover())
                    })
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _ev, _window, cx| {
                        this.repair_extra_open = !this.repair_extra_open;
                        cx.notify();
                    }))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme::text_secondary())
                            .child(SharedString::from(t.repair_more)),
                    )
                    .child(ui_icon(
                        if app.repair_extra_open {
                            IconName::ChevronDown
                        } else {
                            IconName::ChevronRight
                        },
                        14.,
                        theme::text_muted(),
                    )),
            )
            .when(app.repair_extra_open, |el| {
                el.child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .gap_2()
                        .child(div().flex_1().child(matte_button(
                            "rep-proxy-only",
                            Some((IconName::RotateCcw, theme::cyan())),
                            t.repair_proxy_only,
                            false,
                            cx.listener(|this, _ev, _window, cx| {
                                this.run_proxy_restore(cx);
                            }),
                        )))
                        .child(div().flex_1().child(matte_button(
                            "rep-clean-wfp",
                            Some((IconName::Shield, theme::amber_text())),
                            t.repair_clean_wfp,
                            false,
                            cx.listener(|this, _ev, _window, cx| {
                                this.run_clean_wfp(cx);
                            }),
                        ))),
                )
            }),
    );

    let mut support_card = surface_card()
        .child(section_header(t.group_support))
        .child(
            div()
                .id("row-rep-verify")
                .w_full()
                .px_3()
                .py_2p5()
                .hover(|s| s.bg(theme::bg_row_hover()))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .child(row_text(t.action_test, t.repair_verify_desc))
                .child(compact_button(
                    "rep-verify",
                    Some((IconName::Activity, theme::cyan())),
                    Some(t.action_test),
                    app.verify_busy,
                    cx.listener(|this, _ev, _window, cx| {
                        this.run_verify_connectivity(cx);
                    }),
                )),
        )
        .child(hairline())
        .child(
            div()
                .id("row-rep-issue")
                .w_full()
                .px_3()
                .py_2p5()
                .hover(|s| s.bg(theme::bg_row_hover()))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .child(row_text(t.repair_report, t.repair_report_desc))
                .child(compact_button(
                    "rep-issue",
                    Some((IconName::Bug, theme::amber_text())),
                    Some(t.repair_report),
                    false,
                    cx.listener(|this, _ev, _window, cx| {
                        this.show_report_modal = true;
                        cx.notify();
                    }),
                )),
        )
        .child(hairline())
        .child(
            div()
                .w_full()
                .px_3()
                .py_2p5()
                .flex()
                .flex_col()
                .gap_2()
                .child(row_text(t.repair_diag, t.repair_diag_desc))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap_2()
                        .child(div().flex_1().child(matte_button(
                            "rep-run-diag",
                            Some((IconName::Search, theme::sky())),
                            t.repair_diag,
                            app.diag_busy,
                            cx.listener(|this, _ev, _window, cx| {
                                this.run_diagnostics(cx);
                            }),
                        )))
                        .child(div().flex_1().child(matte_button(
                            "rep-copy-diag",
                            Some((IconName::Copy, theme::emerald_text())),
                            t.repair_copy_diag,
                            false,
                            cx.listener(|this, _ev, _window, cx| {
                                let report = this.core.diagnostics_report();
                                cx.write_to_clipboard(ClipboardItem::new_string(report));
                                this.set_toast(t.action_copied.to_string(), false, cx);
                            }),
                        ))),
                ),
        );

    if !app.diagnostics.is_empty() {
        let mut diag_box = terminal_box()
            .p_2()
            .font_family("Consolas")
            .flex()
            .flex_col()
            .gap_1();
        for item in &app.diagnostics {
            diag_box = diag_box.child(
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap_1p5()
                    .child(ui_icon(
                        if item.passed {
                            IconName::CircleCheck
                        } else {
                            IconName::TriangleAlert
                        },
                        12.,
                        if item.passed {
                            theme::emerald_text()
                        } else {
                            theme::rose_text()
                        },
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(10.))
                            .text_color(theme::text_secondary())
                            .child(SharedString::from(format!("{}: {}", item.name, item.detail))),
                    ),
            );
        }
        support_card = support_card.child(div().px_3().pb_3().child(diag_box));
    }

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap_2p5()
        .child(repair_card)
        .child(support_card)
        .into_any_element()
}

fn render_advanced(app: &LdFdpiApp, lang: Lang, cx: &mut Context<LdFdpiApp>) -> AnyElement {
    let t = i18n::copy(lang);
    let cfg = &app.snapshot.config;
    let cli_preview = format!(
        "spoofdpi.exe {}",
        engine::build_spoofdpi_args(&cfg.engine_config()).join(" ")
    );
    let cli_for_copy = cli_preview.clone();
    let json_cfg = serde_json::to_string_pretty(cfg).unwrap_or_default();

    let notice = div()
        .w_full()
        .px_3()
        .py_2()
        .rounded_xl()
        .bg(theme::amber_bg())
        .border_1()
        .border_color(theme::amber_border())
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .child(ui_icon(IconName::TriangleAlert, 14., theme::amber_text()))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(11.))
                .text_color(theme::amber_text())
                .child(SharedString::from(t.adv_notice)),
        );

    let chunk_row = div()
        .w_full()
        .px_3()
        .py_2p5()
        .flex()
        .flex_col()
        .gap_2()
        .child(row_text(t.adv_chunk, t.adv_chunk_desc))
        .child(segmented_rail().children([2u16, 4, 8, 16].into_iter().map(|sz| {
            rail_pill(
                match sz {
                    2 => "chunk-2",
                    4 => "chunk-4",
                    8 => "chunk-8",
                    _ => "chunk-16",
                },
                match sz {
                    2 => "2 B",
                    4 => "4 B",
                    8 => "8 B",
                    _ => "16 B",
                },
                cfg.chunk_size == sz,
                cx.listener(move |this, _ev, _window, cx| {
                    this.mutate_config(|c| c.chunk_size = sz, true, cx);
                }),
            )
        })));

    let ports_row = div()
        .w_full()
        .px_3()
        .py_2p5()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme::text_primary())
                .child(SharedString::from(t.adv_ports)),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_size(px(10.))
                                .text_color(theme::text_muted())
                                .child(SharedString::from(t.adv_proxy_port)),
                        )
                        .child(
                            div()
                                .rounded_lg()
                                .bg(theme::bg_input())
                                .child(Input::new(&app.proxy_port_input).h(px(30.))),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_size(px(10.))
                                .text_color(theme::text_muted())
                                .child(SharedString::from(t.adv_pac_port)),
                        )
                        .child(
                            div()
                                .rounded_lg()
                                .bg(theme::bg_input())
                                .child(Input::new(&app.pac_port_input).h(px(30.))),
                        ),
                )
                .child(
                    div().flex().items_end().child(compact_button(
                        "adv-save-ports",
                        Some((IconName::Check, theme::emerald_text())),
                        Some(t.action_save),
                        false,
                        cx.listener(|this, _ev, _window, cx| {
                            this.save_ports(cx);
                        }),
                    )),
                ),
        )
        .child(
            terminal_box()
                .p_2p5()
                .flex()
                .flex_col()
                .gap_1p5()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(9.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme::text_dim())
                                .child(SharedString::from(t.adv_cli.to_uppercase())),
                        )
                        .child(compact_button(
                            "adv-copy-cli",
                            Some((IconName::Copy, theme::sky())),
                            None,
                            false,
                            cx.listener(move |this, _ev, _window, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    cli_for_copy.clone(),
                                ));
                                this.set_toast(t.action_copied.to_string(), false, cx);
                            }),
                        )),
                )
                .child(
                    div()
                        .font_family("Consolas")
                        .text_size(px(10.))
                        .text_color(theme::text_secondary())
                        .child(SharedString::from(cli_preview)),
                ),
        );

    let backup_row = div()
        .w_full()
        .px_3()
        .py_2p5()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme::text_primary())
                .child(SharedString::from(t.adv_backup)),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .gap_2()
                .child(div().flex_1().child(matte_button(
                    "adv-copy-json",
                    Some((IconName::Copy, theme::sky())),
                    t.adv_copy_json,
                    false,
                    cx.listener(move |this, _ev, _window, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(json_cfg.clone()));
                        this.set_toast(t.action_copied.to_string(), false, cx);
                    }),
                )))
                .child(div().flex_1().child(matte_button(
                    "adv-open-dir",
                    Some((IconName::FolderOpen, theme::cyan())),
                    t.adv_open_folder,
                    false,
                    cx.listener(|this, _ev, _window, cx| {
                        if let Err(e) = this.core.open_data_folder() {
                            this.set_toast(e, true, cx);
                        }
                    }),
                ))),
        )
        .child(danger_button(
            "adv-reset",
            Some(IconName::RotateCcw),
            if app.reset_confirm_pending {
                t.adv_reset_confirm
            } else {
                t.adv_reset
            },
            app.reset_confirm_pending,
            cx.listener(|this, _ev, window, cx| {
                if this.reset_confirm_pending {
                    this.reset_confirm_pending = false;
                    this.reset_all_defaults(window, cx);
                } else {
                    this.reset_confirm_pending = true;
                    cx.notify();
                }
            }),
        ));

    let adv_card = surface_card()
        .child(section_header(t.group_advanced))
        .child(chunk_row)
        .child(hairline())
        .child(ports_row)
        .child(hairline())
        .child(backup_row);

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap_2p5()
        .child(notice)
        .child(adv_card)
        .into_any_element()
}

fn row_text(title: &'static str, desc: &'static str) -> gpui::Div {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(1.))
        .child(
            div()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme::text_primary())
                .child(SharedString::from(title)),
        )
        .child(
            div()
                .text_size(px(10.))
                .text_color(theme::text_muted())
                .child(SharedString::from(desc)),
        )
}

fn switch_row(
    id: &'static str,
    title: &'static str,
    desc: &'static str,
    checked: bool,
    disabled: bool,
    on_toggle: impl Fn(&bool, &mut gpui::Window, &mut gpui::App) + 'static,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(SharedString::from(format!("row-{id}")))
        .w_full()
        .px_3()
        .py_2p5()
        .hover(|s| s.bg(theme::bg_row_hover()))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_2()
        .child(row_text(title, desc))
        .child(modern_switch(id, checked, disabled, on_toggle))
}

fn option_chip(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    active: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id.into())
        .px_2p5()
        .py_1()
        .rounded_lg()
        .border_1()
        .border_color(if active {
            theme::sky_pill_border()
        } else {
            theme::border_subtle()
        })
        .bg(if active {
            theme::sky_pill_bg()
        } else {
            theme::bg_surface()
        })
        .text_size(px(11.))
        .font_weight(if active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::NORMAL
        })
        .text_color(if active {
            theme::sky()
        } else {
            theme::text_secondary()
        })
        .cursor_pointer()
        .hover(|s| {
            s.border_color(if active {
                theme::sky()
            } else {
                theme::border_button_hover()
            })
        })
        .on_click(on_click)
        .child(label.into())
}
