//! About tab: version, engine info, admin badge, live RAM, privacy & links.

use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, px,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_kit_assets::IconName;

use crate::core;
use crate::engine;
use crate::updater;

use super::i18n::{self, Lang};
use super::theme;
use super::{LdFdpiApp, ui_icon};

pub fn render_about(app: &LdFdpiApp, lang: Lang, cx: &mut Context<LdFdpiApp>) -> AnyElement {
    let t = i18n::copy(lang);
    let snap = &app.snapshot;
    let ram_mb = core::memory_mb();
    let ram_label = if ram_mb > 0.0 {
        format!("{ram_mb:.1} MB")
    } else {
        "—".to_string()
    };

    let admin_label = if snap.is_admin {
        t.about_admin_yes
    } else {
        t.about_admin_no
    };
    let engine_label = format!("SpoofDPI {} · Wintun", engine::ENGINE_VERSION);

    div()
        .id("about-scroll")
        .size_full()
        .px_4()
        .py_3()
        .flex()
        .flex_col()
        .gap_3()
        .overflow_y_scroll()
        .child(
            div()
                .w_full()
                .p_4()
                .rounded_xl()
                .bg(theme::bg_card())
                .border_1()
                .border_color(theme::border_subtle())
                .flex()
                .flex_col()
                .items_center()
                .gap_2p5()
                .child(
                    div()
                        .w(px(52.))
                        .h(px(52.))
                        .rounded_xl()
                        .bg(theme::cyan_bg())
                        .border_1()
                        .border_color(theme::cyan_border())
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(ui_icon(IconName::ShieldCheck, 28., theme::cyan())),
                )
                .child(
                    div()
                        .text_lg()
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(theme::text_primary())
                        .child(SharedString::from("LD FDPI")),
                )
                .child(
                    div()
                        .px_2()
                        .py(px(2.))
                        .rounded_full()
                        .bg(theme::bg_elevated())
                        .border_1()
                        .border_color(theme::border_strong())
                        .text_xs()
                        .text_color(theme::cyan())
                        .child(SharedString::from(format!("v{} · Pure Rust GPUI", core::APP_VERSION))),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme::text_muted())
                        .text_center()
                        .child(SharedString::from(t.about_desc)),
                ),
        )
        .child(
            div()
                .w_full()
                .rounded_xl()
                .bg(theme::bg_card())
                .border_1()
                .border_color(theme::border_subtle())
                .flex()
                .flex_col()
                .child(info_row(t.about_version, format!("v{}", core::APP_VERSION)))
                .child(div().h(px(1.)).bg(theme::border_subtle()))
                .child(info_row(t.about_engine, engine_label))
                .child(div().h(px(1.)).bg(theme::border_subtle()))
                .child(info_row(t.about_admin, admin_label.to_string()))
                .child(div().h(px(1.)).bg(theme::border_subtle()))
                .child(info_row("RAM", ram_label)),
        )
        .child(
            div()
                .w_full()
                .p_3()
                .rounded_xl()
                .bg(theme::bg_card())
                .border_1()
                .border_color(theme::border_subtle())
                .flex()
                .flex_col()
                .gap_1p5()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1p5()
                        .child(ui_icon(IconName::Shield, 14., theme::emerald_text()))
                        .child(
                            div()
                                .text_xs()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(theme::text_primary())
                                .child(SharedString::from(if lang.is_tr() {
                                    "Gizlilik & Güvenlik"
                                } else {
                                    "Privacy & Security"
                                })),
                        ),
                )
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(theme::text_muted())
                        .child(SharedString::from(t.about_privacy)),
                ),
        )
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .gap_2()
                .child(
                    div().flex_1().child(
                        Button::new("about-btn-website")
                            .w_full()
                            .outline()
                            .icon(ui_icon(IconName::Globe, 14., theme::cyan()))
                            .label(t.about_website)
                            .on_click(cx.listener(|this, _ev, _window, cx| {
                                if let Err(e) = updater::open_download_page() {
                                    this.set_toast(e, true, cx);
                                }
                            })),
                    ),
                )
                .child(
                    div().flex_1().child(
                        Button::new("about-btn-github")
                            .w_full()
                            .secondary()
                            .icon(ui_icon(IconName::ExternalLink, 14., theme::text_secondary()))
                            .label(t.about_github)
                            .on_click(cx.listener(|this, _ev, _window, cx| {
                                if let Err(e) = updater::open_github_page() {
                                    this.set_toast(e, true, cx);
                                }
                            })),
                    ),
                ),
        )
        .child(
            div()
                .text_size(px(10.))
                .text_color(theme::text_dim())
                .text_center()
                .child(SharedString::from("https://ttmadethat.shop/ld-fdpi")),
        )
        .into_any_element()
}

fn info_row(label: &'static str, value: String) -> gpui::Div {
    div()
        .w_full()
        .px_3()
        .py_2()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_2()
        .child(
            div()
                .text_xs()
                .text_color(theme::text_muted())
                .child(SharedString::from(label)),
        )
        .child(
            div()
                .text_xs()
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(theme::text_primary())
                .child(SharedString::from(value)),
        )
}
