//! Release cards, Highlights Bento, and Day Strip for `Stores -> News -> Releases`.

use std::collections::HashMap;

use chrono::{Datelike as _, NaiveDate};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, ElementId, Entity, InteractiveElement as _, IntoElement,
    MouseButton, ObjectFit, ParentElement as _, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, div, hsla, px, relative, rems,
};
use irori_core::GameId;
use irori_services_discover::StoreReleaseItem;
use irori_ui::art::LruImageCache;
use irori_ui::components::{ArtImage, art_image, status_dot};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::surface::{hairline_strong, hover_wash};
use irori_ui::theme::UiColors;
use irori_ui::{Route, navigate};

use super::model::{CachedCalendarDay, highlight_day_label, weekday};
use crate::common::{card, muted_xs, plain_tooltip, scrim_overlay};
use crate::news::widgets::{art_box, count_badge, eid, join_meta, pill_btn};
use crate::news::{NewsSection, tonal_badge};

const RELEASE_CAPSULE_HEIGHT_REM: f32 = 16.;

fn platforms(item: &StoreReleaseItem) -> SharedString {
    let mut labels = Vec::new();
    if item.windows {
        labels.push(t("manage.news.releases.windows"));
    }
    if item.linux {
        labels.push(t("manage.news.releases.linux"));
    }
    if item.macos {
        labels.push(t("manage.news.releases.macos"));
    }
    labels.join(" · ").into()
}

fn open_release(owned_id: &Option<GameId>, url: &Option<String>, cx: &mut App) {
    if let Some(id) = owned_id {
        navigate(Route::Game(id.clone()), cx);
    } else if let Some(u) = url {
        cx.open_url(u);
    }
}

fn release_card_shell(
    id_prefix: &'static str,
    item: &StoreReleaseItem,
    owned_id: Option<GameId>,
    cx: &App,
) -> Stateful<Div> {
    let open_url = irori_ui::web_url(&item.store_url);
    let hover_border = hairline_strong(cx);
    let action = if owned_id.is_some() {
        t("manage.news.about.open_game")
    } else {
        t("manage.news.releases.steam")
    };
    let dest = owned_id
        .is_none()
        .then(|| open_url.as_deref().and_then(irori_ui::web_url_display))
        .flatten();
    let tip = crate::news::widgets::join_meta(&[
        action.as_ref(),
        &item.name,
        dest.as_deref().unwrap_or_default(),
    ]);
    let available = owned_id.is_some() || open_url.is_some();
    let sid = format!("{id_prefix}-{}", item.appid);
    card(cx)
        .id(eid(sid.clone()))
        .debug_selector(move || sid.clone())
        .gap_0()
        .overflow_hidden()
        .when(available, |card| {
            card.keyboard_focusable(cx)
                .cursor_pointer()
                .hover(move |s| s.border_color(hover_border))
                .tooltip(move |window, cx| plain_tooltip(tip.clone(), window, cx))
                .on_click(move |_, _, cx| open_release(&owned_id, &open_url, cx))
        })
}

fn release_art_header(
    item: &StoreReleaseItem,
    is_owned: bool,
    images: &Entity<LruImageCache>,
    cx: &mut App,
) -> Div {
    let (width, height, icon_sz) = (640, rems(7.6), rems(1.4));
    let badges = (item.is_full_release || is_owned).then(|| {
        let success = UiColors::of(cx).success;
        let corner_bg = hsla(220. / 360., 0.28, 0.06, 0.78);
        let pad = rems(0.375);
        let pill = |border, fg, label: SharedString| {
            div()
                .px(pad)
                .py_0p5()
                .rounded_full()
                .bg(corner_bg)
                .border_1()
                .border_color(border)
                .text_xs()
                .font_semibold()
                .text_color(fg)
                .child(label)
        };
        h_flex()
            .absolute()
            .top(pad)
            .right(pad)
            .gap_1()
            .when(item.is_full_release, |r| {
                r.child(pill(
                    hsla(184. / 360., 0.65, 0.58, 0.55),
                    hsla(184. / 360., 0.78, 0.74, 1.0),
                    "1.0".into(),
                ))
            })
            .when(is_owned, |r| {
                r.child(pill(
                    success.opacity(0.55),
                    success,
                    t("manage.news.releases.in_library"),
                ))
            })
    });
    art_box(
        item.header_image.as_deref().or(item.hero_image.as_deref()),
        width,
        Some(images),
        Some((IconName::Gamepad2, icon_sz)),
        true,
        cx,
    )
    .relative()
    .w_full()
    .h(height)
    .flex_shrink_0()
    .children(badges)
}

