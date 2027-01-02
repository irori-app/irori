//! Full-width 6-game spotlight hero carousel at the top of `Stores -> Recomp`.
//!
//! Styled after RecompLauncher's spotlight banner: top-left progress bars,
//! top-right `<` / `>` circular navigation, contextual status + console
//! eyebrow, transparent game logo (or bold title fallback), "Based on ..."
//! attribution, short description, Install + Details CTAs, and a floating 2:3
//! vertical cover card on wide viewports. Navigation is strictly user-driven
//! (clicks, indicator bars, keyboard arrows) to maintain 0% idle CPU.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::menu::ContextMenuExt as _;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Background, ElementId, FocusHandle, Hsla, InteractiveElement as _,
    IntoElement, KeyDownEvent, ParentElement as _, Pixels, Rems, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, linear_color_stop, linear_gradient,
    rems, rgb, rgba,
};
use irori_ui::components::{
    ArtImage, LogoMediaHooks, art_logo_aspect, art_logo_image, art_logo_tone, logo_backdrop_for,
    logo_with_media_custom, physical_width,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::recomp::CatalogEntry;
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::theme::UiColors;

use crate::common::wrapped_tooltip;

use super::actions::{DisplayGroup, recomp_cta_button};
use super::cards::{
    card_context_menu, cover_box, cover_corner_radius, detail_click_handler, origin_logo_pill,
    overlay_copy_pill, overlay_fav_button, render_art_or_monogram, v_scrim,
};
use super::query::{GroupState, StoreSnapshot};

const SHOW_POSTER_MIN_REM: f32 = 46.0;
const LARGE_POSTER_MIN_REM: f32 = 68.0;
const TALL_HERO_MIN_REM: f32 = 56.0;

pub(crate) type SlideSelectFn = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// Wrap-around index step helper for the hero carousel (`delta` of `-1` or `+1`).
pub(crate) fn carousel_step(current: usize, len: usize, delta: isize) -> usize {
    if len == 0 {
        return 0;
    }
    let cur = current % len;
    if delta < 0 {
        let back = delta.unsigned_abs() % len;
        (cur + len - back) % len
    } else {
        (cur + (delta as usize) % len) % len
    }
}

fn h_scrim(from: gpui_kit::Rgba, to: gpui_kit::Rgba) -> Background {
    linear_gradient(90., linear_color_stop(from, 0.), linear_color_stop(to, 1.))
}

fn banner_eyebrow(entry: &CatalogEntry, c: &UiColors) -> (Hsla, SharedString) {
    match entry
        .banner_kind
        .as_deref()
        .map(str::trim)
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "playing" => (rgb(0xfb7185).into(), t("manage.recomps.hero.playing_now")),
        "rising" => {
            let label = match entry.banner_rank.or(entry.trending_rank).filter(|&r| r > 0) {
                Some(rank) => t_args(
                    "manage.recomps.hero.trending_rank",
                    &[("rank", &rank.to_string())],
                ),
                None => t("manage.recomps.hero.trending"),
            };
            (c.warning, label)
        }
        "updated" => (c.info, t("manage.recomps.hero.just_updated")),
        "playtime" => (rgb(0xa78bfa).into(), t("manage.recomps.hero.most_played")),
        "new" => (c.success, t("manage.recomps.hero.new_arrival")),
        "gem" => (rgb(0xfacc15).into(), t("manage.recomps.hero.hidden_gem")),
        _ => {
            if let Some(rank) = entry.trending_rank.filter(|&r| r > 0) {
                (
                    c.warning,
                    t_args(
                        "manage.recomps.hero.trending_rank",
                        &[("rank", &rank.to_string())],
                    ),
                )
            } else {
                (c.primary, t("manage.recomps.hero.featured"))
            }
        }
    }
}

fn hero_nav_button(
    id: &'static str,
    icon: IconName,
    tip: SharedString,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .w(rems(2.0))
        .h(rems(2.0))
        .rounded_full()
        .bg(rgba(0x0c0e12cc))
        .border_1()
        .border_color(rgba(0xffffff2c))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .keyboard_focusable(cx)
        .hover(|s| s.bg(rgba(0x1f2636e6)).border_color(rgba(0xffffff4c)))
        .tooltip(move |w, cx| wrapped_tooltip(tip.clone(), w, cx))
        .child(Icon::new(icon).small().text_color(rgb(0xf8fafc)))
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            on_click(window, cx);
        })
        .into_any_element()
}

