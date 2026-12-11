//! News sources dialog for `Stores -> News -> Gaming news`: toggles the 5
//! built-in gaming-only RSS presets and adds or removes custom RSS/Atom feeds.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::InputState;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, ElementId, InteractiveElement as _, IntoElement as _,
    ParentElement as _, Styled as _, Window, div, rems,
};
use irori_services::{CustomFeed, PRESET_FEEDS, validate_feed_url};
use irori_ui::i18n::t;
use irori_ui::style::visible_size;
use irori_ui::surface::{hairline_color, icon_halo};
use irori_ui::toast::Toast;

use super::{NewsSection, now_unix};
use crate::common::{capsule_input, info_tip, notify_success};

impl NewsSection {
    pub(super) fn open_sources_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name_input = cx
            .new(|cx| InputState::new(window, cx).placeholder(t("manage.news.gaming.custom_name")));
        let url_input = cx
            .new(|cx| InputState::new(window, cx).placeholder(t("manage.news.gaming.custom_url")));
        let view = cx.entity();
        let vis = visible_size(window);
        let rem = window.rem_size();
        let max_body_h = (vis.height - rem * 14.).clamp(rem * 16., rem * 34.);

        window.open_dialog(cx, move |dialog, window, cx| {
            let cfg = view.read(cx).gaming.config.clone();
            let theme = cx.theme();
            let muted = theme.muted_foreground;
            let info = theme.info;
            let border = hairline_color(cx);
            let list_bg = theme.secondary.opacity(0.55);
            let radius = theme.radius_lg;
            let name_in = name_input.clone();
            let url_in = url_input.clone();

            let mut presets_list = v_flex()
                .w_full()
                .rounded(radius)
                .border_1()
                .border_color(border)
                .bg(list_bg)
                .overflow_hidden();
            for (ix, preset) in PRESET_FEEDS.iter().enumerate() {
                let enabled = !cfg.disabled_presets.iter().any(|d| d == preset.id);
                let preset_id = preset.id.to_string();
                let view_toggle = view.clone();
                let display_url =
                    irori_ui::web_url_display(preset.url).unwrap_or_else(|| preset.url.to_string());
                presets_list = presets_list.child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .px_3()
                        .py_2p5()
                        .when(ix > 0, |row| row.border_t_1().border_color(border))
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .items_center()
                                .gap_2p5()
                                .child(icon_halo(
                                    IconName::Radio,
                                    if enabled { info } else { muted },
                                    rems(1.55),
                                    cx,
                                ))
                                .child(
                                    v_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .gap_0p5()
                                        .child(div().text_sm().font_medium().child(preset.name))
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(muted)
                                                .truncate()
                                                .child(display_url),
                                        ),
                                ),
                        )
                        .child(
                            Switch::new(ElementId::Name(format!("preset-sw-{}", preset.id).into()))
                                .checked(enabled)
                                .on_click(move |checked, window, cx| {
                                    let pid = preset_id.clone();
                                    let on = *checked;
                                    view_toggle.update(cx, |this, cx| {
                                        let mut next = this.gaming.config.clone();
                                        next.disabled_presets.retain(|d| d != &pid);
                                        if !on {
                                            next.disabled_presets.push(pid);
                                        }
                                        this.save_config_and_reload(next, window, cx);
                                    });
                                }),
                        ),
                );
            }

            let custom_list = (!cfg.custom_feeds.is_empty()).then(|| {
                let mut list = v_flex()
                    .w_full()
                    .rounded(radius)
                    .border_1()
                    .border_color(border)
                    .bg(list_bg)
                    .overflow_hidden();
                for (ix, custom) in cfg.custom_feeds.iter().enumerate() {
                    let remove_id = custom.id.clone();
                    let view_rm = view.clone();
                    let display_url = irori_ui::web_url_display(&custom.url)
                        .unwrap_or_else(|| custom.url.clone());
                    list = list.child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .px_3()
                            .py_2()
                            .when(ix > 0, |row| row.border_t_1().border_color(border))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_medium()
                                            .truncate()
                                            .child(custom.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(muted)
                                            .truncate()
                                            .child(display_url),
                                    ),
                            )
                            .child(
                                Button::new(ElementId::Name(
                                    format!("custom-rm-{}", custom.id).into(),
                                ))
                                .xsmall()
                                .ghost()
                                .rounded_full()
                                .icon(IconName::Trash)
                                .label(t("manage.news.gaming.remove_feed"))
                                .on_click(move |_, window, cx| {
                                    let rid = remove_id.clone();
                                    view_rm.update(cx, |this, cx| {
                                        let mut next = this.gaming.config.clone();
                                        next.custom_feeds.retain(|f| f.id != rid);
                                        this.save_config_and_reload(next, window, cx);
                                    });
                                }),
                            ),
                    );
                }
                list
            });

            let name_field = capsule_input(
                &name_in,
                Some(
                    Icon::new(IconName::Tag)
                        .small()
                        .text_color(muted)
                        .into_any_element(),
                ),
                true,
                true,
                window,
                cx,
            );
            let url_field = capsule_input(
                &url_in,
                Some(
                    Icon::new(IconName::Link)
                        .small()
                        .text_color(muted)
                        .into_any_element(),
                ),
                true,
                true,
                window,
                cx,
            );

            let view_add = view.clone();
            let add_name = name_in.clone();
            let add_url = url_in.clone();

            dialog
                .title(t("manage.news.gaming.sources_title"))
                .child(
                    div()
                        .id("news-sources-dialog-scroll")
                        .w_full()
                        .max_h(max_body_h)
                        .overflow_y_scrollbar()
                        .pr_1()
                        .child(
                            v_flex()
                                .w_full()
                                .gap_4()
                                .child(
                                    v_flex()
                                        .w_full()
                                        .gap_2()
                                        .child(
                                            h_flex()
                                                .items_center()
                                                .gap_1()
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .font_semibold()
                                                        .text_color(muted)
                                                        .child(t(
                                                            "manage.news.gaming.presets_heading",
                                                        )),
                                                )
                                                .child(info_tip(
                                                    "news-sources-info",
                                                    t("manage.news.gaming.sources_tip"),
                                                    cx,
                                                )),
                                        )
                                        .child(presets_list),
                                )
                                .child(
                                    v_flex()
                                        .w_full()
                                        .gap_2()
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_semibold()
                                                .text_color(muted)
                                                .child(t("manage.news.gaming.custom_heading")),
                                        )
                                        .children(custom_list)
                                        .child(name_field)
                                        .child(url_field)
                                        .child(
                                            h_flex().w_full().justify_end().pt_0p5().child(
                                                Button::new("gaming-add-custom")
                                                    .small()
                                                    .outline()
                                                    .rounded_full()
                                                    .icon(IconName::Plus)
                                                    .label(t("manage.news.gaming.add_feed"))
                                                    .on_click(move |_, window, cx| {
                                                        let raw_url =
                                                            add_url.read(cx).value().to_string();
                                                        let valid_url =
                                                            match validate_feed_url(&raw_url) {
                                                                Ok(u) => u,
                                                                Err(_) => {
                                                                    Toast::error(t(
                                                                        "manage.news.gaming.invalid_url",
                                                                    ))
                                                                    .push(window, cx);
                                                                    return;
                                                                }
                                                            };
                                                        let raw_name = add_name
                                                            .read(cx)
                                                            .value()
                                                            .trim()
                                                            .to_string();
                                                        let label = if raw_name.is_empty() {
                                                            valid_url.clone()
                                                        } else {
                                                            raw_name
                                                        };
                                                        let id = format!("custom-{}", now_unix());
                                                        view_add.update(cx, |this, cx| {
                                                            let mut next =
                                                                this.gaming.config.clone();
                                                            if !next
                                                                .custom_feeds
                                                                .iter()
                                                                .any(|f| f.url == valid_url)
                                                            {
                                                                next.custom_feeds.push(
                                                                    CustomFeed {
                                                                        id,
                                                                        name: label,
                                                                        url: valid_url,
                                                                    },
                                                                );
                                                            }
                                                            this.save_config_and_reload(
                                                                next, window, cx,
                                                            );
                                                        });
                                                        add_name.update(cx, |i, cx| {
                                                            i.set_value("", window, cx);
                                                        });
                                                        add_url.update(cx, |i, cx| {
                                                            i.set_value("", window, cx);
                                                        });
                                                        notify_success(
                                                            t("manage.news.gaming.feed_saved"),
                                                            window,
                                                            cx,
                                                        );
                                                    }),
                                            ),
                                        ),
                                ),
                        ),
                )
                .footer(
                    DialogFooter::new().child(
                        Button::new("gaming-sources-done")
                            .small()
                            .primary()
                            .rounded_full()
                            .label(t("manage.news.gaming.close"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
                )
        });
    }
}
