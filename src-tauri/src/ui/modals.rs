//! Modals: FirstRunModal (Turkish ISP wizard) and ReportIssueModal (privacy-masked report).

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, ClipboardItem, Context, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, div, px, rgba,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::Input;
use gpui_kit_assets::IconName;

use crate::updater;

use super::i18n::{self, ISP_PROFILES, Lang};
use super::theme;
use super::{LdFdpiApp, ui_icon};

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
                .py_2()
                .rounded_lg()
                .border_1()
                .border_color(if is_selected {
                    theme::cyan_border()
                } else {
                    theme::border_subtle()
                })
                .bg(if is_selected {
                    theme::cyan_bg()
                } else {
                    theme::bg_surface()
                })
                .cursor_pointer()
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
                        .gap(px(1.))
                        .child(
                            div()
                                .text_xs()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(if is_selected {
                                    theme::cyan()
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
                .when(is_selected, |el| el.child(ui_icon(IconName::Check, 14., theme::cyan()))),
        );
    }

    div()
        .absolute()
        .inset_0()
        .bg(rgba(0x04070FE6))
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
                .border_color(theme::border_strong())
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
                                        .font_weight(gpui::FontWeight::BOLD)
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
                        .child(
                            Button::new("wizard-close")
                                .ghost()
                                .icon(ui_icon(IconName::X, 15., theme::text_muted()))
                                .on_click(cx.listener(|this, _ev, _window, cx| {
                                    this.skip_first_run(cx);
                                })),
                        ),
                )
                .child(list)
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .gap_2()
                        .child(
                            div().flex_1().child(
                                Button::new("wizard-skip")
                                    .w_full()
                                    .outline()
                                    .label(t.action_skip)
                                    .on_click(cx.listener(|this, _ev, _window, cx| {
                                        this.skip_first_run(cx);
                                    })),
                            ),
                        )
                        .child(
                            div().flex_1().child(
                                Button::new("wizard-apply")
                                    .w_full()
                                    .primary()
                                    .label(t.modal_firstrun_apply)
                                    .on_click(cx.listener(|this, _ev, _window, cx| {
                                        this.apply_first_run_and_connect(cx);
                                    })),
                            ),
                        ),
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

    let included_items = if lang.is_tr() {
        [
            "Uygulama sürümü, çalışma modu ve bypass ayarları",
            "Seçili İSS profili ve DNS sağlayıcısı",
            "Ham günlük, kullanıcı adı ve yerel IP DAHİL EDİLMEZ",
        ]
    } else {
        [
            "App version, mode, and bypass settings",
            "Selected ISP profile and DNS provider",
            "Raw logs, usernames, and private IPs are EXCLUDED",
        ]
    };

    div()
        .absolute()
        .inset_0()
        .bg(rgba(0x04070FE6))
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
                .border_color(theme::border_strong())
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
                                        .font_weight(gpui::FontWeight::BOLD)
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
                        .child(
                            Button::new("issue-close")
                                .ghost()
                                .icon(ui_icon(IconName::X, 15., theme::text_muted()))
                                .on_click(cx.listener(|this, _ev, _window, cx| {
                                    this.show_report_modal = false;
                                    cx.notify();
                                })),
                        ),
                )
                .child(Input::new(&app.issue_site).h(px(32.)).cleanable(true))
                .child(Input::new(&app.issue_note).h(px(32.)).cleanable(true))
                .child(
                    div()
                        .w_full()
                        .p_2p5()
                        .rounded_lg()
                        .bg(theme::emerald_bg())
                        .border_1()
                        .border_color(theme::emerald_border())
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_size(px(11.))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(theme::emerald_text())
                                .child(SharedString::from(t.modal_issue_included)),
                        )
                        .children(included_items.iter().map(|line| {
                            div()
                                .text_size(px(10.))
                                .text_color(theme::text_secondary())
                                .child(SharedString::from(format!("• {line}")))
                        })),
                )
                .child(
                    div()
                        .text_size(px(10.))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(theme::text_muted())
                        .child(SharedString::from(t.modal_issue_preview)),
                )
                .child(
                    div()
                        .id("issue-preview-scroll")
                        .w_full()
                        .max_h(px(150.))
                        .p_2()
                        .rounded_lg()
                        .bg(theme::bg_surface())
                        .border_1()
                        .border_color(theme::border_subtle())
                        .overflow_y_scroll()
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
                        .child(
                            div().flex_1().child(
                                Button::new("issue-copy")
                                    .w_full()
                                    .outline()
                                    .icon(ui_icon(IconName::Copy, 14., theme::cyan()))
                                    .label(t.action_copy)
                                    .on_click(cx.listener(move |this, _ev, _window, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            preview_for_copy.clone(),
                                        ));
                                        this.set_toast(t.action_copied.to_string(), false, cx);
                                    })),
                            ),
                        )
                        .child(
                            div().flex_1().child(
                                Button::new("issue-open")
                                    .w_full()
                                    .primary()
                                    .icon(ui_icon(IconName::ExternalLink, 14., theme::bg_app()))
                                    .label(t.modal_issue_open)
                                    .on_click(cx.listener(move |this, _ev, _window, cx| {
                                        let url = build_github_issue_url(&issue_title, &preview_for_url);
                                        if let Err(e) = updater::open_issue_url(&url) {
                                            this.set_toast(e, true, cx);
                                        }
                                    })),
                            ),
                        ),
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