fn render_hero_title_or_logo(
    entry: &CatalogEntry,
    display_title: &str,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    const LOGO_MAX_W: f32 = 16.5;
    const LOGO_MAX_H: f32 = 4.6;
    if let Some(logo_url) = entry
        .logo
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        && let ArtImage::Ready(logo_img) = art_logo_image(
            logo_url,
            physical_width(rems(LOGO_MAX_W), window).min(720),
            true,
            cx,
        )
    {
        let logo_h = art_logo_aspect(logo_url, cx)
            .filter(|a| a.is_finite() && *a > 0.05)
            .map_or(LOGO_MAX_H, |aspect| {
                (LOGO_MAX_W * aspect).clamp(2.2, LOGO_MAX_H)
            });
        let backdrop = logo_backdrop_for(art_logo_tone(logo_url, cx), true);
        return logo_with_media_custom(
            logo_img,
            None,
            logo_h,
            LOGO_MAX_W,
            false,
            None,
            LogoMediaHooks {
                backdrop,
                ..Default::default()
            },
        );
    }
    div()
        .text_2xl()
        .font_bold()
        .text_color(rgb(0xf8fafc))
        .line_clamp(2)
        .child(SharedString::from(display_title.to_owned()))
        .into_any_element()
}

fn render_hero_top_bar(
    slides: &[DisplayGroup],
    active_idx: usize,
    entry: &CatalogEntry,
    is_favorite: bool,
    on_select: &SlideSelectFn,
    c: &UiColors,
    cx: &App,
) -> AnyElement {
    let len = slides.len();
    let prev_idx = carousel_step(active_idx, len, -1);
    let next_idx = carousel_step(active_idx, len, 1);
    let prev_cb = Rc::clone(on_select);
    let next_cb = Rc::clone(on_select);

    let indicators = slides.iter().enumerate().map(|(ix, slide)| {
        let is_active = ix == active_idx;
        let select = Rc::clone(on_select);
        let sel = format!("recomp-hero-dot-{ix}");
        let tip = t_args(
            "manage.recomps.hero.slide_of",
            &[
                ("current", &(ix + 1).to_string()),
                ("total", &len.to_string()),
                ("title", &slide.primary.name),
            ],
        );
        div()
            .id(ElementId::Name(sel.clone().into()))
            .debug_selector(move || sel.clone())
            .py_2()
            .cursor_pointer()
            .keyboard_focusable(cx)
            .tooltip(move |w, cx| wrapped_tooltip(tip.clone(), w, cx))
            .child(
                div()
                    .h(rems(0.24))
                    .w(if is_active { rems(1.9) } else { rems(0.95) })
                    .rounded_full()
                    .bg(if is_active {
                        rgb(0xf8fafc)
                    } else {
                        rgba(0xffffff4c)
                    }),
            )
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                select(ix, window, cx);
            })
            .into_any_element()
    });

    h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .gap_3()
        .child(h_flex().items_center().gap_1p5().children(indicators))
        .child(
            h_flex()
                .items_center()
                .gap_1p5()
                .child(overlay_fav_button(
                    "hero-fav",
                    &entry.id,
                    is_favorite,
                    2.0,
                    c.warning,
                ))
                .when(len > 1, |row| {
                    row.child(hero_nav_button(
                        "recomp-hero-prev",
                        IconName::ChevronLeft,
                        t("manage.recomps.hero.prev"),
                        move |w, cx| prev_cb(prev_idx, w, cx),
                        cx,
                    ))
                    .child(hero_nav_button(
                        "recomp-hero-next",
                        IconName::ChevronRight,
                        t("manage.recomps.hero.next"),
                        move |w, cx| next_cb(next_idx, w, cx),
                        cx,
                    ))
                }),
        )
        .into_any_element()
}

