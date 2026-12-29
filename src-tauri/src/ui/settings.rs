//! Settings tab: search box + 4 plain-language tabs (General, Connection, Repair, Advanced).

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, ClipboardItem, Context, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, div, px,
};
use gpui_component::Disableable;
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::Input;
use gpui_component::switch::Switch;
use gpui_kit_assets::IconName;

use crate::core;
use crate::engine;

use super::i18n::{self, ISP_PROFILES, Lang};
use super::theme;
use super::{LdFdpiApp, SettingsTab, UpdateState, ui_icon};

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

    let mut tab_bar = div()
        .w_full()
        .p_1()
        .rounded_xl()
        .bg(theme::bg_card())
        .border_1()
        .border_color(theme::border_subtle())
        .flex()
        .flex_row()
        .gap_1();

    for (tab, icon, label) in tabs {
        let active = app.settings_tab == tab;
        tab_bar = tab_bar.child(
            div()
                .id(SharedString::from(format!("settings-tab-{label}")))
                .flex_1()
                .py_1p5()
                .px_1()
                .rounded_lg()
                .bg(if active {
                    theme::bg_elevated()
                } else {
                    gpui::transparent_black()
                })
                .border_1()
                .border_color(if active {
                    theme::cyan_border()
                } else {
                    gpui::transparent_black()
                })
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_0p5()
                .cursor_pointer()
                .on_click(cx.listener(move |this, _ev, _window, cx| {
                    this.settings_tab = tab;
                    this.reset_confirm_pending = false;
                    cx.notify();
                }))
                .child(ui_icon(
                    icon,
                    14.,
                    if active {
                        theme::cyan()
                    } else {
                        theme::text_muted()
                    },
                ))
                .child(
                    div()
                        .text_size(px(10.))
                        .font_weight(if active {
                            gpui::FontWeight::SEMIBOLD
                        } else {
                            gpui::FontWeight::MEDIUM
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
        render_search_results(app, lang, &query, cx)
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
        .child(Input::new(&app.settings_search).h(px(34.)).cleanable(true))
        .when(query.is_empty(), |el| el.child(tab_bar))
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
    _app: &LdFdpiApp,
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
                .rounded_lg()
                .bg(theme::bg_card())
                .border_1()
                .border_color(theme::border_subtle())
                .cursor_pointer()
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
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(theme::text_primary())
                                .child(SharedString::from(title)),
                        )
                        .child(
                            div()
                                .text_size(px(10.))
                                .text_color(theme::text_muted())
                                .truncate()
                                .child(SharedString::from(desc)),
                        ),
                )
                .child(
                    div()
                        .px_1p5()
                        .py(px(2.))
                        .rounded_md()
                        .bg(theme::bg_elevated())
                        .text_size(px(10.))
                        .text_color(theme::cyan())
                        .child(SharedString::from(tab_label)),
                ),
        );
    }

    if found == 0 {
        list = list.child(
            div()
                .py_8()
                .text_xs()
                .text_color(theme::text_dim())
                .text_center()
                .child(SharedString::from(if lang.is_tr() {
                    "Eşleşen ayar bulunamadı."
                } else {
                    "No matching settings found."
                })),
        );
    }

    list.into_any_element()
}

