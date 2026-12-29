//! Modals: FirstRunModal (ISP wizard cards) and ReportIssueModal (privacy chips + textarea).

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, ClipboardItem, Context, FontWeight, InteractiveElement, IntoElement,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, div, px,
};
use gpui_component::input::{Input, Textarea};
use gpui_kit_assets::IconName;

use crate::updater;

use super::components::{compact_button, matte_button, primary_button, terminal_box, ui_icon};
use super::i18n::{self, ISP_PROFILES, Lang};
use super::theme;
use super::LdFdpiApp;

pub fn render_first_run_modal(
    app: &LdFdpiApp,
    lang: Lang,
    cx: &mut Context<LdFdpiApp>,
) -> AnyElement {
    let t = i18n::copy(lang);
    let selected = app.wizard_isp.as_str();

    let mut list = div()
        .id("wizard-isp-list")
        .w_full()
        .flex()
        .flex_col()
        .gap_1p5()
        .overflow_y_scroll()
        .max_h(px(360.));

    for profile in ISP_PROFILES {
        let is_selected = profile.id == selected;
        let id = profile.id;
        list = list.child(
            div()
                .id(SharedString::from(format!("wizard-isp-{id}")))
                .w_full()
                .px_3()
                .py_2p5()
                .rounded_xl()
                .border_1()
                .border_color(if is_selected {
                    theme::sky_pill_border()
                } else {
                    theme::border_subtle()
                })
                .bg(if is_selected {
                    theme::sky_pill_bg()
                } else {
                    theme::bg_surface()
                })
                .cursor_pointer()
                .hover(|s| {
                    s.border_color(if is_selected {
                        theme::sky()
                    } else {
                        theme::border_button_hover()
                    })
                    .bg(if is_selected {
                        theme::sky_pill_bg()
                    } else {
                        theme::bg_card_elevated()
                    })
                })
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .on_click(cx.listener(move |this, _ev, _window, cx| {
                    this.wizard_isp = id.to_string();
                    cx.notify();
                }))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(if is_selected {
                                    theme::sky()
                                } else {
                                    theme::text_primary()
                                })
                                .child(SharedString::from(profile.name(lang))),
                        )
                        .child(
                            div()
                                .text_size(px(10.))
                                .text_color(theme::text_muted())
                                .child(SharedString::from(profile.desc(lang))),
                        ),
                )
                .when(is_selected, |el| {
                    el.child(
                        div()
                            .w(px(20.))
                            .h(px(20.))
                            .rounded_full()
                            .bg(theme::sky())
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(ui_icon(IconName::Check, 12., theme::bg_app())),
                    )
                }),
        );
    }

    div()
        .absolute()
        .inset_0()
        .bg(theme::backdrop())
        .p_4()
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .w_full()
                .max_h_full()
                .p_4()
                .rounded_xl()
                .bg(theme::bg_card())
                .border_1()
                .border_color(theme::border_modal())
                .shadow(theme::modal_shadows())
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_start()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_base()
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(theme::text_primary())
                                        .child(SharedString::from(t.modal_firstrun_title)),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(theme::text_muted())
                                        .child(SharedString::from(t.modal_firstrun_desc)),
                                ),
                        )
                        .child(compact_button(
                            "wizard-close",
                            Some((IconName::X, theme::text_muted())),
                            None,
                            false,
                            cx.listener(|this, _ev, _window, cx| {
                                this.skip_first_run(cx);
                            }),
                        )),
                )
                .child(list)
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .gap_2()
                        .child(div().flex_1().child(matte_button(
                            "wizard-skip",
                            None,
                            t.action_skip,
                            false,
                            cx.listener(|this, _ev, _window, cx| {
                                this.skip_first_run(cx);
                            }),
                        )))
                        .child(div().flex_1().child(primary_button(
                            "wizard-apply",
                            Some(IconName::Check),
                            t.modal_firstrun_apply,
                            false,
                            cx.listener(|this, _ev, _window, cx| {
                                this.apply_first_run_and_connect(cx);
                            }),
                        ))),
                ),
        )
        .into_any_element()
}

