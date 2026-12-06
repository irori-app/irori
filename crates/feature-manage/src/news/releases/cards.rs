//! Calendar day header and release capsule card rendering for the News
//! Releases weekly view.

use std::collections::HashMap;

use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, div, rems,
};
use irori_core::GameId;
use irori_services::StoreReleaseItem;
use irori_ui::components::{ArtImage, art_image};
use irori_ui::i18n::{t, t_args};
use irori_ui::{Route, navigate};

use super::model::{CachedCalendarDay, day_column_label, day_short_parts};
use crate::common::card;
use crate::news::NewsSection;

/// Fixed uniform height (in rem) of a release capsule in virtualized rows.
const RELEASE_CAPSULE_HEIGHT_REM: f32 = 10.75;
/// Requested thumbnail width for Steam `header.jpg` capsules (460x215 native,
/// rounds to the 480 bucket and hits `ArtStore`'s zero-decode passthrough).
const RELEASE_COVER_WIDTH: u32 = 460;

impl NewsSection {
    pub(super) fn render_calendar_day_header(
        &self,
        day: &CachedCalendarDay,
        collapsed: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;

        if collapsed {
            let (weekday, md) = day_short_parts(day.date);
            let empty_tip = t("manage.news.releases.day_empty");
            return v_flex()
                .id(ElementId::Name(format!("release-day-empty-{md}").into()))
                .debug_selector(|| "release-col-collapsed".into())
                .w(rems(4.5))
                .flex_shrink_0()
                .items_center()
                .rounded(theme.radius_lg)
                .border_1()
                .border_color(theme.border.opacity(0.6))
                .bg(theme.group_box.opacity(0.32))
                .p_2()
                .gap_0p5()
                .tooltip(move |window, cx| Tooltip::new(empty_tip.clone()).build(window, cx))
                .child(
                    div()
                        .text_xs()
                        .font_medium()
                        .text_color(muted)
                        .child(weekday),
                )
                .child(div().text_xs().text_color(muted).child(md))
                .into_any_element();
        }

        let border = if day.is_today {
            theme.primary.opacity(0.65)
        } else {
            theme.border
        };
        let header_fg = if day.is_today {
            theme.primary
        } else {
            theme.foreground
        };
        let bg = if day.is_today {
            theme.list_active.opacity(0.55)
        } else {
            theme.group_box.opacity(0.55)
        };
        let count_label = day.item_indices.len().to_string();

        h_flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .justify_between()
            .gap_1()
            .rounded(theme.radius_lg)
            .border_1()
            .border_color(border)
            .bg(bg)
            .px_2p5()
            .py_2()
            .child(
                div()
                    .text_xs()
                    .font_semibold()
                    .text_color(header_fg)
                    .truncate()
                    .child(day_column_label(day.date)),
            )
            .when(day.is_today, |r| {
                r.child(
                    Tag::primary()
                        .outline()
                        .xsmall()
                        .child(t("manage.news.releases.today")),
                )
            })
            .when(!day.is_today, |r| {
                r.child(div().text_xs().text_color(muted).child(count_label))
            })
            .into_any_element()
    }

    pub(super) fn render_calendar_capsule(
        &self,
        item: &StoreReleaseItem,
        date_badge: Option<SharedString>,
        owned: &HashMap<u32, GameId>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let placeholder_bg = theme.muted.opacity(0.35);
        let cover: AnyElement = match item
            .header_image
            .as_deref()
            .map(|url| art_image(url, RELEASE_COVER_WIDTH, false, cx))
        {
            Some(ArtImage::Ready(img)) => img
                .w_full()
                .h(rems(5.2))
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            Some(ArtImage::Loading) => Skeleton::new().w_full().h(rems(5.2)).into_any_element(),
            Some(ArtImage::Missing) | None => div()
                .w_full()
                .h(rems(5.2))
                .bg(placeholder_bg)
                .into_any_element(),
        };

        let price_label: Option<SharedString> = if item.is_free {
            Some(t("manage.news.releases.free"))
        } else {
            item.price_formatted
                .as_ref()
                .map(|p| SharedString::from(p.clone()))
        };
        let owned_id = owned.get(&item.appid).cloned();
        let open_url = irori_ui::web_url(&item.store_url);
        let click_owned = owned_id.clone();
        let click_url = open_url.clone();
        let store_tip = owned_id
            .is_none()
            .then(|| open_url.as_deref().and_then(irori_ui::web_url_display))
            .flatten();
        let first_genre = item.genres.first().cloned();

        card(cx)
            .id(ElementId::Name(
                format!("release-cap-{}", item.appid).into(),
            ))
            .h(rems(RELEASE_CAPSULE_HEIGHT_REM))
            .cursor_pointer()
            .p_0()
            .gap_0()
            .overflow_hidden()
            .when_some(store_tip, |el, dest| {
                el.tooltip(move |window, cx| Tooltip::new(dest.clone()).build(window, cx))
            })
            .on_click(move |_, _, cx| {
                if let Some(id) = &click_owned {
                    navigate(Route::Game(id.clone()), cx);
                } else if let Some(url) = &click_url {
                    cx.open_url(url);
                }
            })
            .child(cover)
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .p_2()
                    .gap_1()
                    .when_some(date_badge, |v, badge| {
                        v.child(div().text_xs().text_color(muted).truncate().child(badge))
                    })
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .truncate()
                            .child(item.name.clone()),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_1()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1()
                                    .when(item.is_full_release, |r| {
                                        r.child(Tag::info().outline().xsmall().child("1.0"))
                                    })
                                    .when_some(owned_id, |r, _| {
                                        r.child(
                                            Tag::success()
                                                .outline()
                                                .xsmall()
                                                .child(t("manage.news.releases.in_library")),
                                        )
                                    })
                                    .when_some(first_genre, |r, g| {
                                        r.child(div().text_xs().text_color(muted).child(g))
                                    }),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1()
                                    .when_some(item.discount_pct, |r, pct| {
                                        r.child(Tag::success().outline().xsmall().child(t_args(
                                            "manage.deals.discount",
                                            &[("percent", &pct.to_string())],
                                        )))
                                    })
                                    .when_some(price_label, |r, price| {
                                        r.child(div().text_xs().font_semibold().child(price))
                                    }),
                            ),
                    ),
            )
            .into_any_element()
    }
}
