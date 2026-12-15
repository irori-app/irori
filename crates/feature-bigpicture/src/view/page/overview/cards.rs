//! HowLongToBeat 3-section bar, Hero Achievements card, and borderless screenshot lightbox.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window, div, px,
    relative, rems,
};
use irori_core::GameInfo;
use irori_ui::components::{ArtImage, art_image, art_img, art_loading, physical_width};
use irori_ui::i18n::{t, t_args};

use super::super::HltbSummary;
use super::super::preview::{card_box, trunc};
use crate::gamepad::GamepadInput;
use crate::text;
use crate::view::glyphs::{active_kind, glyph};
use crate::view::{AchFocus, BigPictureView, Colors, PageView};

use super::overview_screenshots;

fn fmt_hours(hours: f32) -> String {
    if hours >= 10.0 || (hours - hours.round()).abs() < 0.05 {
        format!("{} h", hours.round() as u32)
    } else {
        format!("{hours:.1} h")
    }
}

pub(super) fn hltb_card(hltb: HltbSummary, played_minutes: u64, c: Colors) -> Option<AnyElement> {
    let entries: Vec<(&'static str, f32)> = [
        ("bigpicture.page.hltb_main_short", hltb.main),
        ("bigpicture.page.hltb_extra", hltb.main_extra),
        ("bigpicture.page.hltb_complete", hltb.completionist),
    ]
    .into_iter()
    .filter_map(|(key, val)| val.filter(|&v| v > 0.0).map(|v| (key, v)))
    .collect();
    if entries.is_empty() {
        return None;
    }

    let max_h = entries
        .iter()
        .map(|&(_, h)| h)
        .fold(0.0_f32, f32::max)
        .max(0.1);
    let played = played_minutes as f32 / 60.0;
    let total_frac = (played / max_h).clamp(0.0, 1.0);
    let past_max = played >= max_h;
    let dark = c.background.l < 0.5;
    let last_idx = entries.len().saturating_sub(1);

    let played_badge: AnyElement = if played_minutes > 0 {
        let played_str = text::playtime(played_minutes);
        let accent = if past_max { c.green } else { c.primary };
        h_flex()
            .flex_shrink_0()
            .items_center()
            .gap_1()
            .px_2p5()
            .py_0p5()
            .rounded_full()
            .bg(accent.opacity(0.16))
            .border_1()
            .border_color(accent.opacity(0.40))
            .child(Icon::new(IconName::Clock).xsmall().text_color(accent))
            .child(div().text_xs().font_bold().text_color(accent).child(t_args(
                "bigpicture.info.played",
                &[("playtime", played_str.as_ref())],
            )))
            .into_any_element()
    } else {
        div()
            .flex_shrink_0()
            .px_2p5()
            .py_0p5()
            .rounded_full()
            .bg(c.foreground.opacity(0.07))
            .text_xs()
            .font_medium()
            .text_color(c.muted_foreground)
            .child(t("bigpicture.info.never_played"))
            .into_any_element()
    };

    // Proportional segmented timeline bar with white progress marker dot.
    let mut prev_h = 0.0_f32;
    let mut seg_els: Vec<AnyElement> = Vec::with_capacity(entries.len());
    for (idx, &(_, target)) in entries.iter().enumerate() {
        let seg_span = (target - prev_h).max(0.1);
        let weight = (seg_span / max_h).max(0.06);
        let fill_frac = ((played - prev_h) / seg_span).clamp(0.0, 1.0);
        let is_completion = idx == last_idx && entries.len() > 1;
        let fill_color = if is_completion { c.green } else { c.primary };
        let track_color = if is_completion {
            c.green.opacity(if dark { 0.24 } else { 0.20 })
        } else {
            c.primary.opacity(if dark { 0.20 } else { 0.18 })
        };
        seg_els.push(
            div()
                .flex_grow(weight)
                .h(px(6.0))
                .rounded_full()
                .overflow_hidden()
                .bg(track_color)
                .when(fill_frac > 0.0, |d| {
                    d.child(
                        div()
                            .h_full()
                            .w(relative(fill_frac))
                            .rounded_full()
                            .bg(fill_color),
                    )
                })
                .into_any_element(),
        );
        prev_h = target;
    }

    let segmented_bar = div()
        .relative()
        .w_full()
        .h(px(14.0))
        .flex()
        .items_center()
        .child(h_flex().w_full().gap_1().items_center().children(seg_els))
        .when(played > 0.0, |d| {
            let dot_color = if past_max { c.green } else { c.primary };
            d.child(
                div()
                    .absolute()
                    .left(relative(total_frac))
                    .top(px(1.0))
                    .ml(px(-6.0))
                    .size(px(12.0))
                    .rounded_full()
                    .bg(gpui_kit::white())
                    .border_2()
                    .border_color(dot_color),
            )
        });

    let active_idx = (played > 0.0)
        .then(|| entries.iter().position(|&(_, target)| played < target))
        .flatten();

    let pills: Vec<AnyElement> = entries
        .into_iter()
        .enumerate()
        .map(|(idx, (key, target))| {
            let done = played >= target;
            let is_active = active_idx == Some(idx);
            let is_completion = idx == last_idx && last_idx > 0;
            let dot_color = if is_completion { c.green } else { c.primary };

            h_flex()
                .flex_grow(1.0)
                .items_center()
                .justify_center()
                .gap_1p5()
                .px_2p5()
                .py_1p5()
                .rounded_full()
                .border_1()
                .map(|d| {
                    if done {
                        d.bg(c.green.opacity(0.10))
                            .border_color(c.green.opacity(0.45))
                    } else if is_active {
                        d.bg(c.primary.opacity(0.10))
                            .border_color(c.primary.opacity(0.42))
                    } else {
                        d.bg(c.foreground.opacity(0.03))
                            .border_color(c.foreground.opacity(0.11))
                    }
                })
                .child(if done {
                    Icon::new(IconName::Check)
                        .xsmall()
                        .flex_shrink_0()
                        .text_color(c.green)
                        .into_any_element()
                } else {
                    div()
                        .size(px(6.0))
                        .flex_shrink_0()
                        .rounded_full()
                        .bg(dot_color)
                        .into_any_element()
                })
                .child(
                    div()
                        .flex_shrink_0()
                        .text_xs()
                        .font_bold()
                        .text_color(if done { c.green } else { c.foreground })
                        .child(fmt_hours(target)),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_xs()
                        .font_medium()
                        .text_color(c.muted_foreground)
                        .child(t(key)),
                )
                .into_any_element()
        })
        .collect();

    Some(
        card_box(c)
            .p_4()
            .gap_3()
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .text_xs()
                            .font_bold()
                            .text_color(c.muted_foreground)
                            .child(
                                Icon::new(IconName::Hourglass)
                                    .xsmall()
                                    .text_color(c.primary),
                            )
                            .child(SharedString::new_static("HOWLONGTOBEAT")),
                    )
                    .child(played_badge),
            )
            .child(segmented_bar)
            .child(h_flex().w_full().flex_wrap().gap_2().children(pills))
            .into_any_element(),
    )
}