pub fn render_report_issue_modal(
    app: &LdFdpiApp,
    lang: Lang,
    cx: &mut Context<LdFdpiApp>,
) -> AnyElement {
    let t = i18n::copy(lang);
    let site = app.issue_site.read(cx).value().to_string();
    let note = app.issue_note.read(cx).value().to_string();
    let preview = app.core.build_privacy_issue_report(
        "connect",
        &note,
        &site,
        &app.snapshot.config.isp_profile,
    );
    let preview_for_copy = preview.clone();
    let preview_for_url = preview.clone();
    let issue_title = format!(
        "LD FDPI v{} ({}) - {}",
        crate::core::APP_VERSION,
        app.snapshot.config.isp_profile,
        if site.trim().is_empty() {
            if lang.is_tr() { "Bağlantı sorunu" } else { "Connection issue" }
        } else {
            site.trim()
        }
    );

    let included_chips = if lang.is_tr() {
        [
            ("✓ Sürüm & mod", true),
            ("✓ İSS & DNS", true),
            ("✕ Ham günlük", false),
            ("✕ IP / Kullanıcı", false),
        ]
    } else {
        [
            ("✓ Version & mode", true),
            ("✓ ISP & DNS", true),
            ("✕ Raw logs", false),
            ("✕ IP / Username", false),
        ]
    };

    let mut chip_row = div().w_full().flex().flex_row().flex_wrap().gap_1p5();
    for (label, included) in included_chips {
        chip_row = chip_row.child(
            div()
                .px_2()
                .py(px(3.))
                .rounded_full()
                .bg(if included {
                    theme::emerald_bg()
                } else {
                    theme::bg_surface()
                })
                .border_1()
                .border_color(if included {
                    theme::emerald_border()
                } else {
                    theme::border_subtle()
                })
                .text_size(px(10.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if included {
                    theme::emerald_text()
                } else {
                    theme::text_muted()
                })
                .child(SharedString::from(label)),
        );
    }

    div()
        .absolute()
        .inset_0()
        .bg(theme::backdrop())
        .p_4()
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .id("issue-modal-scroll")
                .w_full()
                .max_h_full()
                .p_4()
                .rounded_xl()
                .bg(theme::bg_card())
                .border_1()
                .border_color(theme::border_modal())
                .shadow(theme::modal_shadows())
                .flex()
                .flex_col()
                .gap_2p5()
                .overflow_y_scroll()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_start()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .child(
                                    div()
                                        .text_base()
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(theme::text_primary())
                                        .child(SharedString::from(t.modal_issue_title)),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(theme::text_muted())
                                        .child(SharedString::from(t.modal_issue_desc)),
                                ),
                        )
                        .child(compact_button(
                            "issue-close",
                            Some((IconName::X, theme::text_muted())),
                            None,
                            false,
                            cx.listener(|this, _ev, _window, cx| {
                                this.show_report_modal = false;
                                cx.notify();
                            }),
                        )),
                )
                .child(
                    div()
                        .rounded_lg()
                        .bg(theme::bg_input())
                        .child(Input::new(&app.issue_site).h(px(32.)).cleanable(true)),
                )
                .child(
                    div()
                        .rounded_lg()
                        .bg(theme::bg_input())
                        .child(Textarea::new(&app.issue_note).h(px(72.))),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .child(
                            div()
                                .text_size(px(10.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme::text_section())
                                .child(SharedString::from(t.modal_issue_included)),
                        )
                        .child(chip_row),
                )
                .child(
                    div()
                        .text_size(px(10.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme::text_section())
                        .child(SharedString::from(t.modal_issue_preview)),
                )
                .child(
                    terminal_box()
                        .id("issue-preview-scroll")
                        .max_h(px(130.))
                        .p_2()
                        .overflow_y_scroll()
                        .font_family("Consolas")
                        .text_size(px(10.))
                        .text_color(theme::text_secondary())
                        .child(SharedString::from(preview)),
                )
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .gap_2()
                        .child(div().flex_1().child(matte_button(
                            "issue-copy",
                            Some((IconName::Copy, theme::sky())),
                            t.action_copy,
                            false,
                            cx.listener(move |this, _ev, _window, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    preview_for_copy.clone(),
                                ));
                                this.set_toast(t.action_copied.to_string(), false, cx);
                            }),
                        )))
                        .child(div().flex_1().child(primary_button(
                            "issue-open",
                            Some(IconName::ArrowUpRight),
                            t.modal_issue_open,
                            false,
                            cx.listener(move |this, _ev, _window, cx| {
                                let url = build_github_issue_url(&issue_title, &preview_for_url);
                                if let Err(e) = updater::open_issue_url(&url) {
                                    this.set_toast(e, true, cx);
                                }
                            }),
                        ))),
                ),
        )
        .into_any_element()
}

/// Builds a GitHub pre-filled issue URL safely truncated to <=2400 encoded bytes
/// so Windows ShellExecute / browser URL limits never truncate mid-escape.
fn build_github_issue_url(title: &str, body: &str) -> String {
    let encoded_title = encode_query_component(title);
    let prefix = format!("{}?title={encoded_title}&body=", updater::ISSUE_NEW_PREFIX);
    let max_total = 2400usize;
    let budget = max_total.saturating_sub(prefix.len());
    let mut encoded_body = String::new();
    for ch in body.chars() {
        let mut buf = [0u8; 4];
        let s = ch.encode_utf8(&mut buf);
        let mut piece = String::new();
        for &b in s.as_bytes() {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
                piece.push(b as char);
            } else {
                piece.push('%');
                piece.push_str(&format!("{b:02X}"));
            }
        }
        if encoded_body.len() + piece.len() > budget {
            break;
        }
        encoded_body.push_str(&piece);
    }
    format!("{prefix}{encoded_body}")
}

fn encode_query_component(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for &b in input.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push('%');
            out.push_str(&format!("{b:02X}"));
        }
    }
    out
}