fn release_footer(
    item: &StoreReleaseItem,
    demo_prefix: &'static str,
    large: bool,
    extra_cta: Option<AnyElement>,
    cx: &App,
) -> Div {
    let c = UiColors::of(cx);
    let (price_label, is_free): (SharedString, bool) = if item.is_free {
        (t("manage.news.releases.free"), true)
    } else if let Some(price) = item
        .price_formatted
        .as_ref()
        .filter(|s| !s.trim().is_empty())
    {
        (SharedString::from(price.clone()), false)
    } else {
        (t("manage.news.releases.tba"), false)
    };
    let price = h_flex()
        .min_w_0()
        .items_center()
        .gap(if large { rems(0.375) } else { rems(0.25) })
        .when_some(item.discount_pct.filter(|&p| p > 0), |r, pct| {
            r.child(tonal_badge(
                t_args("manage.deals.discount", &[("percent", &pct.to_string())]),
                c.success,
                cx,
            ))
        })
        .child(
            div()
                .when(large, |d| d.text_lg())
                .when(!large, |d| d.text_sm())
                .font_semibold()
                .when(is_free, |el| el.text_color(c.success_fg))
                .when(!item.is_free && item.price_formatted.is_none(), |el| {
                    el.text_color(c.muted)
                })
                .min_w_0()
                .truncate()
                .child(price_label),
        );

    let demo_btn = item
        .demo_appid
        .filter(|&id| id != 0)
        .and_then(|id| irori_ui::web_url(&format!("https://store.steampowered.com/app/{id}/")))
        .map(|url| {
            Button::new(eid(format!("{demo_prefix}-{}", item.appid)))
                .small()
                .min_h(rems(2.))
                .tooltip(crate::news::widgets::join_meta(&[
                    t("manage.news.releases.demo_tip").as_ref(),
                    &item.name,
                ]))
                .accessibility_label(t("manage.news.releases.demo_tip"))
                .secondary()
                .rounded(gpui_kit::px(999.))
                .when(large, |b| b.icon(IconName::Gamepad2))
                .label(t("manage.news.releases.demo"))
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    cx.open_url(&url);
                })
        });
    let trailing = (demo_btn.is_some() || extra_cta.is_some()).then(|| {
        h_flex()
            .items_center()
            .flex_wrap()
            .gap_1p5()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .children(demo_btn)
            .children(extra_cta)
    });

    h_flex()
        .items_center()
        .justify_between()
        .when(!large, |el| el.w_full())
        .when(large, |el| el.gap_3())
        .flex_wrap()
        .gap(if large { rems(0.5) } else { rems(0.375) })
        .child(price)
        .children(trailing)
}

fn day_strip_pill(
    id: ElementId,
    label: SharedString,
    day: Option<u32>,
    count: usize,
    active: bool,
    is_today: bool,
    cx: &App,
) -> Stateful<Div> {
    let c = UiColors::of(cx);
    let active_fg = legible(c.primary, &[c.bg, c.secondary], TEXT_CONTRAST, cx);
    let (hover_border, hover_bg) = (hairline_strong(cx), hover_wash(cx));
    let (border, bg) = if active {
        (c.primary.opacity(0.85), c.primary.opacity(0.18))
    } else {
        (c.hairline.opacity(0.), c.secondary.opacity(0.))
    };
    let text = v_flex()
        .min_w_0()
        .text_color(if active { active_fg } else { c.fg })
        .child(
            div()
                .when(day.is_some(), |d| d.text_xs())
                .when(day.is_none(), |d| d.text_sm().font_semibold())
                .truncate()
                .child(label),
        )
        .when_some(day, |v, d| {
            v.child(
                h_flex()
                    .items_center()
                    .gap_1p5()
                    .text_lg()
                    .font_bold()
                    .line_height(relative(1.02))
                    .child(d.to_string())
                    .when(is_today, |el| el.child(status_dot(px(6.), c.primary))),
            )
        });
    h_flex()
        .id(id)
        .keyboard_focusable(cx)
        .cursor_pointer()
        .h(rems(3.05))
        .items_center()
        .rounded(cx.theme().radius_lg)
        .border_1()
        .border_color(border)
        .bg(bg)
        .when(!active, |el| {
            el.hover(move |s| s.bg(hover_bg).border_color(hover_border))
        })
        .child(text)
        .when(count > 0, |el| el.child(count_badge(count, active, cx)))
}