fn render_general(app: &LdFdpiApp, lang: Lang, cx: &mut Context<LdFdpiApp>) -> AnyElement {
    let t = i18n::copy(lang);
    let cfg = &app.snapshot.config;

    let startup_card = section_card(t.group_startup)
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
        .child(divider())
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
        .child(divider())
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
        .w_full()
        .px_3()
        .py_2p5()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_2()
        .child(row_text(t.language, t.language_desc))
        .child(
            div()
                .flex()
                .flex_row()
                .gap_1()
                .child(seg_chip(
                    "lang-tr",
                    "TR",
                    lang.is_tr(),
                    cx.listener(|this, _ev, window, cx| {
                        this.change_language("tr", window, cx);
                    }),
                ))
                .child(seg_chip(
                    "lang-en",
                    "EN",
                    !lang.is_tr(),
                    cx.listener(|this, _ev, window, cx| {
                        this.change_language("en", window, cx);
                    }),
                )),
        );

    let wizard_row = div()
        .w_full()
        .px_3()
        .py_2p5()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_2()
        .child(row_text(t.wizard, t.wizard_desc))
        .child(
            Button::new("set-open-wizard")
                .outline()
                .label(t.action_open)
                .on_click(cx.listener(|this, _ev, _window, cx| {
                    this.wizard_isp = this.snapshot.config.isp_profile.clone();
                    this.show_first_run = true;
                    cx.notify();
                })),
        );

    let update_panel = render_update_panel(app, lang, cx);

    let app_card = section_card(t.group_app_update)
        .child(lang_row)
        .child(divider())
        .child(wizard_row)
        .child(divider())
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
            version_line.clone(),
            theme::text_muted(),
            Button::new("upd-check")
                .outline()
                .icon(ui_icon(IconName::RefreshCw, 13., theme::cyan()))
                .label(t.update_check)
                .on_click(cx.listener(|this, _ev, _window, cx| {
                    this.check_for_updates(cx);
                })),
        ),
        UpdateState::Checking => (
            t.update_checking.to_string(),
            theme::cyan(),
            Button::new("upd-checking")
                .outline()
                .disabled(true)
                .label(t.update_checking),
        ),
        UpdateState::UpToDate => (
            format!("{} (v{})", t.update_up_to_date, core::APP_VERSION),
            theme::emerald_text(),
            Button::new("upd-recheck")
                .outline()
                .label(t.update_check)
                .on_click(cx.listener(|this, _ev, _window, cx| {
                    this.check_for_updates(cx);
                })),
        ),
        UpdateState::Available(info) => {
            let info_clone = info.clone();
            (
                format!("{}: v{}", t.update_available, info.version),
                theme::emerald_text(),
                Button::new("upd-install")
                    .primary()
                    .icon(ui_icon(IconName::Download, 13., theme::bg_app()))
                    .label(t.update_install)
                    .on_click(cx.listener(move |this, _ev, _window, cx| {
                        this.install_update(info_clone.clone(), cx);
                    })),
            )
        }
        UpdateState::Downloading(pct) => (
            format!("{} ({pct}%)", t.update_downloading),
            theme::amber_text(),
            Button::new("upd-downloading")
                .outline()
                .disabled(true)
                .label(format!("{pct}%")),
        ),
        UpdateState::Error(_err) => (
            t.update_failed.to_string(),
            theme::rose_text(),
            Button::new("upd-retry")
                .outline()
                .label(t.update_retry)
                .on_click(cx.listener(|this, _ev, _window, cx| {
                    this.check_for_updates(cx);
                })),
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
                                .font_weight(gpui::FontWeight::SEMIBOLD)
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
                    .bg(theme::bg_elevated())
                    .overflow_hidden()
                    .child(
                        div()
                            .h_full()
                            .w(gpui::relative((pct.min(100) as f32) / 100.0))
                            .bg(theme::cyan()),
                    ),
            )
        })
        .when(matches!(app.update_state, UpdateState::Error(_)), |el| {
            el.child(
                div()
                    .text_size(px(10.))
                    .text_color(theme::cyan())
                    .cursor_pointer()
                    .id("upd-fallback-link")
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

    // 1. ISP Profile Card (at top)
    let mut isp_grid = div().w_full().flex().flex_row().flex_wrap().gap_1p5();
    for profile in ISP_PROFILES {
        let active = cfg.isp_profile == profile.id;
        let id = profile.id;
        isp_grid = isp_grid.child(
            div()
                .id(SharedString::from(format!("set-isp-{id}")))
                .px_2p5()
                .py_1()
                .rounded_lg()
                .border_1()
                .border_color(if active {
                    theme::cyan_border()
                } else {
                    theme::border_subtle()
                })
                .bg(if active {
                    theme::cyan_bg()
                } else {
                    theme::bg_surface()
                })
                .text_size(px(11.))
                .font_weight(if active {
                    gpui::FontWeight::SEMIBOLD
                } else {
                    gpui::FontWeight::NORMAL
                })
                .text_color(if active {
                    theme::cyan()
                } else {
                    theme::text_secondary()
                })
                .cursor_pointer()
                .on_click(cx.listener(move |this, _ev, _window, cx| {
                    this.apply_isp_profile(id, cx);
                }))
                .child(SharedString::from(profile.name(lang))),
        );
    }

    let isp_card = section_card(t.group_isp).child(
        div()
            .w_full()
            .px_3()
            .py_2p5()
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
            div()
                .w_full()
                .flex()
                .flex_row()
                .gap_1p5()
                .child(div().flex_1().child(seg_chip_full(
                    "pow-0",
                    t.power_turbo,
                    cfg.bypass_mode == 0,
                    cx.listener(|this, _ev, _window, cx| {
                        this.mutate_config(|c| c.bypass_mode = 0, true, cx);
                    }),
                )))
                .child(div().flex_1().child(seg_chip_full(
                    "pow-1",
                    t.power_balanced,
                    cfg.bypass_mode == 1,
                    cx.listener(|this, _ev, _window, cx| {
                        this.mutate_config(|c| c.bypass_mode = 1, true, cx);
                    }),
                )))
                .child(div().flex_1().child(seg_chip_full(
                    "pow-2",
                    t.power_strong,
                    cfg.bypass_mode == 2,
                    cx.listener(|this, _ev, _window, cx| {
                        this.mutate_config(|c| c.bypass_mode = 2, true, cx);
                    }),
                ))),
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
                .child(
                    Switch::new("set-auto-opt")
                        .checked(cfg.auto_optimize)
                        .on_click(cx.listener(|this, checked: &bool, _window, cx| {
                            let val = *checked;
                            this.mutate_config(move |c| c.auto_optimize = val, false, cx);
                        })),
                ),
        )
        .child(
            Button::new("set-test-bypass")
                .outline()
                .disabled(app.bypass_busy || busy)
                .icon(ui_icon(IconName::Gauge, 13., theme::cyan()))
                .label(if app.bypass_busy {
                    t.power_testing
                } else {
                    t.power_test_now
                })
                .on_click(cx.listener(|this, _ev, _window, cx| {
                    this.run_auto_bypass_test(cx);
                })),
        );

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
        let lat_suffix = app.doh_latencies.get(id).and_then(|o| *o).map(|ms| format!(" {ms}ms"));
        let full_label = match lat_suffix {
            Some(s) => format!("{label}{s}"),
            None => label.to_string(),
        };
        doh_chips = doh_chips.child(
            div()
                .id(SharedString::from(format!("set-doh-{id}")))
                .px_2p5()
                .py_1()
                .rounded_lg()
                .border_1()
                .border_color(if active {
                    theme::cyan_border()
                } else {
                    theme::border_subtle()
                })
                .bg(if active {
                    theme::cyan_bg()
                } else {
                    theme::bg_surface()
                })
                .text_size(px(11.))
                .text_color(if active {
                    theme::cyan()
                } else {
                    theme::text_secondary()
                })
                .cursor_pointer()
                .on_click(cx.listener(move |this, _ev, _window, cx| {
                    this.mutate_config(|c| c.doh_provider = id.to_string(), true, cx);
                }))
                .child(SharedString::from(full_label)),
        );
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
                .child(
                    div().flex_1().child(
                        Button::new("set-doh-ping")
                            .w_full()
                            .outline()
                            .disabled(app.doh_busy)
                            .label(t.dns_ping)
                            .on_click(cx.listener(|this, _ev, _window, cx| {
                                this.run_doh_benchmark(false, cx);
                            })),
                    ),
                )
                .child(
                    div().flex_1().child(
                        Button::new("set-doh-fastest")
                            .w_full()
                            .secondary()
                            .disabled(app.doh_busy)
                            .label(t.dns_fastest)
                            .on_click(cx.listener(|this, _ev, _window, cx| {
                                this.run_doh_benchmark(true, cx);
                            })),
                    ),
                ),
        );

    let access_card = section_card(t.group_access)
        .child(power_row)
        .child(divider())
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
        .child(divider())
        .child(auto_row)
        .child(divider())
        .child(dns_row);

    // 3. Games & Apps
    let game_mode = cfg.connection_mode == "game";
    let games_card = section_card(t.group_games_apps)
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
        .child(divider())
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
        .child(divider())
        .child(
            div()
                .w_full()
                .px_3()
                .py_2p5()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .child(row_text(t.captive_title, t.captive_desc))
                .child(
                    Button::new("set-captive-btn")
                        .outline()
                        .disabled(app.captive_busy)
                        .label(t.captive_btn)
                        .on_click(cx.listener(|this, _ev, _window, cx| {
                            this.run_captive_check(cx);
                        })),
                ),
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

    let mut repair_card = div()
        .w_full()
        .p_3()
        .rounded_xl()
        .bg(theme::bg_card())
        .border_1()
        .border_color(theme::border_subtle())
        .flex()
        .flex_col()
        .gap_2p5()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_sm()
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(theme::text_primary())
                        .child(SharedString::from(t.repair_title)),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme::text_muted())
                        .child(SharedString::from(t.repair_desc)),
                ),
        )
        .child(
            Button::new("rep-full-btn")
                .w_full()
                .primary()
                .disabled(app.repair_busy)
                .icon(ui_icon(IconName::Wrench, 15., theme::bg_app()))
                .label(if app.repair_busy {
                    t.repair_running
                } else {
                    t.repair_btn
                })
                .on_click(cx.listener(|this, _ev, _window, cx| {
                    this.run_full_repair(cx);
                })),
        );

    if let Some(report) = &app.repair_report {
        let mut steps_box = div()
            .w_full()
            .p_2()
            .rounded_lg()
            .bg(theme::bg_surface())
            .border_1()
            .border_color(theme::border_subtle())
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
                            .text_size(px(11.))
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
                    .py_1p5()
                    .rounded_lg()
                    .bg(theme::bg_surface())
                    .border_1()
                    .border_color(theme::border_subtle())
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
                        .flex_col()
                        .gap_1p5()
                        .child(
                            Button::new("rep-proxy-only")
                                .w_full()
                                .outline()
                                .label(t.repair_proxy_only)
                                .on_click(cx.listener(|this, _ev, _window, cx| {
                                    this.run_proxy_restore(cx);
                                })),
                        )
                        .child(
                            Button::new("rep-clean-wfp")
                                .w_full()
                                .outline()
                                .label(t.repair_clean_wfp)
                                .on_click(cx.listener(|this, _ev, _window, cx| {
                                    this.run_clean_wfp(cx);
                                })),
                        ),
                )
            }),
    );

    let mut support_card = section_card(t.group_support)
        .child(
            div()
                .w_full()
                .px_3()
                .py_2p5()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .child(row_text(t.action_test, t.repair_verify_desc))
                .child(
                    Button::new("rep-verify")
                        .outline()
                        .disabled(app.verify_busy)
                        .label(t.action_test)
                        .on_click(cx.listener(|this, _ev, _window, cx| {
                            this.run_verify_connectivity(cx);
                        })),
                ),
        )
        .child(divider())
        .child(
            div()
                .w_full()
                .px_3()
                .py_2p5()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .child(row_text(t.repair_report, t.repair_report_desc))
                .child(
                    Button::new("rep-issue")
                        .outline()
                        .icon(ui_icon(IconName::Bug, 13., theme::amber_text()))
                        .label(t.repair_report)
                        .on_click(cx.listener(|this, _ev, _window, cx| {
                            this.show_report_modal = true;
                            cx.notify();
                        })),
                ),
        )
        .child(divider())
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
                        .child(
                            div().flex_1().child(
                                Button::new("rep-run-diag")
                                    .w_full()
                                    .outline()
                                    .disabled(app.diag_busy)
                                    .label(t.repair_diag)
                                    .on_click(cx.listener(|this, _ev, _window, cx| {
                                        this.run_diagnostics(cx);
                                    })),
                            ),
                        )
                        .child(
                            div().flex_1().child(
                                Button::new("rep-copy-diag")
                                    .w_full()
                                    .secondary()
                                    .icon(ui_icon(IconName::Copy, 13., theme::cyan()))
                                    .label(t.repair_copy_diag)
                                    .on_click(cx.listener(|this, _ev, _window, cx| {
                                        let report = this.core.diagnostics_report();
                                        cx.write_to_clipboard(ClipboardItem::new_string(report));
                                        this.set_toast(t.action_copied.to_string(), false, cx);
                                    })),
                            ),
                        ),
                ),
        );

    if !app.diagnostics.is_empty() {
        let mut diag_box = div()
            .w_full()
            .px_3()
            .pb_2p5()
            .flex()
            .flex_col()
            .gap_1();
        for item in &app.diagnostics {
            diag_box = diag_box.child(
                div()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .bg(theme::bg_surface())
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
        support_card = support_card.child(diag_box);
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
    let json_cfg = serde_json::to_string_pretty(cfg).unwrap_or_default();

    let notice = div()
        .w_full()
        .px_3()
        .py_2()
        .rounded_lg()
        .bg(theme::amber_bg())
        .border_1()
        .border_color(theme::amber_border())
        .text_size(px(11.))
        .text_color(theme::amber_text())
        .child(SharedString::from(t.adv_notice));

    let chunk_row = div()
        .w_full()
        .px_3()
        .py_2p5()
        .flex()
        .flex_col()
        .gap_2()
        .child(row_text(t.adv_chunk, t.adv_chunk_desc))
        .child(
            div()
                .flex()
                .flex_row()
                .gap_1p5()
                .children([2u16, 4, 8, 16].into_iter().map(|sz| {
                    let active = cfg.chunk_size == sz;
                    div()
                        .flex_1()
                        .child(seg_chip_full(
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
                            active,
                            cx.listener(move |this, _ev, _window, cx| {
                                this.mutate_config(|c| c.chunk_size = sz, true, cx);
                            }),
                        ))
                })),
        );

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
                .font_weight(gpui::FontWeight::SEMIBOLD)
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
                        .child(Input::new(&app.proxy_port_input).h(px(30.))),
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
                        .child(Input::new(&app.pac_port_input).h(px(30.))),
                )
                .child(
                    div()
                        .flex()
                        .items_end()
                        .child(
                            Button::new("adv-save-ports")
                                .outline()
                                .label(t.action_save)
                                .on_click(cx.listener(|this, _ev, _window, cx| {
                                    this.save_ports(cx);
                                })),
                        ),
                ),
        )
        .child(
            div()
                .w_full()
                .p_2()
                .rounded_lg()
                .bg(theme::bg_surface())
                .border_1()
                .border_color(theme::border_subtle())
                .text_size(px(10.))
                .text_color(theme::text_muted())
                .child(SharedString::from(cli_preview)),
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
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(theme::text_primary())
                .child(SharedString::from(t.adv_backup)),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .gap_2()
                .child(
                    div().flex_1().child(
                        Button::new("adv-copy-json")
                            .w_full()
                            .outline()
                            .icon(ui_icon(IconName::Copy, 13., theme::cyan()))
                            .label(t.adv_copy_json)
                            .on_click(cx.listener(move |this, _ev, _window, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(json_cfg.clone()));
                                this.set_toast(t.action_copied.to_string(), false, cx);
                            })),
                    ),
                )
                .child(
                    div().flex_1().child(
                        Button::new("adv-open-dir")
                            .w_full()
                            .outline()
                            .icon(ui_icon(IconName::FolderOpen, 13., theme::text_secondary()))
                            .label(t.adv_open_folder)
                            .on_click(cx.listener(|this, _ev, _window, cx| {
                                if let Err(e) = this.core.open_data_folder() {
                                    this.set_toast(e, true, cx);
                                }
                            })),
                    ),
                ),
        )
        .child(
            Button::new("adv-reset")
                .w_full()
                .danger()
                .icon(ui_icon(IconName::RotateCcw, 13., theme::text_primary()))
                .label(if app.reset_confirm_pending {
                    t.adv_reset_confirm
                } else {
                    t.adv_reset
                })
                .on_click(cx.listener(|this, _ev, window, cx| {
                    if this.reset_confirm_pending {
                        this.reset_confirm_pending = false;
                        this.reset_all_defaults(window, cx);
                    } else {
                        this.reset_confirm_pending = true;
                        cx.notify();
                    }
                })),
        );

    let adv_card = section_card(t.group_advanced)
        .child(chunk_row)
        .child(divider())
        .child(ports_row)
        .child(divider())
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

