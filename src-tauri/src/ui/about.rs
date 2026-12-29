//! About tab: centered architectural monogram hero, metadata chips, unified link & info card.

use gpui::{
    AnyElement, BoxShadow, Context, FontWeight, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, div, px, rgba,
};
use gpui_kit_assets::IconName;

use crate::core;
use crate::engine;
use crate::updater;

use super::components::{hairline, icon_badge, ld_monogram, surface_card, ui_icon};
use super::i18n::{self, Lang};
use super::theme;
use super::LdFdpiApp;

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
    let stack_line = if lang.is_tr() {
        format!("Saf Rust · GPUI · SpoofDPI {}", engine::ENGINE_VERSION)
    } else {
        format!("Pure Rust · GPUI · SpoofDPI {}", engine::ENGINE_VERSION)
    };

    let hero = div()
        .relative()
        .w_full()
        .pt_5()
        .pb_4()
        .px_4()
        .flex()
        .flex_col()
        .items_center()
        .gap_2p5()
        .child(
            div()
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .absolute()
                        .w(px(72.))
                        .h(px(72.))
                        .rounded_full()
                        .bg(rgba(0x00000000))
                        .shadow(vec![
                            BoxShadow::new(px(0.), px(0.), rgba(0x38BDF824).into())
                                .blur_radius(px(36.))
                                .spread_radius(px(10.)),
                        ]),
                )
                .child(ld_monogram(56.)),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .text_size(px(20.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme::text_primary())
                        .child(SharedString::from("LD FDPI")),
                )
                .child(
                    div()
                        .px_2()
                        .py(px(2.))
                        .rounded_full()
                        .bg(theme::sky_pill_bg())
                        .border_1()
                        .border_color(theme::sky_pill_border())
                        .text_size(px(10.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme::sky())
                        .child(SharedString::from(format!("v{}", core::APP_VERSION))),
                ),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme::text_muted())
                .text_center()
                .child(SharedString::from(t.about_desc)),
        )
        .child(
            div()
                .px_2p5()
                .py_1()
                .rounded_full()
                .bg(theme::bg_rail())
                .border_1()
                .border_color(theme::border_subtle())
                .text_size(px(10.))
                .text_color(theme::text_secondary())
                .child(SharedString::from(stack_line)),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .child(meta_pill(
                    t.about_admin,
                    admin_label,
                    if snap.is_admin {
                        theme::emerald_text()
                    } else {
                        theme::amber_text()
                    },
                ))
                .child(meta_pill("RAM", &ram_label, theme::sky())),
        );

    let card = surface_card()
        .child(link_row(
            "about-row-website",
            IconName::Globe,
            theme::sky(),
            theme::sky_pill_bg(),
            theme::sky_pill_border(),
            t.about_website,
            "ttmadethat.shop/ld-fdpi",
            true,
            cx.listener(|this, _ev, _window, cx| {
                if let Err(e) = updater::open_download_page() {
                    this.set_toast(e, true, cx);
                }
            }),
        ))
        .child(hairline())
        .child(link_row(
            "about-row-github",
            IconName::Github,
            theme::text_primary(),
            theme::bg_elevated(),
            theme::border_button(),
            t.about_github,
            "github.com/LilDosto/LD-FDPI",
            true,
            cx.listener(|this, _ev, _window, cx| {
                if let Err(e) = updater::open_github_page() {
                    this.set_toast(e, true, cx);
                }
            }),
        ))
        .child(hairline())
        .child(info_row_card(
            IconName::Lock,
            theme::emerald_text(),
            theme::emerald_bg(),
            theme::emerald_border(),
            if lang.is_tr() { "Gizlilik" } else { "Privacy" },
            t.about_privacy,
        ))
        .child(hairline())
        .child(info_row_card(
            IconName::Scale,
            theme::amber_text(),
            theme::amber_bg(),
            theme::amber_border(),
            if lang.is_tr() {
                "Açık Kaynak Lisansları"
            } else {
                "Open Source Licenses"
            },
            "MIT · SpoofDPI · Wintun · GPUI",
        ))
        .child(hairline())
        .child(link_row(
            "about-row-folder",
            IconName::FolderOpen,
            theme::cyan(),
            theme::cyan_bg(),
            theme::cyan_border(),
            t.adv_open_folder,
            "%LOCALAPPDATA%\\LD-FDPI",
            true,
            cx.listener(|this, _ev, _window, cx| {
                if let Err(e) = this.core.open_data_folder() {
                    this.set_toast(e, true, cx);
                }
            }),
        ));

    div()
        .id("about-scroll")
        .size_full()
        .px_4()
        .pb_4()
        .flex()
        .flex_col()
        .gap_3()
        .overflow_y_scroll()
        .child(hero)
        .child(card)
        .into_any_element()
}

fn meta_pill(label: &'static str, value: &str, value_color: gpui::Hsla) -> gpui::Div {
    div()
        .px_2p5()
        .py_1()
        .rounded_full()
        .bg(theme::bg_card())
        .border_1()
        .border_color(theme::border_subtle())
        .flex()
        .flex_row()
        .items_center()
        .gap_1p5()
        .text_size(px(10.))
        .child(
            div()
                .text_color(theme::text_dim())
                .child(SharedString::from(label)),
        )
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(value_color)
                .child(SharedString::from(value.to_string())),
        )
}

#[allow(clippy::too_many_arguments)]
fn link_row(
    id: &'static str,
    icon: IconName,
    icon_color: gpui::Hsla,
    icon_bg: gpui::Hsla,
    icon_border: gpui::Hsla,
    title: &'static str,
    subtitle: &'static str,
    show_arrow: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .w_full()
        .px_3()
        .py_2p5()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_2p5()
        .cursor_pointer()
        .hover(|s| s.bg(theme::bg_row_hover()))
        .on_click(on_click)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_row()
                .items_center()
                .gap_2p5()
                .child(icon_badge(icon, 30., 15., icon_bg, icon_border, icon_color))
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
                                .child(SharedString::from(title)),
                        )
                        .child(
                            div()
                                .text_size(px(10.))
                                .text_color(theme::text_muted())
                                .truncate()
                                .child(SharedString::from(subtitle)),
                        ),
                ),
        )
        .child(if show_arrow {
            ui_icon(IconName::ArrowUpRight, 14., theme::text_dim())
        } else {
            ui_icon(IconName::ChevronRight, 14., theme::text_dim())
        })
}

fn info_row_card(
    icon: IconName,
    icon_color: gpui::Hsla,
    icon_bg: gpui::Hsla,
    icon_border: gpui::Hsla,
    title: &'static str,
    subtitle: &'static str,
) -> gpui::Div {
    div()
        .w_full()
        .px_3()
        .py_2p5()
        .flex()
        .flex_row()
        .items_start()
        .gap_2p5()
        .child(icon_badge(icon, 30., 15., icon_bg, icon_border, icon_color))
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
                        .text_color(theme::text_primary())
                        .child(SharedString::from(title)),
                )
                .child(
                    div()
                        .text_size(px(10.))
                        .text_color(theme::text_muted())
                        .child(SharedString::from(subtitle)),
                ),
        )
}
