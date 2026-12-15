//! Asymmetric `Highlights` Bento (1 lead card + 2 stacked side cards) shown
//! at the top of `Stores -> News -> Releases` in `Week` view.

use std::collections::HashMap;

use chrono::NaiveDate;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, MouseButton, ObjectFit,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, div, hsla, relative, rems,
};
use irori_core::GameId;
use irori_services::StoreReleaseItem;
use irori_ui::components::{ArtImage, art_image};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::surface::hairline_strong;
use irori_ui::{Route, navigate};

use super::cards::demo_store_url;
use super::model::highlight_day_label;
use crate::common::{card, plain_tooltip};
use crate::news::{NewsSection, tonal_badge};

impl NewsSection {
    pub(super) fn render_releases_highlights(
        &self,
        highlights: &[(NaiveDate, usize)],
        owned: &HashMap<u32, GameId>,
        wide: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let &(lead_date, lead_idx) = highlights.first()?;
        let lead = self.releases.combined.get(lead_idx)?;
        let side: Vec<(NaiveDate, &StoreReleaseItem)> = highlights
            .get(1..)
            .unwrap_or(&[])
            .iter()
            .filter_map(|&(d, idx)| Some((d, self.releases.combined.get(idx)?)))
            .collect();

        let lead_card = self.render_highlight_lead(lead_date, lead, owned, cx);
        let bento: AnyElement = if side.is_empty() {
            lead_card
        } else {
            let side_stack = v_flex().flex_1().min_w_0().gap_3().children(
                side.into_iter()
                    .map(|(d, item)| self.render_highlight_side(d, item, owned, cx)),
            );
            if wide {
                h_flex()
                    .w_full()
                    .items_stretch()
                    .gap_3p5()
                    .child(div().flex_basis(relative(0.52)).min_w_0().child(lead_card))
                    .child(div().flex_basis(relative(0.48)).min_w_0().child(side_stack))
                    .into_any_element()
            } else {
                v_flex()
                    .w_full()
                    .gap_3()
                    .child(lead_card)
                    .child(side_stack)
                    .into_any_element()
            }
        };

        Some(
            v_flex()
                .debug_selector(|| "releases-highlights".into())
                .w_full()
                .gap_2p5()
                .child(
                    div()
                        .text_xs()
                        .font_semibold()
                        .text_color(cx.theme().foreground)
                        .child(t("manage.news.releases.highlights")),
                )
                .child(bento)
                .into_any_element(),
        )
    }

