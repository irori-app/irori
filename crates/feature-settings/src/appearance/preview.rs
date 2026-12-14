//! Responsive live library preview inside Settings -> Appearance.
//!
//! Draws from the user's real covers, theme, accent, font, density, cover
//! shape, cover corners, overlays, view tabs strip, and library backdrop.
//! Renders as a pinned right-hand rail on wide viewports (`>= 80 rem`: 16:9 /
//! 21:9) and as a compact collapsible top strip on narrow screens and Steam
//! Deck (`1280x800`) so it never steals half the vertical viewport height.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, px,
    rems,
};
use irori_core::GameInfo;
use irori_core::settings::{CoverCorners, CoverShape, Density, LibraryBackground, UiPrefs};
use irori_ui::components::{BackdropInk, GameCover, library_backdrop, library_backdrop_url};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::{backend, models};

use super::{APPEARANCE_PREVIEW_RAIL_REM, ui_prefs, use_wide_split};

/// Maximum covers fetched for the horizontal expanded preview.
const PREVIEW_COVERS_WIDE: usize = 5;
/// Covers shown inside the pinned 24 rem side rail (keeps covers unclipped).
const PREVIEW_COVERS_RAIL: usize = 3;
/// Width of a portrait preview cover at comfortable density (horizontal strip), in rem.
const PREVIEW_COVER_REM: f32 = 3.5;
/// Space between preview covers at comfortable density, in rem.
const PREVIEW_GAP_REM: f32 = 0.6;
/// Inner horizontal width available inside the 24 rem rail card (`p_3` = 1.5 rem total).
const RAIL_INNER_WIDTH_REM: f32 = APPEARANCE_PREVIEW_RAIL_REM - 1.65;

fn density_label(density: Density) -> SharedString {
    match density {
        Density::Compact => t("settings.option.density.compact"),
        Density::Comfortable => t("settings.option.density.comfortable"),
        Density::Spacious => t("settings.option.density.spacious"),
    }
}

fn active_font_label(prefs: &UiPrefs) -> SharedString {
    let trimmed = prefs.font_family.trim();
    if trimmed.is_empty() {
        SharedString::new_static(irori_ui::theme::FONT_FAMILY)
    } else {
        SharedString::from(trimmed.to_owned())
    }
}

fn cover_metrics(
    prefs: &UiPrefs,
    rail_mode: bool,
) -> (usize, gpui_kit::Rems, gpui_kit::Rems, gpui_kit::Rems) {
    let shape = prefs.cover_shape;
    let gap = rems(PREVIEW_GAP_REM * prefs.density.spacing_scale());
    let visible_count = match (rail_mode, shape) {
        (true, CoverShape::Banner) => 2,
        (true, _) => PREVIEW_COVERS_RAIL,
        (false, CoverShape::Banner) => 3,
        (false, _) => PREVIEW_COVERS_WIDE,
    };
    let cover_w = if rail_mode {
        let count_f = visible_count as f32;
        let max_slot = ((RAIL_INNER_WIDTH_REM - gap.0 * (count_f - 1.0)) / count_f).max(2.5);
        let scaled = (max_slot * (0.92 + 0.08 * prefs.density.cover_scale())).min(max_slot);
        rems(scaled)
    } else {
        rems(PREVIEW_COVER_REM * prefs.density.cover_scale() * shape.width_scale())
    };
    let cover_h = rems(cover_w.0 * shape.ratio());
    (visible_count, cover_w, cover_h, gap)
}

/// Live library preview: pinned side rail on wide screens, compact collapsible
/// top strip on Steam Deck and narrow windows.
pub(crate) struct AppearancePreview {
    compact_expanded: bool,
    _subscriptions: Vec<Subscription>,
}