impl BigPictureView {
    /// Clickable Achievements card in the Hero right column; omitted if the game
    /// has zero achievements.
    pub(crate) fn render_hero_achievements_card(
        &self,
        focused: bool,
        c: Colors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let page = self.page.as_ref()?;
        let (unlocked, total, latest_name, latest_icon, latest_at) = if let Some(full) = page
            .extras
            .achievement_list
            .as_deref()
            .filter(|l| !l.is_empty())
        {
            let total = full.len();
            let unlocked = full.iter().filter(|a| a.is_unlocked()).count();
            let latest = full.iter().filter(|a| a.is_unlocked()).max_by_key(|a| {
                a.unlock_time()
                    .and_then(irori_core::util::parse_rfc3339)
                    .unwrap_or(i64::MIN)
            });
            (
                unlocked,
                total,
                latest.map(|a| a.name.clone()),
                latest.map(|a| a.image_unlocked.clone()),
                latest.and_then(|a| a.unlock_time().and_then(text::last_played)),
            )
        } else if let Some(summary) = page.extras.achievements.as_ref().filter(|a| a.total > 0) {
            let latest = summary.recent.first().or_else(|| summary.history.first());
            (
                summary.unlocked,
                summary.total,
                latest.map(|u| u.name.clone()),
                latest.map(|u| u.icon.clone()),
                latest.and_then(|u| text::last_played(&u.at)),
            )
        } else {
            return None;
        };

        let fraction = (unlocked as f32 / total.max(1) as f32).clamp(0.0, 1.0);
        let pct = (fraction * 100.0).round() as u32;
        let icon_px = physical_width(rems(2.35), window);
        let latest_img = latest_icon
            .as_deref()
            .filter(|s| !s.is_empty())
            .and_then(|url| art_img(url, icon_px, true, cx));

        Some(
            card_box(c)
                .id("bp-hero-achievements")
                .p_4()
                .gap_3()
                .cursor_pointer()
                .border_2()
                .border_color(if focused {
                    c.primary
                } else {
                    c.foreground.opacity(0.10)
                })
                .when(focused, |d| d.shadow_lg())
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
                                .text_xs()
                                .font_bold()
                                .text_color(c.muted_foreground)
                                .child(Icon::new(IconName::Trophy).xsmall().text_color(c.primary))
                                .child(SharedString::from(
                                    t("bigpicture.page.tab.achievements").to_uppercase(),
                                )),
                        )
                        .child(
                            h_flex()
                                .items_center()
                                .gap_1()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_extrabold()
                                        .text_color(c.primary)
                                        .child(format!("{pct}%")),
                                )
                                .child(
                                    Icon::new(IconName::ChevronRight)
                                        .xsmall()
                                        .text_color(c.muted_foreground),
                                ),
                        ),
                )
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .text_color(c.foreground)
                        .child(t_args(
                            "bigpicture.overlay.achievements_progress",
                            &[
                                ("unlocked", &unlocked.to_string()),
                                ("total", &total.to_string()),
                            ],
                        )),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(7.0))
                        .rounded_full()
                        .bg(c.foreground.opacity(0.12))
                        .overflow_hidden()
                        .child(
                            div()
                                .h_full()
                                .w(relative(fraction))
                                .rounded_full()
                                .bg(c.primary),
                        ),
                )
                .when_some(latest_name, |d, name| {
                    d.child(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .items_center()
                            .gap_2p5()
                            .p_2()
                            .rounded(rems(0.6))
                            .bg(c.foreground.opacity(0.05))
                            .child(
                                div()
                                    .size(rems(2.35))
                                    .flex_shrink_0()
                                    .rounded(rems(0.45))
                                    .overflow_hidden()
                                    .bg(c.primary.opacity(0.15))
                                    .border_1()
                                    .border_color(c.primary.opacity(0.4))
                                    .map(|box_el| match latest_img {
                                        Some(img) => box_el.child(
                                            img.image_cache(&self.image_cache)
                                                .size_full()
                                                .object_fit(ObjectFit::Cover),
                                        ),
                                        None => {
                                            box_el.flex().items_center().justify_center().child(
                                                Icon::new(IconName::Trophy)
                                                    .small()
                                                    .text_color(c.primary),
                                            )
                                        }
                                    }),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        trunc(name).text_xs().font_bold().text_color(c.foreground),
                                    )
                                    .when_some(latest_at, |v, when| {
                                        v.child(
                                            trunc(when).text_xs().text_color(c.muted_foreground),
                                        )
                                    }),
                            ),
                    )
                })
                .on_click(cx.listener(|this, _, window, cx| {
                    if let Some(page) = &mut this.page {
                        page.view = PageView::Achievements;
                        page.ach_focus = AchFocus::Grid;
                        page.ach_ix = 0;
                        page.ach_scroll
                            .scroll_to_item(0, gpui_kit::ScrollStrategy::Top);
                    }
                    this.focus.focus(window, cx);
                    cx.notify();
                }))
                .into_any_element(),
        )
    }

    /// True 100% fullscreen borderless screenshot lightbox filling the entire
    /// viewport edge-to-edge above the top bar and bottom hints bar.
    pub(in crate::view) fn render_screenshot_lightbox(
        &self,
        game: &GameInfo,
        ix: usize,
        c: Colors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let extra = self.page.as_ref().and_then(|p| p.extras.extra.as_ref());
        let shots = overview_screenshots(game, extra);
        let url = shots.get(ix.min(shots.len().saturating_sub(1)))?;
        let total = shots.len();
        let shown_ix = ix.min(total - 1);
        let width_px = (f32::from(window.viewport_size().width) * window.scale_factor())
            .round()
            .max(1920.0) as u32;
        let media: AnyElement = match art_image(url, width_px, false, cx) {
            ArtImage::Ready(img) => img
                .image_cache(&self.image_cache)
                .size_full()
                .object_fit(ObjectFit::Contain)
                .into_any_element(),
            ArtImage::Loading => art_loading(),
            ArtImage::Missing => return None,
        };
        let kind = active_kind(cx);
        let pill_bg = if irori_ui::theme::reduce_transparency(cx) {
            c.popover
        } else {
            gpui_kit::black().opacity(0.68)
        };
        let floating_pill = h_flex()
            .id("bp-lb-controls")
            .gap_3()
            .items_center()
            .px_4()
            .py_1p5()
            .rounded_full()
            .bg(pill_bg)
            .border_1()
            .border_color(gpui_kit::white().opacity(0.16))
            .shadow_xl()
            .on_click(|_, _, cx| cx.stop_propagation())
            .when(total > 1, |d| {
                d.child(
                    div()
                        .id("bp-lb-prev")
                        .cursor_pointer()
                        .p_1()
                        .rounded_full()
                        .hover(|s| s.bg(gpui_kit::white().opacity(0.14)))
                        .child(
                            Icon::new(IconName::ChevronLeft)
                                .small()
                                .text_color(gpui_kit::white()),
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if let Some(page) = &mut this.page {
                                let prev = (shown_ix + total - 1) % total;
                                page.screenshot_lightbox = Some(prev);
                                page.screenshot_ix = prev;
                            }
                            this.focus.focus(window, cx);
                            cx.notify();
                        })),
                )
            })
            .child(
                div()
                    .text_sm()
                    .font_bold()
                    .text_color(gpui_kit::white())
                    .child(format!("{} / {}", shown_ix + 1, total)),
            )
            .when(total > 1, |d| {
                d.child(
                    div()
                        .id("bp-lb-next")
                        .cursor_pointer()
                        .p_1()
                        .rounded_full()
                        .hover(|s| s.bg(gpui_kit::white().opacity(0.14)))
                        .child(
                            Icon::new(IconName::ChevronRight)
                                .small()
                                .text_color(gpui_kit::white()),
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if let Some(page) = &mut this.page {
                                let next = (shown_ix + 1) % total;
                                page.screenshot_lightbox = Some(next);
                                page.screenshot_ix = next;
                            }
                            this.focus.focus(window, cx);
                            cx.notify();
                        })),
                )
            })
            .child(
                div()
                    .w(px(1.0))
                    .h(rems(0.95))
                    .bg(gpui_kit::white().opacity(0.18)),
            )
            .when(total > 1, |d| {
                d.child(
                    h_flex()
                        .items_center()
                        .gap_1()
                        .child(glyph(GamepadInput::Left, kind, c, cx))
                        .child(glyph(GamepadInput::Right, kind, c, cx))
                        .child(
                            div()
                                .text_xs()
                                .text_color(gpui_kit::white().opacity(0.72))
                                .child("/"),
                        )
                        .child(glyph(GamepadInput::PrevPage, kind, c, cx))
                        .child(glyph(GamepadInput::NextPage, kind, c, cx)),
                )
            })
            .child(
                h_flex()
                    .id("bp-lb-close-hint")
                    .items_center()
                    .gap_1p5()
                    .cursor_pointer()
                    .child(glyph(GamepadInput::Back, kind, c, cx))
                    .child(
                        div()
                            .text_xs()
                            .font_medium()
                            .text_color(gpui_kit::white().opacity(0.86))
                            .child(t("bigpicture.hint.close")),
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        if let Some(page) = &mut this.page {
                            page.screenshot_lightbox = None;
                        }
                        this.focus.focus(window, cx);
                        cx.notify();
                    })),
            );

        Some(
            div()
                .id("bp-shot-lightbox")
                .absolute()
                .inset_0()
                .size_full()
                .bg(gpui_kit::black())
                .on_click(cx.listener(|this, _, window, cx| {
                    if let Some(page) = &mut this.page {
                        page.screenshot_lightbox = None;
                    }
                    this.focus.focus(window, cx);
                    cx.notify();
                }))
                .child(
                    div()
                        .id("bp-lb-stage")
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(media),
                )
                .child(
                    div()
                        .absolute()
                        .bottom_5()
                        .left_0()
                        .right_0()
                        .flex()
                        .justify_center()
                        .child(floating_pill),
                )
                .into_any_element(),
        )
    }
}
