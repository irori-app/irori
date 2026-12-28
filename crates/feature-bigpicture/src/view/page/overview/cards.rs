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
use super::super::preview::{AchIconStyle, ach_icon_box, card_box, trunc};
use super::overview_screenshots;
use crate::text;
use crate::view::glyphs::{active_kind, glyph};
use crate::view::row_helpers::{bp_dot, bp_h_box, bp_muted_xs, bp_subtext};
use crate::view::tab_rail::{bp_icon_cap, bp_neutral_pill, bp_progress_bar};
use crate::view::{BigPictureView, Colors};
use irori_ui::gamepad::GamepadInput;

fn fmt_hours(hours: f32) -> String {
    text::playtime((hours * 60.).round() as u64).to_string()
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
        bp_h_box(999.0, accent.opacity(0.16), accent.opacity(0.40))
            .w_auto()
            .flex_shrink_0()
            .gap_1()
            .px_2p5()
            .py_0p5()
            .child(Icon::new(IconName::Clock).xsmall().text_color(accent))
            .child(div().text_xs().font_bold().text_color(accent).child(t_args(
                "bigpicture.info.played",
                &[("playtime", played_str.as_ref())],
            )))
            .into_any_element()
    } else {
        bp_neutral_pill(t("bigpicture.info.never_played"), c)
            .font_medium()
            .text_color(c.muted_foreground)
            .into_any_element()
    };

    let mut prev_h = 0.0_f32;
    let seg_els: Vec<AnyElement> = entries
        .iter()
        .enumerate()
        .map(|(idx, &(_, target))| {
            let seg_span = (target - prev_h).max(0.1);
            let weight = (seg_span / max_h).max(0.06);
            let fill_frac = ((played - prev_h) / seg_span).clamp(0.0, 1.0);
            prev_h = target;
            let is_completion = idx == last_idx && entries.len() > 1;
            let fill_color = if is_completion { c.green } else { c.primary };
            let track_alpha = match (dark, is_completion) {
                (true, true) => 0.24,
                (false, false) => 0.18,
                _ => 0.20,
            };
            div()
                .flex_grow(weight)
                .h(px(6.0))
                .rounded_full()
                .overflow_hidden()
                .bg(fill_color.opacity(track_alpha))
                .when(fill_frac > 0.0, |d| {
                    d.child(
                        div()
                            .h_full()
                            .w(relative(fill_frac))
                            .rounded_full()
                            .bg(fill_color),
                    )
                })
                .into_any_element()
        })
        .collect();

    let segmented_bar = div()
        .relative()
        .w_full()
        .h(px(14.0))
        .flex()
        .items_center()
        .child(h_flex().w_full().gap_1().items_center().children(seg_els))
        .when(played > 0.0, |d| {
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
                    .border_color(if past_max { c.green } else { c.primary }),
            )
        });

    let active_idx = (played > 0.0)
        .then(|| entries.iter().position(|&(_, target)| played < target))
        .flatten();

    let pills = entries.into_iter().enumerate().map(|(idx, (key, target))| {
        let done = played >= target;
        let is_active = active_idx == Some(idx);
        let dot_color = if idx == last_idx && last_idx > 0 {
            c.green
        } else {
            c.primary
        };
        let (pill_bg, pill_bd) = if done {
            (c.green.opacity(0.10), c.green.opacity(0.45))
        } else if is_active {
            (c.primary.opacity(0.10), c.primary.opacity(0.42))
        } else {
            (c.foreground.opacity(0.03), c.foreground.opacity(0.11))
        };
        bp_h_box(999.0, pill_bg, pill_bd)
            .w_auto()
            .flex_grow(1.0)
            .justify_center()
            .gap_1p5()
            .px_2p5()
            .py_1p5()
            .child(if done {
                Icon::new(IconName::Check)
                    .xsmall()
                    .flex_shrink_0()
                    .text_color(c.green)
                    .into_any_element()
            } else {
                bp_dot(0.375, dot_color).into_any_element()
            })
            .child(
                div()
                    .flex_shrink_0()
                    .text_xs()
                    .font_bold()
                    .text_color(if done { c.green } else { c.foreground })
                    .child(fmt_hours(target)),
            )
            .child(bp_muted_xs(t(key), c).flex_shrink_0().font_medium())
    });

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
                    .child(bp_icon_cap(
                        IconName::Hourglass,
                        SharedString::new_static("HOWLONGTOBEAT"),
                        c,
                    ))
                    .child(played_badge),
            )
            .child(segmented_bar)
            .child(h_flex().w_full().flex_wrap().gap_2().children(pills))
            .into_any_element(),
    )
}

