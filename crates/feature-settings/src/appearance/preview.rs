//! Responsive live library preview inside Settings -> Appearance.
//!
//! Draws from the user's real covers, theme, accent, font, density, cover
//! shape, cover corners, overlays, view tabs strip, and library backdrop.
//! A compact strip can expand into a detailed preview on narrow screens.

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
use irori_ui::theme::UiColors;
use irori_ui::{backend, models};

use super::{APPEARANCE_PREVIEW_RAIL_REM, ui_prefs};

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

/// Live library preview above the appearance controls.
pub(crate) struct AppearancePreview {
    compact_expanded: bool,
    selected: usize,
    _subscriptions: Vec<Subscription>,
}

impl AppearancePreview {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        let m = models(cx).clone();
        let art = irori_ui::art::art_store(cx);
        Self {
            compact_expanded: false,
            selected: 0,
            _subscriptions: vec![
                cx.observe(&m.settings, |_, _, cx| cx.notify()),
                cx.observe(&m.library, |_, _, cx| cx.notify()),
                cx.observe(&art, |_, _, cx| cx.notify()),
            ],
        }
    }

    /// Covers to show: recently played games first, then any with art.
    pub(crate) fn games(cx: &App) -> Vec<Arc<GameInfo>> {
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
        games.retain(|g| !g.is_dlc && !user.hidden.contains(&g.id().key()));
        // Include local games without downloaded artwork. GameCover falls
        // back to the executable icon or the game title for these entries.
        for game in &snapshot.games {
            if games.len() >= PREVIEW_COVERS_WIDE {
                break;
            }
            if !game.is_dlc
                && !user.hidden.contains(&game.id().key())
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
        let ink = BackdropInk::of_library(&prefs, url.as_deref(), cx);
        let c = UiColors::of(cx);
        let (radius_lg, ring, primary_fg, theme_name) = (
            cx.theme().radius_lg,
            cx.theme().ring,
            cx.theme().primary_foreground,
            cx.theme().theme_name().clone(),
        );
        let active_chip_fg = legible(c.primary, &[c.bg, c.secondary], TEXT_CONTRAST, cx);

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
            let key = if installed_count == 1 {
                "settings.preview.installed_one"
            } else {
                "settings.preview.installed_other"
            };
            t_args(key, &[("count", &installed_count.to_string())])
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
                        .border_color(c.hairline)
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
                                .when(prefs.cover_favourite && ix == 0, |d| {
                                    d.child(
                                        div()
                                            .absolute()
                                            .top_1()
                                            .right_1()
                                            .p_0p5()
                                            .rounded_full()
                                            .bg(c.bg.opacity(0.75))
                                            .child(
                                                Icon::new(IconName::Star)
                                                    .xsmall()
                                                    .text_color(c.primary),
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

        let play_pill = h_flex()
            .flex_shrink_0()
            .items_center()
            .gap_1()
            .px_2p5()
            .py_1()
            .rounded_full()
            .bg(c.primary)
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
                    .border_color(c.hairline)
                    .bg(c.bg)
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
                                                let tabs = [
                                                    ("settings.preview.tab_all", true),
                                                    ("settings.preview.tab_installed", false),
                                                    ("settings.preview.tab_favourites", false),
                                                ];
                                                col.child(h_flex().flex_wrap().gap_1p5().children(
                                                    tabs.into_iter().map(|(key, active)| {
                                                        div()
                                                            .px_2p5()
                                                            .py_0p5()
                                                            .rounded_full()
                                                            .text_xs()
                                                            .when(active, |d| {
                                                                d.bg(c.primary.opacity(0.18))
                                                                    .font_semibold()
                                                                    .text_color(active_chip_fg)
                                                            })
                                                            .when(!active, |d| {
                                                                d.bg(c.secondary.opacity(0.85))
                                                                    .text_color(c.muted)
                                                            })
                                                            .child(t(key))
                                                    }),
                                                ))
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
                                        .border_color(c.hairline)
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
                                                        .bg(c.primary),
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .font_medium()
                                                        .text_color(c.fg)
                                                        .min_w_0()
                                                        .truncate()
                                                        .child(theme_name),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .text_xs()
                                                .text_color(c.muted)
                                                .child(font_meta),
                                        ),
                                )
                            }),
                    ),
            )
            .when_some(note, |v, note| {
                v.child(div().text_xs().text_color(c.muted).child(note))
            })
            .into_any_element()
    }

    fn banner(&self, cx: &mut Context<Self>) -> AnyElement {
        let games = Self::games(cx);
        let prefs = ui_prefs(cx);
        let selected = self.selected.min(games.len().min(4).saturating_sub(1));
        let game = games.get(selected);
        let url = library_backdrop_url(&prefs, game.map(|g| g.as_ref()), cx);
        let ink = BackdropInk::of_panel_backed(url.as_deref(), cx);
        let c = UiColors::of(cx);
        let r = cx.theme().radius_lg;
        let corner = match prefs.cover_corners {
            CoverCorners::Square => px(1.),
            CoverCorners::Rounded => cx.theme().radius,
            CoverCorners::Round => r,
        };
        let title = game
            .map(|g| g.title.clone())
            .unwrap_or_else(|| t("settings.preview.subtitle_empty").to_string());
        let caption = format!(
            "{} · {} · {:.0}%",
            active_font_label(&prefs),
            density_label(prefs.density),
            prefs.font_size / 16. * 100.
        );
        let mut rail = h_flex().gap(rems(0.5 * prefs.density.spacing_scale()));
        for (i, g) in games.iter().take(4).enumerate() {
            rail = rail.child(
                div()
                    .id(("appearance-cover", i))
                    .debug_selector(move || format!("appearance-cover-{i}"))
                    .role(gpui_kit::Role::Button)
                    .aria_label(g.title.clone())
                    .rounded(corner)
                    .border_2()
                    .border_color(if i == selected { c.primary } else { c.hairline })
                    .cursor_pointer()
                    .keyboard_focusable(cx)
                    .child(
                        GameCover::new(g.clone())
                            .shape(prefs.cover_shape)
                            .radius(corner)
                            .width(rems(3.65 * prefs.density.cover_scale())),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selected = i;
                        cx.notify();
                    })),
            );
        }
        div()
            .relative()
            .w_full()
            .rounded(r)
            .id("appearance-banner")
            .debug_selector(|| "appearance-banner".into())
            .aria_label(t("settings.preview.live_heading"))
            .border_1()
            .border_color(c.hairline)
            .bg(c.secondary)
            .overflow_hidden()
            .child(library_backdrop(&prefs, url).radius(r))
            .child(
                h_flex()
                    .relative()
                    .p_4()
                    .gap_3()
                    .min_h(rems(8.5))
                    .items_center()
                    .w_full()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .text_color(ink.text)
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(ink.muted)
                                    .child(cx.theme().theme_name().clone()),
                            )
                            .child(div().text_lg().font_semibold().truncate().child(title))
                            .child(div().text_sm().truncate().child(caption)),
                    )
                    .child(rail),
            )
            .into_any_element()
    }
    fn render_compact_strip(&self, cx: &mut Context<Self>) -> AnyElement {
        let prefs = ui_prefs(cx);
        let c = UiColors::of(cx);
        let (radius_lg, theme_name) = (cx.theme().radius_lg, cx.theme().theme_name().clone());
        let strong = irori_ui::surface::hairline_strong(cx);
        let hover = irori_ui::surface::hover_wash(cx);
        let expanded = self.compact_expanded;
        let chevron = if expanded {
            IconName::ChevronUp
        } else {
            IconName::ChevronDown
        };
        let toggle_label = t(if expanded {
            "settings.preview.hide"
        } else {
            "settings.preview.show"
        });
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
            .bg(c.secondary)
            .border_1()
            .border_color(c.hairline)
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
                            .child(h_flex().flex_shrink_0().items_center().gap_0p5().children(
                                [c.bg, c.secondary, c.primary].into_iter().map(|swatch| {
                                    div()
                                        .size(rems(0.75))
                                        .rounded_full()
                                        .bg(swatch)
                                        .border_1()
                                        .border_color(strong)
                                }),
                            ))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(c.fg)
                                    .child(theme_name),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_full()
                                    .bg(c.bg)
                                    .border_1()
                                    .border_color(c.hairline)
                                    .text_xs()
                                    .text_color(c.muted)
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
                            .bg(c.bg)
                            .border_1()
                            .border_color(strong)
                            .text_xs()
                            .font_medium()
                            .text_color(c.fg)
                            .child(toggle_label)
                            .child(Icon::new(chevron).xsmall().text_color(c.muted)),
                    ),
            )
            .when(expanded, |card| {
                card.child(
                    div()
                        .w_full()
                        .p_3()
                        .border_t_1()
                        .border_color(c.hairline)
                        .child(self.render_preview_card(true, cx)),
                )
            })
            .into_any_element()
    }
}

impl Render for AppearancePreview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if super::viewport_rem(window) >= 61.
            && f32::from(irori_ui::style::visible_size(window).height)
                > f32::from(window.rem_size()) * 38.
        {
            self.banner(cx)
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