fn section_card(title: &'static str) -> gpui::Div {
    div()
        .w_full()
        .rounded_xl()
        .bg(theme::bg_card())
        .border_1()
        .border_color(theme::border_subtle())
        .overflow_hidden()
        .flex()
        .flex_col()
        .child(
            div()
                .px_3()
                .pt_2p5()
                .pb_1()
                .text_size(px(10.))
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(theme::text_dim())
                .child(SharedString::from(title)),
        )
}

fn divider() -> gpui::Div {
    div().h(px(1.)).w_full().bg(theme::border_subtle())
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
                .font_weight(gpui::FontWeight::SEMIBOLD)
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
    on_click: impl Fn(&bool, &mut gpui::Window, &mut gpui::App) + 'static,
) -> gpui::Div {
    div()
        .w_full()
        .px_3()
        .py_2p5()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_2()
        .child(row_text(title, desc))
        .child(
            Switch::new(id)
                .checked(checked)
                .disabled(disabled)
                .on_click(on_click),
        )
}

fn seg_chip(
    id: &'static str,
    label: &'static str,
    active: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl gpui::IntoElement {
    div()
        .id(id)
        .px_2p5()
        .py_1()
        .rounded_lg()
        .border_1()
        .border_color(if active {
            theme::cyan_border()
        } else {
            theme::border_subtle()
        })
        .bg(if active {
            theme::cyan_bg()
        } else {
            theme::bg_surface()
        })
        .text_size(px(11.))
        .font_weight(if active {
            gpui::FontWeight::SEMIBOLD
        } else {
            gpui::FontWeight::NORMAL
        })
        .text_color(if active {
            theme::cyan()
        } else {
            theme::text_muted()
        })
        .cursor_pointer()
        .on_click(on_click)
        .child(SharedString::from(label))
}

fn seg_chip_full(
    id: &'static str,
    label: &'static str,
    active: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl gpui::IntoElement {
    div()
        .id(id)
        .w_full()
        .py_1p5()
        .rounded_lg()
        .border_1()
        .border_color(if active {
            theme::cyan_border()
        } else {
            theme::border_subtle()
        })
        .bg(if active {
            theme::cyan_bg()
        } else {
            theme::bg_surface()
        })
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(11.))
        .font_weight(if active {
            gpui::FontWeight::SEMIBOLD
        } else {
            gpui::FontWeight::NORMAL
        })
        .text_color(if active {
            theme::cyan()
        } else {
            theme::text_muted()
        })
        .cursor_pointer()
        .on_click(on_click)
        .child(SharedString::from(label))
}
