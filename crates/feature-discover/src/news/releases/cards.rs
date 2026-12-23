//! Release cards, Highlights Bento, and Day Strip for `Stores -> News -> Releases`.

use std::collections::HashMap;

use chrono::NaiveDate;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, ElementId, Entity, InteractiveElement as _, IntoElement,
    MouseButton, ParentElement as _, SharedString, Stateful, StatefulInteractiveElement as _,
    Styled as _, div, hsla, rems,
};
use irori_core::GameId;
use irori_services_discover::StoreReleaseItem;
use irori_ui::art::LruImageCache;
use irori_ui::components::CapsuleBtnVariant;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::surface::{hairline_strong, hover_wash};
use irori_ui::theme::UiColors;
use irori_ui::{Route, navigate};

use super::model::{CachedCalendarDay, day_strip_short, highlight_day_label};
use crate::common::{cap_btn_xs, card, heading_xs, muted_xs, plain_tooltip, row_between, title_sm};
use crate::news::widgets::{art_box, bento_split, count_badge, eid, status_dot};
use crate::news::{NewsSection, tonal_badge};

const RELEASE_CAPSULE_HEIGHT_REM: f32 = 12.2;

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
    show_tip: bool,
    cx: &App,
) -> Stateful<Div> {
    let open_url = irori_ui::web_url(&item.store_url);
    let hover_border = hairline_strong(cx);
    let store_tip = (show_tip && owned_id.is_none())
        .then(|| open_url.as_deref().and_then(irori_ui::web_url_display))
        .flatten();
    card(cx)
        .id(eid(format!("{id_prefix}-{}", item.appid)))
        .keyboard_focusable(cx)
        .cursor_pointer()
        .gap_0()
        .overflow_hidden()
        .hover(move |s| s.border_color(hover_border))
        .when_some(store_tip, |el, dest| {
            let tip = SharedString::from(dest);
            el.tooltip(move |window, cx| plain_tooltip(tip.clone(), window, cx))
        })
        .on_click(move |_, _, cx| open_release(&owned_id, &open_url, cx))
}

fn release_art_header(
    item: &StoreReleaseItem,
    is_owned: bool,
    compact: bool,
    images: &Entity<LruImageCache>,
    cx: &mut App,
) -> Div {
    let (width, height, icon_sz) = if compact {
        (460, rems(6.2), rems(1.4))
    } else {
        (640, rems(9.5), rems(2.0))
    };
    let badges = (item.is_full_release || is_owned).then(|| {
        let success = UiColors::of(cx).success;
        let corner_bg = hsla(220. / 360., 0.28, 0.06, 0.78);
        let pad = if compact { rems(0.375) } else { rems(0.5) };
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
        item.header_image.as_deref(),
        width,
        Some(images),
        Some((IconName::Gamepad2, icon_sz)),
        true,
        cx,
    )
    .relative()
    .w_full()
    .h(height)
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
    } else if let Some(price) = &item.price_formatted {
        (SharedString::from(price.clone()), false)
    } else {
        (t("manage.news.releases.tba"), false)
    };
    let price = h_flex()
        .items_center()
        .gap(if large { rems(0.375) } else { rems(0.25) })
        .when_some(item.discount_pct, |r, pct| {
            r.child(tonal_badge(
                t_args("manage.deals.discount", &[("percent", &pct.to_string())]),
                c.success,
                cx,
            ))
        })
        .child(
            div()
                .when(large, |d| d.text_sm())
                .when(!large, |d| d.text_xs())
                .font_semibold()
                .when(is_free, |el| el.text_color(c.success_fg))
                .when(!item.is_free && item.price_formatted.is_none(), |el| {
                    el.text_color(c.muted)
                })
                .child(price_label),
        );

    let demo_btn = item
        .demo_appid
        .filter(|&id| id != 0)
        .and_then(|id| irori_ui::web_url(&format!("https://store.steampowered.com/app/{id}/")))
        .map(|url| {
            Button::new(eid(format!("{demo_prefix}-{}", item.appid)))
                .xsmall()
                .outline()
                .rounded_full()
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
            .gap_1p5()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .children(demo_btn)
            .children(extra_cta)
    });

    row_between()
        .gap(if large { rems(0.5) } else { rems(0.375) })
        .child(price)
        .children(trailing)
}

fn day_strip_pill(
    id: ElementId,
    label: SharedString,
    count: usize,
    active: bool,
    is_today: bool,
    cx: &App,
) -> Stateful<Div> {
    let c = UiColors::of(cx);
    let active_fg = legible(c.primary, &[c.bg, c.secondary], TEXT_CONTRAST, cx);
    let (hover_border, hover_bg) = (hairline_strong(cx), hover_wash(cx));
    let (border, bg) = if active {
        (c.primary.opacity(0.56), c.primary.opacity(0.15))
    } else {
        (c.hairline, c.secondary.opacity(0.60))
    };
    let text = h_flex()
        .items_center()
        .gap_1p5()
        .min_w_0()
        .when(is_today, |r| r.child(status_dot(6., c.primary)))
        .child(
            div()
                .text_xs()
                .font_semibold()
                .text_color(if active { active_fg } else { c.fg })
                .truncate()
                .child(label),
        );
    h_flex()
        .id(id)
        .keyboard_focusable(cx)
        .cursor_pointer()
        .h(rems(2.15))
        .items_center()
        .rounded(cx.theme().radius)
        .border_1()
        .border_color(border)
        .bg(bg)
        .when(!active, |el| {
            el.hover(move |s| s.bg(hover_bg).border_color(hover_border))
        })
        .child(text)
        .child(count_badge(count, active, cx))
}

