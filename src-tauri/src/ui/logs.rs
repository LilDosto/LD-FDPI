//! Live logs tab: filter rail pills, compact matte copy/clear controls,
//! and `#080E1A` monospace terminal log stream with color-coded level badges.

use gpui::{
    AnyElement, ClipboardItem, Context, FontWeight, InteractiveElement, IntoElement,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, div, px,
};
use gpui_component::input::Input;
use gpui_kit_assets::IconName;

use super::components::{compact_button, rail_pill, segmented_rail, terminal_box, ui_icon};
use super::i18n::{self, Lang};
use super::theme;
use super::{LdFdpiApp, LogFilter};

pub fn render_logs(app: &LdFdpiApp, lang: Lang, cx: &mut Context<LdFdpiApp>) -> AnyElement {
    let t = i18n::copy(lang);
    let query = app.log_search.read(cx).value().to_string().to_lowercase();
    let filtered: Vec<_> = app
        .logs
        .iter()
        .filter(|entry| {
            let level_ok = match app.log_filter {
                LogFilter::All => true,
                LogFilter::Info => {
                    entry.level.eq_ignore_ascii_case("INFO")
                        || entry.level.eq_ignore_ascii_case("OK")
                }
                LogFilter::Warn => entry.level.eq_ignore_ascii_case("WARN"),
                LogFilter::Error => {
                    entry.level.eq_ignore_ascii_case("ERROR")
                        || entry.level.eq_ignore_ascii_case("ERR")
                }
            };
            if !level_ok {
                return false;
            }
            if query.is_empty() {
                true
            } else {
                entry.text.to_lowercase().contains(&query)
                    || entry.level.to_lowercase().contains(&query)
                    || entry.time.contains(&query)
            }
        })
        .cloned()
        .collect();

    let copy_payload = filtered
        .iter()
        .map(|e| format!("[{}] [{}] {}", e.time, e.level, e.text))
        .collect::<Vec<_>>()
        .join("\n");

    let filters = [
        (LogFilter::All, if lang.is_tr() { "Tümü" } else { "All" }),
        (LogFilter::Info, if lang.is_tr() { "Bilgi" } else { "Info" }),
        (LogFilter::Warn, if lang.is_tr() { "Uyarı" } else { "Warn" }),
        (LogFilter::Error, if lang.is_tr() { "Hata" } else { "Error" }),
    ];

    let mut filter_rail = segmented_rail();
    for (filter, label) in filters {
        let active = app.log_filter == filter;
        filter_rail = filter_rail.child(rail_pill(
            format!("log-filter-{label}"),
            label,
            active,
            cx.listener(move |this, _ev, _window, cx| {
                this.log_filter = filter;
                cx.notify();
            }),
        ));
    }

    let mut log_list = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(3.))
        .p_2()
        .font_family("Consolas");

    if filtered.is_empty() {
        log_list = log_list.child(
            div()
                .py_10()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_2()
                .child(ui_icon(IconName::Terminal, 22., theme::text_dim()))
                .child(
                    div()
                        .text_xs()
                        .text_color(theme::text_dim())
                        .text_center()
                        .child(SharedString::from(t.logs_empty)),
                ),
        );
    } else {
        for entry in filtered.iter().rev() {
            let (badge_label, badge_text, badge_bg, badge_border) = match entry.level {
                "ERROR" | "ERR" => ("ERR", theme::rose_text(), theme::rose_bg(), theme::rose_border()),
                "WARN" => ("WARN", theme::amber_text(), theme::amber_bg(), theme::amber_border()),
                "OK" => ("OK", theme::emerald_text(), theme::emerald_bg(), theme::emerald_border()),
                _ => ("INFO", theme::sky(), theme::sky_pill_bg(), theme::sky_pill_border()),
            };
            log_list = log_list.child(
                div()
                    .id(SharedString::from(format!("log-entry-{}", entry.id)))
                    .w_full()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .hover(|s| s.bg(theme::bg_row_hover()))
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap_2()
                    .child(
                        div()
                            .mt(px(1.))
                            .text_size(px(10.))
                            .text_color(theme::text_dim())
                            .child(SharedString::from(entry.time.clone())),
                    )
                    .child(
                        div()
                            .min_w(px(36.))
                            .px_1()
                            .py(px(1.))
                            .rounded_sm()
                            .bg(badge_bg)
                            .border_1()
                            .border_color(badge_border)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(9.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(badge_text)
                            .child(SharedString::from(badge_label)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(11.))
                            .text_color(theme::text_secondary())
                            .child(SharedString::from(entry.text.clone())),
                    ),
            );
        }
    }

    div()
        .size_full()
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
                .child(div().flex_1().child(filter_rail))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap_1()
                        .child(compact_button(
                            "logs-btn-copy",
                            Some((IconName::Copy, theme::sky())),
                            None,
                            false,
                            cx.listener(move |this, _ev, _window, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    copy_payload.clone(),
                                ));
                                this.set_toast(t.action_copied.to_string(), false, cx);
                            }),
                        ))
                        .child(compact_button(
                            "logs-btn-clear",
                            Some((IconName::Trash, theme::text_muted())),
                            None,
                            false,
                            cx.listener(|this, _ev, _window, cx| {
                                this.core.clear_logs();
                                this.logs.clear();
                                cx.notify();
                            }),
                        )),
                ),
        )
        .child(
            div()
                .rounded_lg()
                .bg(theme::bg_input())
                .child(
                    Input::new(&app.log_search)
                        .h(px(32.))
                        .prefix(ui_icon(IconName::Search, 13., theme::text_dim()))
                        .cleanable(true),
                ),
        )
        .child(
            terminal_box()
                .id("logs-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(log_list),
        )
        .into_any_element()
}