    fn render_highlight_lead(
        &self,
        date: NaiveDate,
        item: &StoreReleaseItem,
        owned: &HashMap<u32, GameId>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let success = theme.success;
        let hover_border = hairline_strong(cx);
        let placeholder_bg = theme.muted.opacity(0.35);
        let free_fg = legible(
            success,
            &[theme.background, theme.secondary],
            TEXT_CONTRAST,
            cx,
        );

        let art: AnyElement = match item
            .header_image
            .as_deref()
            .map(|url| art_image(url, 640, false, cx))
        {
            Some(ArtImage::Ready(img)) => img
                .image_cache(&self.images)
                .size_full()
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            Some(ArtImage::Loading) => Skeleton::new().size_full().into_any_element(),
            Some(ArtImage::Missing) | None => h_flex()
                .size_full()
                .items_center()
                .justify_center()
                .bg(placeholder_bg)
                .child(
                    Icon::new(IconName::Gamepad2)
                        .size(rems(2.))
                        .text_color(muted.opacity(0.45)),
                )
                .into_any_element(),
        };

        let owned_id = owned.get(&item.appid).cloned();
        let open_url = irori_ui::web_url(&item.store_url);
        let demo_url = item.demo_appid.and_then(demo_store_url);
        let click_owned = owned_id.clone();
        let click_url = open_url.clone();
        let cta_owned = owned_id.clone();
        let cta_url = open_url.clone();

        let date_label = highlight_day_label(date);
        let meta = if item.genres.is_empty() {
            date_label
        } else {
            format!("{date_label} · {}", item.genres.join(" · "))
        };
        let (price_text, is_free_text): (SharedString, bool) = if item.is_free {
            (t("manage.news.releases.free"), true)
        } else if let Some(price) = &item.price_formatted {
            (SharedString::from(price.clone()), false)
        } else {
            (t("manage.news.releases.tba"), false)
        };

        let corner_bg = hsla(220. / 360., 0.28, 0.06, 0.78);
        let show_corner = item.is_full_release || owned_id.is_some();

        card(cx)
            .id(ElementId::Name(
                format!("release-hl-lead-{}", item.appid).into(),
            ))
            .w_full()
            .h_full()
            .keyboard_focusable(cx)
            .cursor_pointer()
            .p_0()
            .gap_0()
            .overflow_hidden()
            .hover(move |s| s.border_color(hover_border))
            .on_click(move |_, _, cx| {
                if let Some(id) = &click_owned {
                    navigate(Route::Game(id.clone()), cx);
                } else if let Some(url) = &click_url {
                    cx.open_url(url);
                }
            })
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(rems(9.5))
                    .overflow_hidden()
                    .child(art)
                    .when(show_corner, |box_el| {
                        box_el.child(
                            h_flex()
                                .absolute()
                                .top_2()
                                .right_2()
                                .gap_1()
                                .when(item.is_full_release, |r| {
                                    r.child(
                                        div()
                                            .px_2()
                                            .py_0p5()
                                            .rounded_full()
                                            .bg(corner_bg)
                                            .border_1()
                                            .border_color(hsla(184. / 360., 0.65, 0.58, 0.55))
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(hsla(184. / 360., 0.78, 0.74, 1.0))
                                            .child("1.0"),
                                    )
                                })
                                .when(owned_id.is_some(), |r| {
                                    r.child(
                                        div()
                                            .px_2()
                                            .py_0p5()
                                            .rounded_full()
                                            .bg(corner_bg)
                                            .border_1()
                                            .border_color(success.opacity(0.55))
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(success)
                                            .child(t("manage.news.releases.in_library")),
                                    )
                                }),
                        )
                    }),
            )
            .child(
                v_flex()
                    .flex_1()
                    .justify_between()
                    .p_3p5()
                    .gap_2()
                    .child(
                        v_flex()
                            .gap_1()
                            .child(div().text_xs().text_color(muted).truncate().child(meta))
                            .child(
                                div()
                                    .text_base()
                                    .font_semibold()
                                    .truncate()
                                    .child(item.name.clone()),
                            ),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1p5()
                                    .when_some(item.discount_pct, |r, pct| {
                                        r.child(tonal_badge(
                                            t_args(
                                                "manage.deals.discount",
                                                &[("percent", &pct.to_string())],
                                            ),
                                            success,
                                            cx,
                                        ))
                                    })
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_semibold()
                                            .when(is_free_text, |el| el.text_color(free_fg))
                                            .when(
                                                !item.is_free && item.price_formatted.is_none(),
                                                |el| el.text_color(muted),
                                            )
                                            .child(price_text),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1p5()
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .when_some(demo_url, |r, url| {
                                        r.child(
                                            Button::new(ElementId::Name(
                                                format!("release-hl-demo-{}", item.appid).into(),
                                            ))
                                            .xsmall()
                                            .outline()
                                            .rounded_full()
                                            .icon(IconName::Gamepad2)
                                            .label(t("manage.news.releases.demo"))
                                            .on_click(move |_, _, cx| {
                                                cx.stop_propagation();
                                                cx.open_url(&url);
                                            }),
                                        )
                                    })
                                    .child(
                                        Button::new(ElementId::Name(
                                            format!("release-hl-cta-{}", item.appid).into(),
                                        ))
                                        .xsmall()
                                        .primary()
                                        .rounded_full()
                                        .icon(if cta_owned.is_some() {
                                            IconName::Gamepad2
                                        } else {
                                            IconName::ExternalLink
                                        })
                                        .label(if cta_owned.is_some() {
                                            t("manage.news.about.open_game")
                                        } else {
                                            t("manage.news.releases.steam")
                                        })
                                        .on_click(
                                            move |_, _, cx| {
                                                cx.stop_propagation();
                                                if let Some(id) = &cta_owned {
                                                    navigate(Route::Game(id.clone()), cx);
                                                } else if let Some(url) = &cta_url {
                                                    cx.open_url(url);
                                                }
                                            },
                                        ),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_highlight_side(
        &self,
        date: NaiveDate,
        item: &StoreReleaseItem,
        owned: &HashMap<u32, GameId>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let art_img = item
            .header_image
            .as_deref()
            .map(|url| art_image(url, 460, false, cx));

        let theme = cx.theme();
        let radius = theme.radius;
        let muted = theme.muted_foreground;
        let success = theme.success;
        let hover_border = hairline_strong(cx);
        let placeholder_bg = theme.muted.opacity(0.35);
        let free_fg = legible(
            success,
            &[theme.background, theme.secondary],
            TEXT_CONTRAST,
            cx,
        );

        let art: AnyElement = match art_img {
            Some(ArtImage::Ready(img)) => img
                .image_cache(&self.images)
                .w(rems(9.2))
                .h_full()
                .min_h(rems(5.6))
                .flex_shrink_0()
                .rounded(radius)
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            Some(ArtImage::Loading) => Skeleton::new()
                .w(rems(9.2))
                .h(rems(5.6))
                .flex_shrink_0()
                .rounded(radius)
                .into_any_element(),
            Some(ArtImage::Missing) | None => h_flex()
                .w(rems(9.2))
                .h(rems(5.6))
                .flex_shrink_0()
                .rounded(radius)
                .bg(placeholder_bg)
                .items_center()
                .justify_center()
                .child(
                    Icon::new(IconName::Gamepad2)
                        .small()
                        .text_color(muted.opacity(0.45)),
                )
                .into_any_element(),
        };

        let owned_id = owned.get(&item.appid).cloned();
        let open_url = irori_ui::web_url(&item.store_url);
        let demo_url = item.demo_appid.and_then(demo_store_url);
        let store_tip = owned_id
            .is_none()
            .then(|| open_url.as_deref().and_then(irori_ui::web_url_display))
            .flatten();
        let date_label = highlight_day_label(date);
        let meta = match item.genres.first() {
            Some(g) => format!("{date_label} · {g}"),
            None => date_label,
        };
        let (price_text, is_free_text): (SharedString, bool) = if item.is_free {
            (t("manage.news.releases.free"), true)
        } else if let Some(price) = &item.price_formatted {
            (SharedString::from(price.clone()), false)
        } else {
            (t("manage.news.releases.tba"), false)
        };

        let click_owned = owned_id.clone();
        let click_url = open_url;

        card(cx)
            .id(ElementId::Name(
                format!("release-hl-side-{}", item.appid).into(),
            ))
            .flex_1()
            .w_full()
            .keyboard_focusable(cx)
            .cursor_pointer()
            .p_2p5()
            .gap_0()
            .hover(move |s| s.border_color(hover_border))
            .when_some(store_tip, |el, dest| {
                let tip = SharedString::from(dest);
                el.tooltip(move |window, cx| plain_tooltip(tip.clone(), window, cx))
            })
            .on_click(move |_, _, cx| {
                if let Some(id) = &click_owned {
                    navigate(Route::Game(id.clone()), cx);
                } else if let Some(url) = &click_url {
                    cx.open_url(url);
                }
            })
            .child(
                h_flex()
                    .size_full()
                    .items_stretch()
                    .gap_3()
                    .child(art)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .justify_between()
                            .gap_1p5()
                            .child(
                                v_flex()
                                    .gap_1()
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_1p5()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(muted)
                                                    .truncate()
                                                    .child(meta),
                                            )
                                            .when(item.is_full_release, |r| {
                                                r.child(tonal_badge("1.0", theme.info, cx))
                                            })
                                            .when(owned_id.is_some(), |r| {
                                                r.child(tonal_badge(
                                                    t("manage.news.releases.in_library"),
                                                    success,
                                                    cx,
                                                ))
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_semibold()
                                            .truncate()
                                            .child(item.name.clone()),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .w_full()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_1()
                                            .when_some(item.discount_pct, |r, pct| {
                                                r.child(tonal_badge(
                                                    t_args(
                                                        "manage.deals.discount",
                                                        &[("percent", &pct.to_string())],
                                                    ),
                                                    success,
                                                    cx,
                                                ))
                                            })
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_semibold()
                                                    .when(is_free_text, |el| el.text_color(free_fg))
                                                    .when(
                                                        !item.is_free
                                                            && item.price_formatted.is_none(),
                                                        |el| el.text_color(muted),
                                                    )
                                                    .child(price_text),
                                            ),
                                    )
                                    .when_some(demo_url, |r, url| {
                                        r.child(
                                            div()
                                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                    cx.stop_propagation();
                                                })
                                                .child(
                                                    Button::new(ElementId::Name(
                                                        format!("release-hl-sdemo-{}", item.appid)
                                                            .into(),
                                                    ))
                                                    .xsmall()
                                                    .outline()
                                                    .rounded_full()
                                                    .label(t("manage.news.releases.demo"))
                                                    .on_click(move |_, _, cx| {
                                                        cx.stop_propagation();
                                                        cx.open_url(&url);
                                                    }),
                                                ),
                                        )
                                    }),
                            ),
                    ),
            )
            .into_any_element()
    }
}