impl BigPictureView {
    /// Keep this entry reachable before a store has supplied its first summary.
    pub(crate) fn render_hero_achievements_card(
        &self,
        focused: bool,
        c: Colors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let page = self.page.as_ref()?;
        let (partial, unlocked, total, latest_name, latest_icon, latest_at) = if let Some(full) =
            page.extras
                .achievement_list
                .as_deref()
                .filter(|l| !l.is_empty())
        {
            let latest = full.iter().filter(|a| a.is_unlocked()).max_by_key(|a| {
                a.unlock_time()
                    .and_then(irori_core::util::parse_rfc3339)
                    .unwrap_or(i64::MIN)
            });
            (
                irori_core::Achievement::partial_list(full),
                full.iter().filter(|a| a.is_unlocked()).count(),
                full.len(),
                latest.map(|a| a.name.clone()),
                latest.map(|a| a.image_unlocked.clone()),
                latest.and_then(|a| a.unlock_time().and_then(text::last_played)),
            )
        } else if let Some(summary) = page.extras.achievements.as_ref().filter(|a| a.total > 0) {
            let latest = summary.recent.first().or_else(|| summary.history.first());
            (
                summary.partial,
                summary.unlocked,
                summary.total,
                latest.map(|u| u.name.clone()),
                latest.map(|u| u.icon.clone()),
                latest.and_then(|u| text::last_played(&u.at)),
            )
        } else {
            return page.has_achievement_card(cx).then(|| {
                super::focusable_hero_card("bp-hero-achievements", focused, c)
                    .cursor_pointer()
                    .child(bp_icon_cap(
                        IconName::Trophy,
                        t("bigpicture.page.tab.achievements"),
                        c,
                    ))
                    .on_click(cx.listener(|this, _, window, cx| {
                        if let Some(p) = &mut this.page {
                            p.enter_achievements();
                        }
                        this.sync_page_sections(cx);
                        this.focus.focus(window, cx);
                        cx.notify();
                    }))
                    .into_any_element()
            });
        };

        let fraction = (unlocked as f32 / total.max(1) as f32).clamp(0.0, 1.0);
        let pct = (fraction * 100.0).round() as u32;
        let icon_px = physical_width(rems(2.35), window);
        let latest_img = latest_icon
            .as_deref()
            .filter(|s| !s.is_empty())
            .and_then(|url| art_img(url, icon_px, true, cx));

        Some(
            super::focusable_hero_card("bp-hero-achievements", focused, c)
                .gap_3()
                .cursor_pointer()
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(bp_icon_cap(
                            IconName::Trophy,
                            t("bigpicture.page.tab.achievements"),
                            c,
                        ))
                        .child(
                            h_flex()
                                .items_center()
                                .gap_1()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_extrabold()
                                        .text_color(c.primary)
                                        .child(if partial {
                                            unlocked.to_string()
                                        } else {
                                            format!("{pct}%")
                                        }),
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
                        .child(if partial {
                            t("bigpicture.ach.unlocked")
                        } else {
                            t_args(
                                "bigpicture.overlay.achievements_progress",
                                &[
                                    ("unlocked", &unlocked.to_string()),
                                    ("total", &total.to_string()),
                                ],
                            )
                        }),
                )
                .when(!partial, |d| {
                    d.child(bp_progress_bar(fraction, 0.44, c.primary, c))
                })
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
                            .child(ach_icon_box(
                                latest_img,
                                &self.image_cache,
                                AchIconStyle::trophy(2.35, Some(0.4), c),
                            ))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        trunc(name).text_xs().font_bold().text_color(c.foreground),
                                    )
                                    .when_some(latest_at, |v, when| {
                                        v.child(bp_subtext(when, c.muted_foreground))
                                    }),
                            ),
                    )
                })
                .on_click(cx.listener(|this, _, window, cx| {
                    if let Some(page) = &mut this.page {
                        page.enter_achievements();
                    }
                    this.sync_page_sections(cx);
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
        let width_px = (f32::from(irori_ui::style::visible_size(window).width)
            * window.scale_factor())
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
        let step_btn = |id: &'static str, icon: IconName, target: usize| {
            div()
                .id(id)
                .cursor_pointer()
                .p_1()
                .rounded_full()
                .hover(|s| s.bg(gpui_kit::white().opacity(0.14)))
                .child(Icon::new(icon).small().text_color(gpui_kit::white()))
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(page) = &mut this.page {
                        page.screenshot_lightbox = Some(target);
                        page.screenshot_ix = target;
                    }
                    this.focus.focus(window, cx);
                    cx.notify();
                }))
        };
        let close_lb = || {
            cx.listener(|this, _, window, cx| {
                if let Some(page) = &mut this.page {
                    page.screenshot_lightbox = None;
                }
                this.focus.focus(window, cx);
                cx.notify();
            })
        };
        let floating_pill = bp_h_box(999.0, pill_bg, gpui_kit::white().opacity(0.16))
            .w_auto()
            .id("bp-lb-controls")
            .gap_3()
            .px_4()
            .py_1p5()
            .shadow_xl()
            .on_click(|_, _, cx| cx.stop_propagation())
            .when(total > 1, |d| {
                d.child(step_btn(
                    "bp-lb-prev",
                    IconName::ChevronLeft,
                    (shown_ix + total - 1) % total,
                ))
            })
            .child(
                div()
                    .text_sm()
                    .font_bold()
                    .text_color(gpui_kit::white())
                    .child(format!("{} / {}", shown_ix + 1, total)),
            )
            .when(total > 1, |d| {
                d.child(step_btn(
                    "bp-lb-next",
                    IconName::ChevronRight,
                    (shown_ix + 1) % total,
                ))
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
                    .on_click(close_lb()),
            );

        Some(
            div()
                .id("bp-shot-lightbox")
                .absolute()
                .inset_0()
                .size_full()
                .bg(gpui_kit::black())
                .on_click(close_lb())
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
