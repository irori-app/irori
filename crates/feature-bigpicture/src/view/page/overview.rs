//! Enriched Overview tab for the Big Picture Game Page: KPI tiles, 3-milestone
//! HowLongToBeat progress bar, navigable screenshot strip + full-screen
//! lightbox, About card, and "More like this" library recommendations.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window, div, px,
    relative, rems,
};
use irori_core::GameInfo;
use irori_services::related::RelatedReason;
use irori_ui::components::{ArtImage, GameCover, art_image, art_loading, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;

use super::preview::{card_box, col, kpi_tile, preview_art, quick_facts, raw_install_size, trunc};
use crate::layout::Metrics;
use crate::model::GameState;
use crate::text;
use crate::view::page::HltbSummary;
use crate::view::page::header::genres;
use crate::view::{BigPictureView, Colors, OverviewFocus, PageFocus};

/// Maximum screenshots shown inline in the Overview strip (lightbox can browse up to 8).
const STRIP_SHOTS: usize = 4;
const MAX_SHOTS: usize = 8;

/// Landscape media URLs for the Overview screenshot strip & lightbox.
pub(crate) fn overview_screenshots(game: &GameInfo) -> Vec<String> {
    let mut shots: Vec<String> = game
        .extra
        .as_ref()
        .map(|e| {
            e.screenshots
                .iter()
                .filter(|s| !s.trim().is_empty())
                .take(MAX_SHOTS)
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    if shots.is_empty()
        && let Some(art) = preview_art(game)
    {
        shots.push(art.to_string());
    }
    shots
}

fn fmt_hours(hours: f32) -> String {
    if hours >= 10.0 || (hours - hours.round()).abs() < 0.05 {
        format!("{} h", hours.round() as u32)
    } else {
        format!("{hours:.1} h")
    }
}

fn hltb_card(hltb: HltbSummary, played_minutes: u64, c: Colors) -> Option<AnyElement> {
    let values =
        [hltb.main, hltb.main_extra, hltb.completionist].map(|v| v.unwrap_or(0.0).max(0.0));
    let total = values.iter().copied().fold(0.0_f32, f32::max);
    if total <= 0.0 {
        return None;
    }
    let played = played_minutes as f32 / 60.0;
    let clamped = played.min(total);
    let colors = [c.blue, c.primary, c.green];
    let labels = [
        "bigpicture.page.hltb_main_short",
        "bigpicture.page.hltb_extra",
        "bigpicture.page.hltb_complete",
    ];
    let dark = c.background.l < 0.5;
    let dim_alpha = if dark { 0.24 } else { 0.26 };

    let mut seg_start = 0.0_f32;
    let mut segments: Vec<AnyElement> = Vec::new();
    for (value, color) in values.into_iter().zip(colors) {
        if value > seg_start {
            let span = value - seg_start;
            let width_frac = span / total;
            let fill_frac = ((clamped - seg_start) / span).clamp(0.0, 1.0);
            let seg = div()
                .relative()
                .h_full()
                .w(relative(width_frac))
                .rounded(px(2.0))
                .overflow_hidden()
                .child(div().absolute().inset_0().bg(color.opacity(dim_alpha)))
                .when(fill_frac > 0.0, |d| {
                    d.child(
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left_0()
                            .w(relative(fill_frac))
                            .rounded(px(2.0))
                            .bg(color),
                    )
                });
            segments.push(seg.into_any_element());
            seg_start = value;
        }
    }

    let thumb = (played > 0.0).then(|| {
        let pct = (clamped / total).clamp(0.02, 0.98);
        div()
            .absolute()
            .top(px(-2.0))
            .left(relative(pct))
            .ml(px(-6.0))
            .size(px(12.0))
            .rounded_full()
            .bg(c.foreground)
            .border_2()
            .border_color(c.popover)
    });

    let progress_badge: Option<SharedString> = if played <= 0.0 {
        None
    } else if played >= total {
        Some(SharedString::from(format!("100%+ · {}", fmt_hours(played))))
    } else {
        values
            .into_iter()
            .find(|&target| target > 0.0 && played < target)
            .map(|target| {
                let pct = ((played / target) * 100.0).round().clamp(0.0, 99.0) as u32;
                SharedString::from(format!(
                    "{} / {} · {pct}%",
                    fmt_hours(played),
                    fmt_hours(target)
                ))
            })
    };

    let milestones: Vec<AnyElement> = labels
        .iter()
        .zip(values)
        .zip(colors)
        .filter(|((_, v), _)| *v > 0.0)
        .map(|((key, val), color)| {
            let done = played >= val;
            h_flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_1p5()
                .px_2p5()
                .py_1()
                .rounded(rems(0.55))
                .bg(c.foreground.opacity(if dark { 0.06 } else { 0.05 }))
                .border_1()
                .border_color(if done {
                    c.green.opacity(0.45)
                } else {
                    c.foreground.opacity(0.08)
                })
                .child(if done {
                    Icon::new(IconName::Check)
                        .xsmall()
                        .flex_shrink_0()
                        .text_color(c.green)
                        .into_any_element()
                } else {
                    div()
                        .size(px(7.0))
                        .flex_shrink_0()
                        .rounded_full()
                        .bg(color)
                        .into_any_element()
                })
                .child(
                    div()
                        .flex_shrink_0()
                        .text_xs()
                        .font_bold()
                        .text_color(if done { c.green } else { c.foreground })
                        .child(fmt_hours(val)),
                )
                .child(trunc(t(key)).text_xs().text_color(c.muted_foreground))
                .into_any_element()
        })
        .collect();

    Some(
        card_box(c)
            .p_3p5()
            .gap_2p5()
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
                    .when_some(progress_badge, |d, text| {
                        d.child(
                            div()
                                .px_2()
                                .py_0p5()
                                .rounded_full()
                                .bg(c.primary.opacity(0.16))
                                .text_xs()
                                .font_semibold()
                                .text_color(c.primary)
                                .child(text),
                        )
                    }),
            )
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(px(8.0))
                    .child(
                        h_flex()
                            .w_full()
                            .h_full()
                            .gap(px(2.0))
                            .rounded_full()
                            .overflow_hidden()
                            .bg(c.foreground.opacity(0.10))
                            .children(segments),
                    )
                    .children(thumb),
            )
            .child(h_flex().w_full().gap_2().children(milestones))
            .into_any_element(),
    )
}

impl BigPictureView {
    pub(super) fn render_overview_tab(
        &self,
        game: &Arc<GameInfo>,
        state: GameState,
        c: Colors,
        m: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let library = models(cx).library.read(cx);
        let id = game.id();
        let minutes = library.playtime_minutes(&id);
        let playtime = if minutes > 0 {
            text::playtime(minutes)
        } else {
            t("bigpicture.info.never_played")
        };
        let last_played = library
            .last_played(&id)
            .and_then(text::last_played)
            .unwrap_or_else(|| t("bigpicture.info.never_played"));
        let size_label = t(if state.installed {
            "bigpicture.page.install_size"
        } else {
            "bigpicture.chip.status"
        });
        let size_val = raw_install_size(game).map(Into::into).unwrap_or_else(|| {
            t(if state.installed {
                "bigpicture.state.installed"
            } else {
                "bigpicture.state.not_installed"
            })
        });

        let kpis = h_flex()
            .w_full()
            .min_w_0()
            .gap_3()
            .child(kpi_tile(
                IconName::Clock,
                t("bigpicture.details.playtime"),
                playtime,
                c,
            ))
            .child(kpi_tile(
                IconName::CalendarClock,
                t("bigpicture.details.last_played"),
                last_played,
                c,
            ))
            .child(kpi_tile(IconName::HardDrive, size_label, size_val, c));

        let page_ref = self.page.as_ref();
        let in_pane =
            page_ref.is_some_and(|p| p.focus == PageFocus::Pane) && self.overlay.is_none();
        let hltb_el = page_ref
            .and_then(|p| p.extras.hltb)
            .and_then(|h| hltb_card(h, minutes, c));

        let shots = overview_screenshots(game);
        let shot_focus_active =
            in_pane && page_ref.is_some_and(|p| p.overview_focus == OverviewFocus::Screenshots);
        let active_shot = page_ref.map_or(0, |p| p.screenshot_ix);

        let shots_strip = (!shots.is_empty()).then(|| {
            let shown = shots.len().min(STRIP_SHOTS);
            let card_w = if shown == 1 { 20.0 } else { 13.5 };
            let card_h = card_w * 9.0 / 16.0;
            let width_px = physical_width(rems(card_w), window);
            let extra_count = shots.len().saturating_sub(STRIP_SHOTS);
            h_flex()
                .id("bp-overview-shots")
                .w_full()
                .min_w_0()
                .gap_2p5()
                .children(
                    shots
                        .iter()
                        .take(STRIP_SHOTS)
                        .enumerate()
                        .filter_map(|(ix, url)| {
                            let focused = shot_focus_active && ix == active_shot.min(shown - 1);
                            let inner: AnyElement = match art_image(url, width_px, false, cx) {
                                ArtImage::Ready(img) => img
                                    .image_cache(&self.image_cache)
                                    .size_full()
                                    .object_fit(ObjectFit::Cover)
                                    .into_any_element(),
                                ArtImage::Loading => art_loading(),
                                ArtImage::Missing => return None,
                            };
                            let show_more = ix + 1 == STRIP_SHOTS && extra_count > 0;
                            Some(
                                div()
                                    .id(SharedString::from(format!("bp-overview-shot-{ix}")))
                                    .flex_1()
                                    .min_w_0()
                                    .h(rems(card_h))
                                    .relative()
                                    .rounded(rems(0.75))
                                    .overflow_hidden()
                                    .cursor_pointer()
                                    .bg(c.muted)
                                    .border_2()
                                    .border_color(if focused {
                                        c.primary
                                    } else {
                                        c.foreground.opacity(0.14)
                                    })
                                    .when(focused, |d| d.shadow_lg())
                                    .child(inner)
                                    .when(show_more, |d| {
                                        d.child(
                                            div()
                                                .absolute()
                                                .bottom_1p5()
                                                .right_1p5()
                                                .px_2()
                                                .py_0p5()
                                                .rounded_full()
                                                .bg(gpui_kit::black().opacity(0.72))
                                                .text_xs()
                                                .font_bold()
                                                .text_color(gpui_kit::white())
                                                .child(format!("+{extra_count}")),
                                        )
                                    })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if let Some(page) = &mut this.page {
                                            page.focus = PageFocus::Pane;
                                            page.overview_focus = OverviewFocus::Screenshots;
                                            page.screenshot_ix = ix;
                                            page.screenshot_lightbox = Some(ix);
                                        }
                                        this.focus.focus(window, cx);
                                        cx.notify();
                                    }))
                                    .into_any_element(),
                            )
                        }),
                )
        });

        let clean_desc =
            text::description(game).filter(|d| !d.trim().eq_ignore_ascii_case(game.title.trim()));
        let g_tags = genres(game);
        let facts = clean_desc.is_none().then(|| quick_facts(game));
        let synopsis_body: AnyElement = match clean_desc {
            Some(desc) => div()
                .text_base()
                .line_height(rems(1.5))
                .line_clamp(if m.compact { 3 } else { 5 })
                .text_color(c.foreground.opacity(0.90))
                .child(desc)
                .into_any_element(),
            None => {
                let fact_rows = facts.unwrap_or_default();
                let n = fact_rows.len();
                col()
                    .gap_1()
                    .children(fact_rows.into_iter().enumerate().map(|(ix, (k, v))| {
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .justify_between()
                            .gap_3()
                            .py_1p5()
                            .when(ix + 1 < n, |d| {
                                d.border_b_1().border_color(c.foreground.opacity(0.07))
                            })
                            .child(
                                trunc(k)
                                    .flex_shrink_0()
                                    .text_sm()
                                    .text_color(c.muted_foreground),
                            )
                            .child(trunc(v).text_sm().font_semibold().text_color(c.foreground))
                    }))
                    .child(
                        div()
                            .pt_1p5()
                            .text_xs()
                            .text_color(c.muted_foreground.opacity(0.8))
                            .child(t("bigpicture.page.no_description")),
                    )
                    .into_any_element()
            }
        };
        let about_card = card_box(c)
            .p_4()
            .gap_2p5()
            .child(
                div()
                    .text_xs()
                    .font_bold()
                    .text_color(c.muted_foreground)
                    .child(SharedString::from(
                        t("bigpicture.page.about").to_uppercase(),
                    )),
            )
            .child(synopsis_body)
            .when(!g_tags.is_empty(), |d| {
                d.child(
                    h_flex()
                        .flex_wrap()
                        .gap_1p5()
                        .children(g_tags.iter().take(6).map(|genre| {
                            div()
                                .px_2p5()
                                .py_0p5()
                                .rounded_full()
                                .bg(c.foreground.opacity(0.08))
                                .border_1()
                                .border_color(c.foreground.opacity(0.10))
                                .text_xs()
                                .font_semibold()
                                .text_color(c.foreground.opacity(0.78))
                                .child(genre.clone())
                        })),
                )
            });

        let related = page_ref.map(|p| p.extras.related.as_slice()).unwrap_or(&[]);
        let rel_focus_active =
            in_pane && page_ref.is_some_and(|p| p.overview_focus == OverviewFocus::Related);
        let active_rel = page_ref.map_or(0, |p| p.related_ix);
        let related_section = (!related.is_empty()).then(|| {
            let cover_rem = if m.compact { 5.2 } else { 6.2 };
            let tiles: Vec<AnyElement> = related
                .iter()
                .enumerate()
                .map(|(ix, rel)| {
                    let focused = rel_focus_active && ix == active_rel.min(related.len() - 1);
                    let target_id = rel.game.id();
                    let reason: SharedString = match &rel.reason {
                        RelatedReason::Series => t("bigpicture.page.related_series"),
                        RelatedReason::Developer(name) | RelatedReason::Publisher(name) => {
                            SharedString::from(name.clone())
                        }
                        RelatedReason::Tags(tags) => SharedString::from(
                            tags.iter().take(2).cloned().collect::<Vec<_>>().join(" · "),
                        ),
                        RelatedReason::Genres(gs) => SharedString::from(
                            gs.iter().take(2).cloned().collect::<Vec<_>>().join(" · "),
                        ),
                    };
                    v_flex()
                        .id(SharedString::from(format!("bp-related-{ix}")))
                        .w(rems(cover_rem))
                        .flex_shrink_0()
                        .gap_1()
                        .p_1()
                        .rounded(rems(0.7))
                        .border_2()
                        .cursor_pointer()
                        .border_color(if focused {
                            c.primary
                        } else {
                            gpui_kit::transparent_black()
                        })
                        .when(focused, |d| d.bg(c.primary.opacity(0.16)).shadow_md())
                        .child(
                            div().rounded(rems(0.5)).overflow_hidden().child(
                                GameCover::new(rel.game.clone())
                                    .width(rems(cover_rem - 0.5))
                                    .radius(px(8.0)),
                            ),
                        )
                        .child(
                            trunc(rel.game.title.clone())
                                .text_xs()
                                .font_semibold()
                                .text_color(c.foreground),
                        )
                        .child(
                            h_flex()
                                .w_full()
                                .min_w_0()
                                .items_center()
                                .gap_1()
                                .child(div().flex_shrink_0().size_1p5().rounded_full().bg(
                                    if rel.game.is_installed {
                                        c.green
                                    } else {
                                        c.muted_foreground.opacity(0.4)
                                    },
                                ))
                                .child(trunc(reason).text_xs().text_color(c.muted_foreground)),
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_page(target_id.clone(), cx);
                            this.focus.focus(window, cx);
                        }))
                        .into_any_element()
                })
                .collect();

            col()
                .gap_2()
                .child(
                    div()
                        .px_1()
                        .text_xs()
                        .font_bold()
                        .text_color(c.muted_foreground)
                        .child(SharedString::from(
                            t("bigpicture.page.more_like_this").to_uppercase(),
                        )),
                )
                .child(
                    h_flex()
                        .w_full()
                        .gap_2p5()
                        .overflow_hidden()
                        .children(tiles),
                )
        });

        col()
            .gap_3p5()
            .child(kpis)
            .when_some(hltb_el, |d, el| d.child(el))
            .when_some(shots_strip, |d, el| d.child(el))
            .child(about_card)
            .when_some(related_section, |d, el| d.child(el))
            .into_any_element()
    }

    pub(in crate::view::page) fn render_screenshot_lightbox(
        &self,
        game: &GameInfo,
        ix: usize,
        c: Colors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let shots = overview_screenshots(game);
        let url = shots.get(ix.min(shots.len().saturating_sub(1)))?;
        let total = shots.len();
        let shown_ix = ix.min(total - 1);
        let width_px = physical_width(rems(72.0), window);
        let media: AnyElement = match art_image(url, width_px, false, cx) {
            ArtImage::Ready(img) => img
                .image_cache(&self.image_cache)
                .size_full()
                .object_fit(ObjectFit::Contain)
                .into_any_element(),
            ArtImage::Loading => art_loading(),
            ArtImage::Missing => return None,
        };
        Some(
            div()
                .id("bp-shot-lightbox")
                .absolute()
                .inset_0()
                .bg(gpui_kit::black().opacity(0.88))
                .p_6()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_4()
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
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .max_w(rems(76.0))
                        .rounded(rems(0.9))
                        .overflow_hidden()
                        .border_1()
                        .border_color(gpui_kit::white().opacity(0.16))
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(media),
                )
                .child(
                    h_flex()
                        .id("bp-lb-controls")
                        .gap_3()
                        .items_center()
                        .px_4()
                        .py_2()
                        .rounded_full()
                        .bg(c.popover.opacity(0.9))
                        .border_1()
                        .border_color(c.foreground.opacity(0.15))
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .when(total > 1, |d| {
                            d.child(
                                div()
                                    .id("bp-lb-prev")
                                    .cursor_pointer()
                                    .p_1()
                                    .rounded_full()
                                    .hover(|s| s.bg(c.foreground.opacity(0.12)))
                                    .child(Icon::new(IconName::ChevronLeft).small())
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
                                .text_color(c.foreground)
                                .child(t_args(
                                    "bigpicture.page.screenshots",
                                    &[
                                        ("index", &(shown_ix + 1).to_string()),
                                        ("total", &total.to_string()),
                                    ],
                                )),
                        )
                        .when(total > 1, |d| {
                            d.child(
                                div()
                                    .id("bp-lb-next")
                                    .cursor_pointer()
                                    .p_1()
                                    .rounded_full()
                                    .hover(|s| s.bg(c.foreground.opacity(0.12)))
                                    .child(Icon::new(IconName::ChevronRight).small())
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
                        }),
                )
                .into_any_element(),
        )
    }
}