fn render_hero_left_column(
    group: &DisplayGroup,
    origin_label: &Option<String>,
    state: GroupState<'_>,
    c: &UiColors,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let entry = &group.primary;
    let (eyebrow_dot, eyebrow_tag) = banner_eyebrow(entry, c);
    let eyebrow_text = SharedString::from(eyebrow_tag.to_uppercase());
    let origin_badge = origin_logo_pill(
        ElementId::Name(format!("hero-orig-{}", entry.id).into()),
        entry.origin.as_deref(),
        origin_label.as_deref(),
        true,
        Some("recomp-hero-origin".to_owned()),
        cx,
    );
    let based_on_game = entry
        .game
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let desc = entry.best_blurb().map(|s| SharedString::from(s.to_owned()));
    let on_detail_btn = detail_click_handler(group, origin_label, state.detected_copy);
    let details_variant = ButtonCustomVariant::new(cx)
        .color(rgba(0x141822cc).into())
        .foreground(rgb(0xf8fafc).into())
        .hover(rgba(0x1f2636e6).into())
        .active(rgba(0x2a3347f0).into());
    let details_btn = Button::new("recomp-hero-details")
        .debug_selector(|| "recomp-hero-details".to_owned())
        .small()
        .custom(details_variant)
        .border_1()
        .border_color(rgba(0xffffff2c))
        .rounded_full()
        .label(t("manage.recomps.hero.details"))
        .on_click(move |ev, window, cx| {
            cx.stop_propagation();
            on_detail_btn(ev, window, cx);
        });

    v_flex()
        .flex_1()
        .min_w_0()
        .max_w(rems(35.))
        .gap_2()
        .child(
            h_flex()
                .items_center()
                .flex_wrap()
                .gap_2()
                .child(
                    h_flex()
                        .items_center()
                        .gap_1p5()
                        .child(
                            div()
                                .w(rems(0.42))
                                .h(rems(0.42))
                                .flex_shrink_0()
                                .rounded_full()
                                .bg(eyebrow_dot),
                        )
                        .child(
                            div()
                                .text_xs()
                                .font_semibold()
                                .text_color(rgb(0xe2e8f0))
                                .truncate()
                                .child(eyebrow_text),
                        ),
                )
                .when_some(origin_badge, |row, badge| row.child(badge))
                .when_some(state.detected_copy, |row, copy| {
                    row.child(overlay_copy_pill("hero-copy", &entry.id, copy, c.success))
                }),
        )
        .child(render_hero_title_or_logo(entry, &entry.name, window, cx))
        .when_some(based_on_game, |col, game| {
            col.child(
                h_flex()
                    .items_center()
                    .gap_1p5()
                    .min_w_0()
                    .child(
                        Icon::new(IconName::Gamepad2)
                            .xsmall()
                            .flex_shrink_0()
                            .text_color(rgb(0x94a3b8)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_medium()
                            .text_color(rgb(0xe2e8f0))
                            .truncate()
                            .child(t_args("manage.recomps.hero.based_on", &[("game", game)])),
                    ),
            )
        })
        .when_some(desc, |col, text| {
            col.child(
                div()
                    .text_sm()
                    .text_color(rgb(0xcbd5e1))
                    .line_clamp(2)
                    .child(text),
            )
        })
        .child(
            h_flex()
                .items_center()
                .gap_2()
                .pt_1()
                .child(recomp_cta_button(state, "hero", true, false, true))
                .child(details_btn),
        )
        .into_any_element()
}

fn render_hero_poster(
    group: &DisplayGroup,
    origin_label: &Option<String>,
    state: GroupState<'_>,
    poster_w: Rems,
    poster_h: Rems,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let on_detail_poster = detail_click_handler(group, origin_label, state.detected_copy);
    let radius = cover_corner_radius(cx);
    div()
        .id("recomp-hero-poster")
        .flex_shrink_0()
        .rounded(radius)
        .shadow_lg()
        .cursor_pointer()
        .on_click(move |ev, window, cx| {
            cx.stop_propagation();
            on_detail_poster(ev, window, cx);
        })
        .child(cover_box(
            &group.primary,
            poster_w,
            poster_h,
            radius,
            window,
            cx,
        ))
        .into_any_element()
}

fn render_hero_scrims(radius: Pixels) -> AnyElement {
    div()
        .absolute()
        .inset_0()
        .child(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left_0()
                .w(gpui_kit::relative(0.40))
                .rounded_l(radius)
                .bg(rgba(0x090b10d8)),
        )
        .child(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(gpui_kit::relative(0.40))
                .w(gpui_kit::relative(0.36))
                .bg(h_scrim(rgba(0x090b10d8), rgba(0x090b1014))),
        )
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .h(rems(4.0))
                .rounded_t(radius)
                .bg(v_scrim(rgba(0x090b1088), rgba(0x090b1000))),
        )
        .child(
            div()
                .absolute()
                .bottom_0()
                .left_0()
                .right_0()
                .h(rems(6.0))
                .rounded_b(radius)
                .bg(v_scrim(rgba(0x090b1000), rgba(0x090b10d8))),
        )
        .into_any_element()
}

pub(crate) struct HeroCarouselCtx<'a> {
    pub slides: &'a [DisplayGroup],
    pub active_idx: usize,
    pub origin_label: Option<String>,
    pub snap: &'a StoreSnapshot,
    pub available_width: Pixels,
    pub focus_handle: &'a FocusHandle,
}