impl AppearancePreview {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        let m = models(cx).clone();
        let art = irori_ui::art::art_store(cx);
        Self {
            compact_expanded: false,
            _subscriptions: vec![
                cx.observe(&m.settings, |_, _, cx| cx.notify()),
                cx.observe(&m.library, |_, _, cx| cx.notify()),
                cx.observe(&art, |_, _, cx| cx.notify()),
            ],
        }
    }

    /// Covers to show: recently played games first, then any with art.
    fn games(cx: &App) -> Vec<Arc<GameInfo>> {
        let b = backend(cx);
        let mut games = b.recent_games(false);
        let (snapshot, user) = {
            let lib = models(cx).library.read(cx);
            (lib.snapshot.clone(), lib.user.clone())
        };
        for game in snapshot.games.iter() {
            if games.len() >= PREVIEW_COVERS_WIDE {
                break;
            }
            if !user.hidden.contains(&game.id().key())
                && game.cover_art().is_some()
                && !games.iter().any(|g| g.id() == game.id())
            {
                games.push(game.clone());
            }
        }
        games.truncate(PREVIEW_COVERS_WIDE);
        games
    }

    fn render_preview_card(&self, rail_mode: bool, cx: &mut Context<Self>) -> AnyElement {
        let prefs = ui_prefs(cx);
        let games = Self::games(cx);
        let installed_count = models(cx)
            .library
            .read(cx)
            .snapshot
            .games
            .iter()
            .filter(|g| g.is_installed)
            .count();
        let url = library_backdrop_url(&prefs, games.first().map(|g| g.as_ref()), cx);
        let ink = BackdropInk::of_panel_backed(url.as_deref(), cx);
        let theme = cx.theme();
        let (radius_lg, ring, primary, primary_fg, secondary, fg, muted_fg, bg) = (
            theme.radius_lg,
            theme.ring,
            theme.primary,
            theme.primary_foreground,
            theme.secondary,
            theme.foreground,
            theme.muted_foreground,
            theme.background,
        );
        let theme_name = theme.theme_name().clone();
        let border = irori_ui::surface::hairline_color(cx);
        let active_chip_fg = legible(primary, &[bg, secondary], TEXT_CONTRAST, cx);

        let cover_radius = match prefs.cover_corners {
            CoverCorners::Square => px(2.),
            CoverCorners::Rounded => radius_lg,
            CoverCorners::Round => radius_lg * 1.75,
        };
        let shape = prefs.cover_shape;
        let (visible_count, cover_w, cover_h, gap) = cover_metrics(&prefs, rail_mode);

        let note = match prefs.library_background {
            LibraryBackground::None => None,
            _ if irori_ui::theme::reduce_transparency(cx) => {
                Some(t("settings.preview.background_off_transparency"))
            }
            LibraryBackground::Picture if prefs.library_background_picture.trim().is_empty() => {
                Some(t("settings.preview.background_no_picture"))
            }
            _ => None,
        };

        let subtitle: SharedString = if installed_count > 0 {
            let count_str = installed_count.to_string();
            let key = if installed_count == 1 {
                "settings.preview.installed_one"
            } else {
                "settings.preview.installed_other"
            };
            t_args(key, &[("count", &count_str)])
        } else {
            t("settings.preview.subtitle_empty")
        };

        let covers: Vec<AnyElement> = if games.is_empty() {
            (0..visible_count)
                .map(|ix| {
                    div()
                        .w(cover_w)
                        .h(cover_h)
                        .flex_shrink_0()
                        .rounded(cover_radius)
                        .bg(ink.panel)
                        .border_1()
                        .border_color(border)
                        .when(ix == 0, |d| d.border_2().border_color(ring))
                        .into_any_element()
                })
                .collect()
        } else {
            games
                .iter()
                .take(visible_count)
                .enumerate()
                .map(|(ix, game)| {
                    let show_star = prefs.cover_favourite && ix == 0;
                    v_flex()
                        .w(cover_w)
                        .flex_shrink_0()
                        .gap_1()
                        .child(
                            div()
                                .relative()
                                .rounded(cover_radius)
                                .when(ix == 0, |d| d.border_2().border_color(ring))
                                .child(
                                    GameCover::new(game.clone())
                                        .width(cover_w)
                                        .shape(shape)
                                        .radius(cover_radius),
                                )
                                .when(show_star, |d| {
                                    d.child(
                                        div()
                                            .absolute()
                                            .top_1()
                                            .right_1()
                                            .p_0p5()
                                            .rounded_full()
                                            .bg(bg.opacity(0.75))
                                            .child(
                                                Icon::new(IconName::Star)
                                                    .xsmall()
                                                    .text_color(primary),
                                            ),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .text_xs()
                                .min_w_0()
                                .truncate()
                                .text_color(ink.text)
                                .child(game.title.clone()),
                        )
                        .into_any_element()
                })
                .collect()
        };

        // Static non-interactive CTA pill so the preview does not suggest a broken button.
        let play_pill = h_flex()
            .flex_shrink_0()
            .items_center()
            .gap_1()
            .px_2p5()
            .py_1()
            .rounded_full()
            .bg(primary)
            .text_xs()
            .font_semibold()
            .text_color(primary_fg)
            .child(Icon::new(IconName::Play).xsmall().text_color(primary_fg))
            .child(t("settings.preview.play"));

        let font_meta: SharedString = format!(
            "{} · {:.0}%",
            active_font_label(&prefs),
            prefs.font_size / 16.0 * 100.0
        )
        .into();

        v_flex()
            .w_full()
            .gap_1p5()
            .child(
                div()
                    .relative()
                    .w_full()
                    .overflow_hidden()
                    .rounded(radius_lg)
                    .border_1()
                    .border_color(border)
                    .bg(bg)
                    .child(library_backdrop(&prefs, url))
                    .child(
                        v_flex()
                            .relative()
                            .p_3()
                            .gap(gap)
                            .child(
                                h_flex()
                                    .gap_3()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        v_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .gap_1()
                                            .child(
                                                h_flex()
                                                    .items_baseline()
                                                    .gap_2()
                                                    .min_w_0()
                                                    .child(
                                                        div()
                                                            .text_base()
                                                            .font_semibold()
                                                            .text_color(ink.text)
                                                            .truncate()
                                                            .child(t("settings.preview.library")),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(ink.muted)
                                                            .truncate()
                                                            .child(subtitle),
                                                    ),
                                            )
                                            .when(prefs.library_quick_controls, |col| {
                                                col.child(
                                                    h_flex()
                                                        .flex_wrap()
                                                        .gap_1p5()
                                                        .child(
                                                            div()
                                                                .px_2p5()
                                                                .py_0p5()
                                                                .rounded_full()
                                                                .bg(primary.opacity(0.18))
                                                                .text_xs()
                                                                .font_semibold()
                                                                .text_color(active_chip_fg)
                                                                .child(t(
                                                                    "settings.preview.tab_all",
                                                                )),
                                                        )
                                                        .child(
                                                            div()
                                                                .px_2p5()
                                                                .py_0p5()
                                                                .rounded_full()
                                                                .bg(secondary.opacity(0.85))
                                                                .text_xs()
                                                                .text_color(muted_fg)
                                                                .child(t(
                                                                    "settings.preview.tab_installed",
                                                                )),
                                                        )
                                                        .child(
                                                            div()
                                                                .px_2p5()
                                                                .py_0p5()
                                                                .rounded_full()
                                                                .bg(secondary.opacity(0.85))
                                                                .text_xs()
                                                                .text_color(muted_fg)
                                                                .child(t(
                                                                    "settings.preview.tab_favourites",
                                                                )),
                                                        ),
                                                )
                                            }),
                                    )
                                    .child(play_pill),
                            )
                            .child(
                                h_flex()
                                    .gap(gap)
                                    .items_start()
                                    .overflow_hidden()
                                    .children(covers),
                            )
                            .when(rail_mode, |card| {
                                card.child(
                                    h_flex()
                                        .w_full()
                                        .pt_2()
                                        .border_t_1()
                                        .border_color(border)
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .child(
                                            h_flex()
                                                .flex_1()
                                                .min_w_0()
                                                .items_center()
                                                .gap_1p5()
                                                .child(
                                                    div()
                                                        .size_2()
                                                        .flex_shrink_0()
                                                        .rounded_full()
                                                        .bg(primary),
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .font_medium()
                                                        .text_color(fg)
                                                        .min_w_0()
                                                        .truncate()
                                                        .child(theme_name),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .text_xs()
                                                .text_color(muted_fg)
                                                .child(font_meta),
                                        ),
                                )
                            }),
                    ),
            )
            .when_some(note, |v, note| {
                v.child(div().text_xs().text_color(muted_fg).child(note))
            })
            .into_any_element()
    }

    fn render_compact_strip(&self, cx: &mut Context<Self>) -> AnyElement {
        let prefs = ui_prefs(cx);
        let theme = cx.theme();
        let (bg, sec, primary, fg, muted_fg, radius_lg) = (
            theme.background,
            theme.secondary,
            theme.primary,
            theme.foreground,
            theme.muted_foreground,
            theme.radius_lg,
        );
        let theme_name = theme.theme_name().clone();
        let hairline = irori_ui::surface::hairline_color(cx);
        let strong = irori_ui::surface::hairline_strong(cx);
        let hover = irori_ui::surface::hover_wash(cx);
        let expanded = self.compact_expanded;
        let chevron = if expanded {
            IconName::ChevronUp
        } else {
            IconName::ChevronDown
        };
        let toggle_label = if expanded {
            t("settings.preview.hide")
        } else {
            t("settings.preview.show")
        };
        let summary_chip: SharedString = format!(
            "{} · {:.0}%",
            density_label(prefs.density),
            prefs.font_size / 16.0 * 100.0
        )
        .into();

        v_flex()
            .w_full()
            .rounded(radius_lg)
            .overflow_hidden()
            .bg(sec)
            .border_1()
            .border_color(hairline)
            .child(
                h_flex()
                    .id("appearance-preview-toggle")
                    .debug_selector(|| "appearance-preview-toggle".into())
                    .keyboard_focusable(cx)
                    .w_full()
                    .px_3p5()
                    .py_2()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.compact_expanded = !this.compact_expanded;
                        cx.notify();
                    }))
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_2()
                            .child(
                                h_flex()
                                    .flex_shrink_0()
                                    .items_center()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .size(rems(0.75))
                                            .rounded_full()
                                            .bg(bg)
                                            .border_1()
                                            .border_color(strong),
                                    )
                                    .child(
                                        div()
                                            .size(rems(0.75))
                                            .rounded_full()
                                            .bg(sec)
                                            .border_1()
                                            .border_color(strong),
                                    )
                                    .child(
                                        div()
                                            .size(rems(0.75))
                                            .rounded_full()
                                            .bg(primary)
                                            .border_1()
                                            .border_color(strong),
                                    ),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(fg)
                                    .child(theme_name),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_full()
                                    .bg(bg)
                                    .border_1()
                                    .border_color(hairline)
                                    .text_xs()
                                    .text_color(muted_fg)
                                    .child(summary_chip),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_1()
                            .px_2p5()
                            .py_1()
                            .rounded_full()
                            .bg(bg)
                            .border_1()
                            .border_color(strong)
                            .text_xs()
                            .font_medium()
                            .text_color(fg)
                            .child(toggle_label)
                            .child(Icon::new(chevron).xsmall().text_color(muted_fg)),
                    ),
            )
            .when(expanded, |card| {
                card.child(
                    div()
                        .w_full()
                        .p_3()
                        .border_t_1()
                        .border_color(hairline)
                        .child(self.render_preview_card(false, cx)),
                )
            })
            .into_any_element()
    }
}

impl Render for AppearancePreview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if use_wide_split(window) {
            v_flex()
                .w_full()
                .gap_1p5()
                .child(irori_ui::style::caption(
                    t("settings.preview.live_heading"),
                    cx,
                ))
                .child(self.render_preview_card(true, cx))
                .into_any_element()
        } else {
            self.render_compact_strip(cx)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rail_covers_stay_within_rail_inner_width() {
        for density in [Density::Compact, Density::Comfortable, Density::Spacious] {
            for shape in [CoverShape::Portrait, CoverShape::Square, CoverShape::Banner] {
                let prefs = UiPrefs {
                    density,
                    cover_shape: shape,
                    ..UiPrefs::default()
                };
                let (count, w, _h, gap) = cover_metrics(&prefs, true);
                let total = w.0 * count as f32 + gap.0 * (count.saturating_sub(1)) as f32;
                assert!(
                    total <= RAIL_INNER_WIDTH_REM + 0.01,
                    "rail overflow for {density:?}/{shape:?}: {total} > {RAIL_INNER_WIDTH_REM}"
                );
            }
        }
    }
}