impl NewsSection {
    // Defer grid downloads until paint reaches the viewport. The lead is queued first.
    fn visible_release_art(
        &self,
        item: &StoreReleaseItem,
        owned: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let app = item.appid;
        if self.releases.visible_art.contains(&app) {
            return release_art_header(item, owned, &self.images, cx);
        }
        let view = cx.entity().downgrade();
        let generation = self.releases.snapshot_gen;
        div()
            .h(rems(7.6))
            .w_full()
            .flex_shrink_0()
            .bg(UiColors::of(cx).secondary)
            .child(
                gpui_kit::canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        let visible = irori_ui::style::visible_bounds(window);
                        if bounds.bottom() >= visible.top()
                            && bounds.top() <= visible.bottom() + window.rem_size() * 8.
                        {
                            cx.defer(move |cx| {
                                if let Err(error) = view.update(cx, |this, cx| {
                                    if this.releases.snapshot_gen == generation
                                        && this.releases.visible_art.insert(app)
                                    {
                                        cx.notify();
                                    }
                                }) {
                                    tracing::debug!("News view closed: {error}");
                                }
                            });
                        }
                    },
                )
                .size_full(),
            )
    }

    pub(super) fn render_calendar_capsule(
        &self,
        item: &StoreReleaseItem,
        owned: &HashMap<u32, GameId>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let owned_id = owned.get(&item.appid).cloned();
        let is_owned = owned_id.is_some();
        let genres = item
            .genres
            .iter()
            .take(2)
            .cloned()
            .collect::<Vec<_>>()
            .join(" · ");
        let supported = platforms(item);
        let text = v_flex()
            .gap_0p5()
            .child(
                div()
                    .text_base()
                    .font_bold()
                    .line_height(relative(1.2))
                    .line_clamp(2)
                    .child(item.name.clone()),
            )
            .when(!genres.is_empty(), |v| {
                v.child(muted_xs(genres, cx).truncate())
            })
            .when(!supported.is_empty(), |v| {
                v.child(muted_xs(supported, cx).truncate())
            });

        release_card_shell("release-cap", item, owned_id, cx)
            .h(rems(RELEASE_CAPSULE_HEIGHT_REM))
            .p_0()
            .child(self.visible_release_art(item, is_owned, cx))
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .justify_between()
                    .p_2p5()
                    .gap_1()
                    .child(text)
                    .child(release_footer(item, "release-cap-demo", false, None, cx)),
            )
            .into_any_element()
    }

    pub(super) fn render_highlight_lead(
        &self,
        date: NaiveDate,
        item: &StoreReleaseItem,
        owned: &HashMap<u32, GameId>,
        wide: bool,
        height: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let owned_id = owned.get(&item.appid).cloned();
        let is_owned = owned_id.is_some();
        let (cta_owned, cta_url) = (owned_id.clone(), irori_ui::web_url(&item.store_url));
        let date_label = highlight_day_label(date);
        let meta = if item.genres.is_empty() {
            date_label
        } else {
            format!("{date_label} · {}", item.genres.join(" · "))
        };
        let (cta_icon, cta_label) = if is_owned {
            (IconName::Gamepad2, t("manage.news.about.open_game"))
        } else {
            (IconName::ExternalLink, t("manage.news.releases.steam"))
        };
        let cta = (cta_owned.is_some() || cta_url.is_some()).then(|| {
            pill_btn(
                eid(format!("release-hl-cta-{}", item.appid)),
                cta_icon,
                cta_label.clone(),
                true,
            )
            .tooltip(join_meta(&[cta_label.as_ref(), &item.name]))
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                open_release(&cta_owned, &cta_url, cx);
            })
            .into_any_element()
        });
        let panoramic = item.hero_image.as_deref().and_then(|url| {
            let art = art_image(url, 1920, false, cx);
            let ArtImage::Ready(image) = art else {
                return None;
            };
            let fresh = irori_ui::components::art_is_fresh(url, 1920, false, cx);
            Some(
                div()
                    .absolute()
                    .inset_0()
                    .child(irori_ui::components::art_arrival(
                        eid(format!("release-art-{}", item.appid)),
                        fresh,
                        image
                            .image_cache(&self.images)
                            .size_full()
                            .object_fit(ObjectFit::Cover),
                    )),
            )
        });
        let capsule = if panoramic.is_none() {
            item.header_image.as_deref()
        } else {
            None
        };
        let h = if item.hero_image.is_some() {
            height
        } else if capsule.is_some() {
            height.min(15.)
        } else {
            7.
        };
        let has_art = item.hero_image.is_some() || capsule.is_some();
        let (fg, sub) = crate::news::widgets::hero_ink(has_art, 0.94, cx);
        let ink = hsla(220. / 360., 0.28, 0.055, 1.);
        let highlight = if self.releases.selected_day.is_some() {
            t("manage.news.releases.day_highlight")
        } else {
            t("manage.news.releases.highlights")
        };
        let c = UiColors::of(cx);
        let tone = if has_art {
            legible(c.primary, &[ink], TEXT_CONTRAST, cx)
        } else {
            legible(c.primary, &[c.bg, c.secondary], TEXT_CONTRAST, cx)
        };
        let title = v_flex()
            .min_w_0()
            .gap_1p5()
            .when(wide, |v| v.flex_1())
            .when(!wide, |v| v.w_full())
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .font_semibold()
                    .text_sm()
                    .text_color(tone)
                    .child(Icon::new(IconName::Star).small())
                    .child(highlight)
                    .when(is_owned, |r| {
                        r.child(tonal_badge(
                            t("manage.news.releases.in_library"),
                            c.success,
                            cx,
                        ))
                    }),
            )
            .child(
                div()
                    .text_size(rems(if wide { 2. } else { 1.5 }))
                    .font_bold()
                    .line_height(relative(1.14))
                    .line_clamp(2)
                    .child(item.name.clone()),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(sub)
                    .line_clamp(2)
                    .child(join_meta(&[&meta, platforms(item).as_ref()])),
            );
        let actions = release_footer(item, "release-hl-demo", true, cta, cx);
        let copy = h_flex()
            .w_full()
            .max_w(rems(58.))
            .items_end()
            .gap_3()
            .justify_between()
            .when(!wide, |r| r.flex_col().items_start())
            .child(title)
            .child(actions);
        release_card_shell("release-hl-lead", item, owned_id, cx)
            .w_full()
            .p_0()
            .debug_selector(|| "releases-highlights".into())
            .min_h(rems(h))
            .flex_shrink_0()
            .when(has_art, |r| r.bg(ink))
            .children(panoramic)
            .when_some(capsule, |r, url| {
                r.child(
                    art_box(Some(url), 640, Some(&self.images), None, true, cx)
                        .absolute()
                        .right_0()
                        .top_0()
                        .bottom_0()
                        .w(relative(if wide { 0.56 } else { 0.88 }))
                        .max_w(rems(37.))
                        .child(scrim_overlay(90., ink, ink.opacity(0.), 0.8)),
                )
            })
            .when(has_art, |r| {
                r.child(scrim_overlay(
                    180.,
                    ink.opacity(0.03),
                    ink.opacity(0.95),
                    1.,
                ))
            })
            .child(
                v_flex()
                    .relative()
                    .w_full()
                    .min_h(rems(h))
                    .justify_end()
                    .text_color(fg)
                    .p_5()
                    .child(copy),
            )
            .into_any_element()
    }

    pub(super) fn render_releases_day_strip(
        &self,
        days: &[CachedCalendarDay],
        week_total: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let selected_day = self.releases.selected_day;
        let week_pill = day_strip_pill(
            "releases-day-week".into(),
            t("manage.news.releases.week_pill"),
            None,
            week_total,
            selected_day.is_none(),
            false,
            cx,
        )
        .debug_selector(|| "releases-day-week".into())
        .flex_shrink_0()
        .px_3()
        .gap_2()
        .on_click(cx.listener(|this, _, _, cx| {
            if this.releases.selected_day.take().is_some() {
                cx.notify();
            }
        }));

        let day_pills = days.iter().enumerate().map(|(ix, day)| {
            let (date, count, active) = (
                day.date,
                day.item_indices.len(),
                selected_day == Some(day.date),
            );
            let tip = if active {
                t("manage.news.releases.week_pill")
            } else {
                let info = if count == 0 {
                    t("manage.news.releases.day_empty")
                } else {
                    count.to_string().into()
                };
                crate::news::widgets::join_meta(&[&highlight_day_label(date), info.as_ref()])
            };
            day_strip_pill(
                eid(format!("releases-day-pill-{ix}")),
                weekday(date),
                Some(date.day()),
                count,
                active,
                day.is_today,
                cx,
            )
            .flex_1()
            .debug_selector(move || format!("releases-day-pill-{ix}"))
            .tooltip(move |window, cx| plain_tooltip(tip.clone(), window, cx))
            .min_w(rems(5.35))
            .px_2p5()
            .gap_1p5()
            .justify_between()
            .when(count == 0 && !active && !day.is_today, |el| {
                el.opacity(0.65)
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.releases.selected_day =
                    (this.releases.selected_day != Some(date)).then_some(date);
                cx.notify();
            }))
        });

        h_flex()
            .id("releases-day-strip")
            .debug_selector(|| "releases-day-strip".into())
            .flex_shrink_0()
            .w_full()
            .h(rems(3.35))
            .rounded(cx.theme().radius_lg)
            .bg(UiColors::of(cx).secondary.opacity(0.38))
            .px_1()
            .overflow_x_scrollbar()
            .items_center()
            .gap_1p5()
            .child(week_pill)
            .children(day_pills)
            .into_any_element()
    }
}