/// Full-width 6-game spotlight carousel rendered above the catalog grid.
pub(crate) fn render_hero_carousel(
    ctx: HeroCarouselCtx<'_>,
    on_select: SlideSelectFn,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let len = ctx.slides.len();
    let active_idx = if len == 0 { 0 } else { ctx.active_idx % len };
    let Some(group) = ctx.slides.get(active_idx) else {
        return div().into_any_element();
    };
    let entry = &group.primary;
    let state = ctx.snap.resolve_group(group);
    let c = UiColors::of(cx);

    let rem_px: f32 = window.rem_size().into();
    let avail_rem = if rem_px > 0.0 {
        f32::from(ctx.available_width) / rem_px
    } else {
        80.0
    };
    let effective_rem = if avail_rem <= 1.0 { 72.0 } else { avail_rem };
    let hero_h = if effective_rem >= TALL_HERO_MIN_REM {
        rems(19.0)
    } else {
        rems(16.8)
    };
    let show_poster = effective_rem >= SHOW_POSTER_MIN_REM;
    let (poster_w, poster_h) = if effective_rem >= LARGE_POSTER_MIN_REM {
        (rems(8.6), rems(12.9))
    } else {
        (rems(7.2), rems(10.8))
    };

    let art_url = entry
        .hero
        .as_deref()
        .or(entry.cover.as_deref())
        .or(entry.icon.as_deref());
    let on_detail_card = detail_click_handler(group, &ctx.origin_label, state.detected_copy);
    let menu_fn = card_context_menu(group, &ctx.origin_label, state);
    let key_cb = Rc::clone(&on_select);
    let prev_idx = carousel_step(active_idx, len, -1);
    let next_idx = carousel_step(active_idx, len, 1);
    let slide_sel = format!("recomp-feat-{}", entry.id);
    let banner_radius = window.rem_size() * 0.95;

    let top_bar = render_hero_top_bar(
        ctx.slides,
        active_idx,
        entry,
        state.is_favorite,
        &on_select,
        &c,
        cx,
    );
    let left_col = render_hero_left_column(group, &ctx.origin_label, state, &c, window, cx);
    let poster = show_poster.then(|| {
        render_hero_poster(
            group,
            &ctx.origin_label,
            state,
            poster_w,
            poster_h,
            window,
            cx,
        )
    });

    div()
        .id("recomp-hero-carousel")
        .debug_selector(|| "recomp-hero-carousel".to_owned())
        .track_focus(ctx.focus_handle)
        .relative()
        .w_full()
        .h(hero_h)
        .rounded(banner_radius)
        .overflow_hidden()
        .bg(c.muted_bg)
        .border_1()
        .border_color(c.hairline)
        .cursor_pointer()
        .on_key_down(move |ev: &KeyDownEvent, window, cx| {
            if len <= 1 {
                return;
            }
            match ev.keystroke.key.as_str() {
                "left" => {
                    cx.stop_propagation();
                    key_cb(prev_idx, window, cx);
                }
                "right" => {
                    cx.stop_propagation();
                    key_cb(next_idx, window, cx);
                }
                _ => {}
            }
        })
        .on_click(on_detail_card)
        .child(
            div()
                .absolute()
                .inset_0()
                .debug_selector(move || slide_sel.clone())
                .child(render_art_or_monogram(
                    art_url,
                    &entry.name,
                    rems(64.),
                    1600,
                    banner_radius,
                    window,
                    cx,
                )),
        )
        .child(render_hero_scrims(banner_radius))
        .child(
            v_flex()
                .relative()
                .size_full()
                .justify_between()
                .px_5()
                .pt_3()
                .pb_4()
                .child(top_bar)
                .child(
                    h_flex()
                        .w_full()
                        .flex_1()
                        .min_h_0()
                        .items_end()
                        .justify_between()
                        .gap_6()
                        .child(left_col)
                        .children(poster),
                ),
        )
        .context_menu(menu_fn)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::carousel_step;

    #[test]
    fn carousel_step_wraps_forward_and_backward_safely() {
        assert_eq!(carousel_step(0, 0, 1), 0);
        assert_eq!(carousel_step(0, 6, -1), 5);
        assert_eq!(carousel_step(5, 6, 1), 0);
        assert_eq!(carousel_step(2, 6, 1), 3);
        assert_eq!(carousel_step(2, 6, -1), 1);
        assert_eq!(carousel_step(9, 6, 1), 4);
    }
}
