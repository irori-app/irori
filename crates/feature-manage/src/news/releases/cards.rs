//! Clean 4-column release capsule cards for `Stores -> News -> Releases`:
//! top-right corner badges (`1.0`, `In library`), crisp 2-genre subtitle,
//! 1-line footer (`discount + price/Free/TBA` on left, optional `Demo` button
//! on right), and whole-card click to Library or Steam Store.

use std::collections::HashMap;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, MouseButton, ObjectFit,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, div, hsla, rems,
};
use irori_core::GameId;
use irori_services::StoreReleaseItem;
use irori_ui::components::{ArtImage, art_image};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::surface::hairline_strong;
use irori_ui::{Route, navigate};

use crate::common::{card, plain_tooltip};
use crate::news::{NewsSection, tonal_badge};

/// Fixed uniform height (in rem) of a release capsule in virtualized rows.
const RELEASE_CAPSULE_HEIGHT_REM: f32 = 12.2;
/// Requested thumbnail width for Steam `header.jpg` capsules (460x215 native).
const RELEASE_COVER_WIDTH: u32 = 460;

/// Validated Steam store URL for a release's playable demo app ID.
pub(super) fn demo_store_url(demo_appid: u32) -> Option<String> {
    if demo_appid == 0 {
        return None;
    }
    irori_ui::web_url(&format!("https://store.steampowered.com/app/{demo_appid}/"))
}

impl NewsSection {
    pub(super) fn render_calendar_capsule(
        &self,
        item: &StoreReleaseItem,
        date_badge: Option<SharedString>,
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

        let cover_img: AnyElement = match item
            .header_image
            .as_deref()
            .map(|url| art_image(url, RELEASE_COVER_WIDTH, false, cx))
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
                        .size(rems(1.4))
                        .text_color(muted.opacity(0.45)),
                )
                .into_any_element(),
        };

        let owned_id = owned.get(&item.appid).cloned();
        let open_url = irori_ui::web_url(&item.store_url);
        let demo_url = item.demo_appid.and_then(demo_store_url);
        let click_owned = owned_id.clone();
        let click_url = open_url.clone();
        let store_tip = owned_id
            .is_none()
            .then(|| open_url.as_deref().and_then(irori_ui::web_url_display))
            .flatten();

        let genres_line = if item.genres.is_empty() {
            String::new()
        } else {
            item.genres
                .iter()
                .take(2)
                .cloned()
                .collect::<Vec<_>>()
                .join(" · ")
        };
        let (price_label, is_free_text): (SharedString, bool) = if item.is_free {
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
                format!("release-cap-{}", item.appid).into(),
            ))
            .h(rems(RELEASE_CAPSULE_HEIGHT_REM))
            .keyboard_focusable(cx)
            .cursor_pointer()
            .p_0()
            .gap_0()
            .overflow_hidden()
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
                div()
                    .relative()
                    .w_full()
                    .h(rems(6.2))
                    .overflow_hidden()
                    .child(cover_img)
                    .when(show_corner, |box_el| {
                        box_el.child(
                            h_flex()
                                .absolute()
                                .top_1p5()
                                .right_1p5()
                                .gap_1()
                                .when(item.is_full_release, |r| {
                                    r.child(
                                        div()
                                            .px_1p5()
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
                                            .px_1p5()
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
                    .min_h_0()
                    .overflow_hidden()
                    .justify_between()
                    .p_2p5()
                    .gap_1()
                    .child(
                        v_flex()
                            .gap_0p5()
                            .when_some(date_badge, |v, badge| {
                                v.child(div().text_xs().text_color(muted).truncate().child(badge))
                            })
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .truncate()
                                    .child(item.name.clone()),
                            )
                            .when(!genres_line.is_empty(), |v| {
                                v.child(
                                    div()
                                        .text_xs()
                                        .text_color(muted)
                                        .truncate()
                                        .child(genres_line),
                                )
                            }),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_1p5()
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
                                                !item.is_free && item.price_formatted.is_none(),
                                                |el| el.text_color(muted),
                                            )
                                            .child(price_label),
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
                                                format!("release-cap-demo-{}", item.appid).into(),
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
            )
            .into_any_element()
    }
}
