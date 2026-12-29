//! Live logs tab: filter chips, search box, copy/clear, scrollable monospace log stream.

use gpui::{
    AnyElement, ClipboardItem, Context, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, div, px,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::Input;
use gpui_kit_assets::IconName;

use super::i18n::{self, Lang};
use super::theme;
use super::{LdFdpiApp, LogFilter, ui_icon};

pub fn render_logs(app: &LdFdpiApp, lang: Lang, cx: &mut Context<LdFdpiApp>) -> AnyElement {
    let t = i18n::copy(lang);
    let query = app.log_search.read(cx).value().to_string().to_lowercase();
    let filtered: Vec<_> = app
        .logs
        .iter()
        .filter(|entry| {
            let level_ok = match app.log_filter {
                LogFilter::All => true,
                LogFilter::Info => entry.level.eq_ignore_ascii_case("INFO") || entry.level.eq_ignore_ascii_case("OK"),
                LogFilter::Warn => entry.level.eq_ignore_ascii_case("WARN"),
                LogFilter::Error => entry.level.eq_ignore_ascii_case("ERROR") || entry.level.eq_ignore_ascii_case("ERR"),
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

    let mut chip_row = div().flex().flex_row().items_center().gap_1p5();
    for (filter, label) in filters {
        let active = app.log_filter == filter;
        chip_row = chip_row.child(
            div()
                .id(SharedString::from(format!("log-filter-{label}")))
                .px_2()
                .py_1()
                .rounded_md()
                .border_1()
                .border_color(if active {
                    theme::cyan_border()
                } else {
                    theme::border_subtle()
                })
                .bg(if active {
                    theme::cyan_bg()
                } else {
                    theme::bg_card()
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
                .on_click(cx.listener(move |this, _ev, _window, cx| {
                    this.log_filter = filter;
                    cx.notify();
                }))
                .child(SharedString::from(label)),
        );
    }

    let mut log_list = div()
        .w_full()
        .flex()
        .flex_col()
        .gap_1()
        .p_2p5();

    if filtered.is_empty() {
        log_list = log_list.child(
            div()
                .py_8()
                .text_xs()
                .text_color(theme::text_dim())
                .text_center()
                .child(SharedString::from(t.logs_empty)),
        );
    } else {
        for entry in filtered.iter().rev() {
            let level_color = match entry.level {
                "ERROR" | "ERR" => theme::rose_text(),
                "WARN" => theme::amber_text(),
                "OK" => theme::emerald_text(),
                _ => theme::cyan(),
            };
            log_list = log_list.child(
                div()
                    .w_full()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .bg(theme::bg_surface())
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap_1p5()
                    .child(
                        div()
                            .text_size(px(10.))
                            .text_color(theme::text_dim())
                            .child(SharedString::from(entry.time.clone())),
                    )
                    .child(
                        div()
                            .text_size(px(10.))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(level_color)
                            .child(SharedString::from(entry.level)),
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
                .child(chip_row)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap_1()
                        .child(
                            Button::new("logs-btn-copy")
                                .ghost()
                                .icon(ui_icon(IconName::Copy, 13., theme::cyan()))
                                .label(t.action_copy)
                                .on_click(cx.listener(move |this, _ev, _window, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(copy_payload.clone()));
                                    this.set_toast(t.action_copied.to_string(), false, cx);
                                })),
                        )
                        .child(
                            Button::new("logs-btn-clear")
                                .ghost()
                                .icon(ui_icon(IconName::X, 13., theme::text_muted()))
                                .label(t.action_clear)
                                .on_click(cx.listener(|this, _ev, _window, cx| {
                                    this.core.clear_logs();
                                    this.logs.clear();
                                    cx.notify();
                                })),
                        ),
                ),
        )
        .child(
            Input::new(&app.log_search)
                .h(px(32.))
                .cleanable(true),
        )
        .child(
            div()
                .id("logs-scroll")
                .flex_1()
                .min_h_0()
                .rounded_xl()
                .bg(theme::bg_card())
                .border_1()
                .border_color(theme::border_subtle())
                .overflow_y_scroll()
                .child(log_list),
        )
        .into_any_element()
}