impl NewsSection {
    pub(super) fn render_calendar_capsule(
        &self,
        item: &StoreReleaseItem,
        date_badge: Option<SharedString>,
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
        let text = v_flex()
            .gap_0p5()
            .when_some(date_badge, |v, badge| {
                v.child(muted_xs(badge, cx).truncate())
            })
            .child(title_sm(item.name.clone()))
            .when(!genres.is_empty(), |v| {
                v.child(muted_xs(genres, cx).truncate())
            });

        release_card_shell("release-cap", item, owned_id, true, cx)
            .h(rems(RELEASE_CAPSULE_HEIGHT_REM))
            .p_0()
            .child(release_art_header(item, is_owned, true, &self.images, cx))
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
        let bento = if side.is_empty() {
            lead_card
        } else {
            let side_stack = v_flex()
                .flex_1()
                .min_w_0()
                .gap_3()
                .children(
                    side.into_iter()
                        .map(|(d, item)| self.render_highlight_side(d, item, owned, cx)),
                )
                .into_any_element();
            bento_split(wide, 0.52, lead_card, side_stack)
        };
        let heading =
            heading_xs(t("manage.news.releases.highlights"), cx).text_color(UiColors::of(cx).fg);
        Some(
            v_flex()
                .debug_selector(|| "releases-highlights".into())
                .w_full()
                .gap_2p5()
                .child(heading)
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
        let cta = cap_btn_xs(
            eid(format!("release-hl-cta-{}", item.appid)),
            CapsuleBtnVariant::Primary,
            Some(cta_icon),
            cta_label,
            move |_, _, cx| {
                cx.stop_propagation();
                open_release(&cta_owned, &cta_url, cx);
            },
        )
        .into_any_element();
        let header = v_flex().gap_1().child(muted_xs(meta, cx).truncate()).child(
            div()
                .text_base()
                .font_semibold()
                .truncate()
                .child(item.name.clone()),
        );

        release_card_shell("release-hl-lead", item, owned_id, false, cx)
            .w_full()
            .h_full()
            .p_0()
            .child(release_art_header(item, is_owned, false, &self.images, cx))
            .child(
                v_flex()
                    .flex_1()
                    .justify_between()
                    .p_3p5()
                    .gap_2()
                    .child(header)
                    .child(release_footer(item, "release-hl-demo", true, Some(cta), cx)),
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
        let c = UiColors::of(cx);
        let owned_id = owned.get(&item.appid).cloned();
        let is_owned = owned_id.is_some();
        let date_label = highlight_day_label(date);
        let meta = match item.genres.first() {
            Some(g) => format!("{date_label} · {g}"),
            None => date_label,
        };
        let art = art_box(
            item.header_image.as_deref(),
            460,
            Some(&self.images),
            Some((IconName::Gamepad2, rems(0.875))),
            true,
            cx,
        )
        .w(rems(9.2))
        .h_full()
        .min_h(rems(5.6))
        .flex_shrink_0()
        .rounded(cx.theme().radius);
        let meta_row = h_flex()
            .items_center()
            .gap_1p5()
            .child(muted_xs(meta, cx).truncate())
            .when(item.is_full_release, |r| {
                r.child(tonal_badge("1.0", c.info, cx))
            })
            .when(is_owned, |r| {
                r.child(tonal_badge(
                    t("manage.news.releases.in_library"),
                    c.success,
                    cx,
                ))
            });
        let body = v_flex()
            .flex_1()
            .min_w_0()
            .justify_between()
            .gap_1p5()
            .child(
                v_flex()
                    .gap_1()
                    .child(meta_row)
                    .child(title_sm(item.name.clone())),
            )
            .child(release_footer(item, "release-hl-sdemo", false, None, cx));

        release_card_shell("release-hl-side", item, owned_id, true, cx)
            .flex_1()
            .w_full()
            .p_2p5()
            .child(
                h_flex()
                    .size_full()
                    .items_stretch()
                    .gap_3()
                    .child(art)
                    .child(body),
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
            week_total,
            selected_day.is_none(),
            false,
            cx,
        )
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
            day_strip_pill(
                eid(format!("releases-day-pill-{ix}")),
                day_strip_short(date).into(),
                count,
                active,
                day.is_today,
                cx,
            )
            .flex_1()
            .min_w(rems(5.6))
            .px_2p5()
            .gap_1p5()
            .justify_between()
            .when(count == 0 && !active, |el| el.opacity(0.45))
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
            .h(rems(2.15))
            .overflow_x_scrollbar()
            .items_center()
            .gap_1p5()
            .child(week_pill)
            .children(day_pills)
            .into_any_element()
    }
}
