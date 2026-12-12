//! A game's 10-foot page: portrait cover, frosted store badge, wordmark or bold
//! title, metadata and cached compatibility pills (`header`) above two
//! frosted-glass columns: the controller-driven action dock on the left and the
//! `LB`/`RB` tabbed info pane (or live log) on the right (`preview`).

mod achievements;
mod header;
mod overview;
mod preview;

pub(crate) use achievements::filtered_achievements;
pub(crate) use overview::overview_screenshots;

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnimationExt as _, AnyElement, ClickEvent, Context, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, SharedString, SpringAnimation, StatefulInteractiveElement as _,
    Styled as _, Window, div, rems,
};
use irori_core::GameInfo;
use irori_services::{GameAchievements, GameModsSummary};
use irori_ui::i18n::{t, t_args};
use irori_ui::motion::rise_in;

use super::home::SCROLL_SPRING;
use super::{BigPictureView, Colors, PageFocus};
use crate::layout::{Metrics, end_scroll, list_scroll};
use crate::model::{GameAction, GameState, PageRow, click_acts, default_platform, disabled_reason};
use crate::text::store_name;
use header::{COMPACT_COVER_W, COVER_W};

/// Height of a row, of the "Manage" caption, and of the action dock's padding,
/// in rem.
const ROW_H: f32 = 3.15;
const COMPACT_ROW_H: f32 = 2.85;
const CAPTION_H: f32 = 2.15;
const DOCK_PAD: f32 = 0.75;
/// Pages narrower than this (in rem) leave out the right info pane.
const DETAILS_FROM: f32 = 56.0;
/// Maximum content width (in rem) so ultrawide monitors stay balanced and
/// centered with the hero backdrop framing the sides.
const PAGE_MAX_W: f32 = 92.0;

/// Cached ProtonDB and Steam Deck ratings read off disk off the UI thread.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct CachedCompat {
    pub protondb: Option<&'static str>,
    pub steam_deck: Option<&'static str>,
}

/// Cached HowLongToBeat milestones in hours (Main, Main + Extras, Completionist).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct HltbSummary {
    pub main: Option<f32>,
    pub main_extra: Option<f32>,
    pub completionist: Option<f32>,
}

impl HltbSummary {
    pub fn from_hours(main: u32, main_extra: u32, completionist: u32) -> Option<Self> {
        let to_opt = |h: u32| (h > 0).then_some(h as f32);
        let out = Self {
            main: to_opt(main),
            main_extra: to_opt(main_extra),
            completionist: to_opt(completionist),
        };
        (out.main.is_some() || out.main_extra.is_some() || out.completionist.is_some())
            .then_some(out)
    }
}

/// Locally cached game details loaded asynchronously when a game page opens
/// so `render` never blocks on disk or network I/O.
#[derive(Debug, Clone, Default)]
pub(super) struct PageExtras {
    pub compat: Option<CachedCompat>,
    pub achievements: Option<GameAchievements>,
    pub achievement_list: Option<Arc<Vec<irori_core::Achievement>>>,
    pub hltb: Option<HltbSummary>,
    pub related: Vec<irori_services::related::Related>,
    pub mods: GameModsSummary,
    pub needs_prepare: bool,
    pub matched_bundled: Vec<std::path::PathBuf>,
}

impl BigPictureView {
    pub(super) fn render_page(
        &mut self,
        c: Colors,
        m: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(game) = self.page_game(cx) else {
            return div().into_any_element();
        };
        let state = self.page_state(&game, cx);
        let rows = self.current_page_rows(&game, cx);
        let show_log = self.show_log && rows.contains(&PageRow::Log);
        self.sync_log(show_log.then(|| game.id()).as_ref(), cx);
        let focused = self
            .page
            .as_ref()
            .map_or(0, |p| p.ix.min(rows.len().saturating_sub(1)));
        let row_h = if m.compact { COMPACT_ROW_H } else { ROW_H };
        let cover_w = if m.compact { COMPACT_COVER_W } else { COVER_W };
        let header_h = cover_w * 1.5;
        let page_m = Metrics {
            width: m.width.min(PAGE_MAX_W),
            ..m
        };
        // Padding, borders, and gaps around the header and action dock.
        let dock_chrome = DOCK_PAD * 2.0 + 0.75;
        let list_h = (m.height - m.top_bar - m.hints - header_h - 2.5 - dock_chrome).max(row_h);
        let caption_before = rows.iter().position(|r| r.starts_manage());
        let content = rows.len() as f32 * row_h + caption_before.map_or(0.0, |_| CAPTION_H);
        let scroll = end_scroll(
            list_scroll(focused, caption_before, row_h, CAPTION_H, list_h),
            content,
            list_h,
        );

        let mut list = Vec::with_capacity(rows.len() + 1);
        let mut captioned = false;
        for (ix, row) in rows.iter().copied().enumerate() {
            if row.starts_manage() && !captioned {
                captioned = true;
                list.push(
                    div()
                        .h(rems(CAPTION_H))
                        .pt_2()
                        .px_3()
                        .flex()
                        .items_end()
                        .pb_1()
                        .child(
                            div()
                                .w_full()
                                .pt_1p5()
                                .border_t_1()
                                .border_color(c.foreground.opacity(0.08))
                                .text_xs()
                                .font_bold()
                                .text_color(c.foreground.opacity(0.48))
                                .child(SharedString::from(
                                    t("bigpicture.page.manage").to_uppercase(),
                                )),
                        )
                        .into_any_element(),
                );
            }
            list.push(self.render_row(row, ix, ix == focused, &game, state, row_h, c, cx));
        }

        let key = game.id().key();
        let header = self.render_page_header(&game, state, c, page_m, window, cx);

        // The log shows on narrow pages too: it is what the user asked for.
        let details = if show_log {
            Some(self.render_log(c, window, cx))
        } else {
            (m.width >= DETAILS_FROM)
                .then(|| self.render_preview(&game, state, c, page_m, window, cx))
        };
        let is_dark = c.background.l < 0.5;
        let dock_bg = if irori_ui::theme::reduce_transparency(cx) {
            c.popover
        } else {
            c.popover.opacity(if is_dark { 0.80 } else { 0.92 })
        };
        let dock_w = if details.is_some() {
            (page_m.width * 0.29).clamp(21.0, 24.5)
        } else {
            page_m.width - 2.0 * m.gutter
        };
        let dock_focused = self
            .page
            .as_ref()
            .is_some_and(|p| p.focus == PageFocus::Dock);
        let lightbox = self
            .page
            .as_ref()
            .and_then(|p| p.screenshot_lightbox)
            .and_then(|ix| self.render_screenshot_lightbox(&game, ix, c, window, cx));
        let body = h_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .gap_5()
            .items_start()
            .child(
                div()
                    .id("bp-page-actions")
                    .role(Role::Menu)
                    .w(rems(dock_w))
                    .flex_shrink_0()
                    .h_full()
                    .p(rems(DOCK_PAD))
                    .rounded(rems(1.05))
                    .bg(dock_bg)
                    .border_1()
                    .border_color(if dock_focused && self.overlay.is_none() {
                        c.primary.opacity(0.35)
                    } else {
                        c.foreground.opacity(0.12)
                    })
                    .shadow_xl()
                    .relative()
                    .overflow_hidden()
                    .child(
                        div().size_full().relative().overflow_hidden().child(
                            v_flex()
                                .absolute()
                                .left_0()
                                .right_0()
                                .children(list)
                                .with_spring(
                                    "bp-page-scroll",
                                    SpringAnimation::new(SCROLL_SPRING).to(scroll),
                                    |el, v: f32| el.top(rems(-v)),
                                ),
                        ),
                    ),
            )
            .when_some(details, |d, details| d.child(details));

        let page_el = rise_in(
            SharedString::from(format!("bp-page-{key}")),
            div().size_full().px(rems(m.gutter)).pt_2().pb_3().child(
                v_flex()
                    .w_full()
                    .max_w(rems(PAGE_MAX_W))
                    .mx_auto()
                    .h_full()
                    .gap_5()
                    .child(header)
                    .child(body),
            ),
            16.,
        );
        match lightbox {
            Some(lb) => div()
                .size_full()
                .relative()
                .child(page_el)
                .child(lb)
                .into_any_element(),
            None => page_el,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_row(
        &self,
        row: PageRow,
        ix: usize,
        focused: bool,
        game: &Arc<GameInfo>,
        state: GameState,
        row_h: f32,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let focused = focused
            && self.overlay.is_none()
            && self
                .page
                .as_ref()
                .is_some_and(|p| p.focus == PageFocus::Dock);
        let is_dark = c.background.l < 0.5;
        let is_primary_cta = ix == 0 && matches!(row, PageRow::Action(_));
        let (icon, label) = match row {
            PageRow::Action(action) => (action.icon(), action.label()),
            PageRow::Platform => (IconName::Monitor, t("bigpicture.page.platform")),
            PageRow::PlayStatus => {
                let status = irori_ui::play_status::of(&game.id(), cx);
                (
                    status
                        .map(irori_ui::play_status::icon)
                        .unwrap_or(IconName::Bookmark),
                    t("bigpicture.page.play_status"),
                )
            }
            PageRow::Performance => (IconName::Gauge, t("bigpicture.page.performance")),
            PageRow::Mods => (IconName::Layers, t("bigpicture.page.mods")),
            PageRow::ModItem(mod_ix) => {
                let name = self
                    .page
                    .as_ref()
                    .and_then(|p| p.extras.mods.items.get(mod_ix))
                    .map(|m| SharedString::from(m.name.clone()))
                    .unwrap_or_default();
                (IconName::Check, name)
            }
            PageRow::Favourite => (
                if state.favourite {
                    IconName::StarFill
                } else {
                    IconName::Star
                },
                t("bigpicture.page.favourite"),
            ),
            PageRow::Log => (IconName::ScrollText, t("bigpicture.page.log")),
            PageRow::LogErrors => (IconName::TriangleAlert, t("bigpicture.page.log_errors")),
            PageRow::LogFilter => (IconName::ListFilter, t("bigpicture.page.log_filter")),
            PageRow::Hidden => (IconName::EyeOff, t("bigpicture.page.hidden")),
            PageRow::Manage => (IconName::Wrench, t("bigpicture.page.manage")),
        };
        let disabled = match row {
            PageRow::Action(action) => disabled_reason(action, state).is_some(),
            _ => false,
        };
        let pending =
            matches!(row, PageRow::Action(_)) && ix == 0 && self.pending.contains(&game.id());
        let ink = if is_primary_cta && focused {
            c.primary_foreground
        } else {
            c.foreground
        };
        let toggle = |on: bool| {
            div()
                .flex_shrink_0()
                .px_3()
                .py_0p5()
                .rounded_full()
                .text_xs()
                .font_bold()
                .map(|d| {
                    if on {
                        d.bg(c.primary).text_color(c.primary_foreground)
                    } else {
                        d.bg(c.foreground.opacity(if is_dark { 0.12 } else { 0.10 }))
                            .text_color(c.muted_foreground)
                    }
                })
                .child(t(if on {
                    "bigpicture.toggle.on"
                } else {
                    "bigpicture.toggle.off"
                }))
                .into_any_element()
        };
        let trailing: Option<AnyElement> = match row {
            PageRow::Action(_) if pending => Some(Spinner::new().into_any_element()),
            PageRow::Action(GameAction::SyncRomm) if self.syncing_romm => {
                Some(Spinner::new().into_any_element())
            }
            PageRow::Action(GameAction::Play) => game.install.as_ref().map(|install| {
                div()
                    .flex_shrink_0()
                    .px_2()
                    .py_0p5()
                    .rounded_full()
                    .bg(ink.opacity(if is_primary_cta && focused {
                        0.18
                    } else {
                        0.10
                    }))
                    .text_xs()
                    .font_semibold()
                    .text_color(ink.opacity(0.85))
                    .child(install.platform.label())
                    .into_any_element()
            }),
            PageRow::Action(GameAction::Uninstall) => Some(
                Icon::new(IconName::ChevronRight)
                    .small()
                    .text_color(ink.opacity(0.6))
                    .into_any_element(),
            ),
            PageRow::Action(_) => None,
            PageRow::Platform => {
                let current = self
                    .page
                    .as_ref()
                    .and_then(|p| p.platform)
                    .unwrap_or_else(|| default_platform(game));
                Some(
                    h_flex()
                        .flex_shrink_0()
                        .gap_1p5()
                        .items_center()
                        .text_sm()
                        .text_color(ink)
                        .child(
                            Icon::new(IconName::ChevronLeft)
                                .small()
                                .text_color(c.primary),
                        )
                        .child(div().font_bold().child(current.label()))
                        .child(
                            Icon::new(IconName::ChevronRight)
                                .small()
                                .text_color(c.primary),
                        )
                        .into_any_element(),
                )
            }
            PageRow::PlayStatus => {
                let status = irori_ui::play_status::of(&game.id(), cx);
                let val = match status {
                    Some(s) => irori_ui::play_status::label(s),
                    None => t("bigpicture.overlay.no_status"),
                };
                Some(
                    h_flex()
                        .flex_shrink_0()
                        .gap_1p5()
                        .items_center()
                        .text_sm()
                        .text_color(ink)
                        .child(
                            Icon::new(IconName::ChevronLeft)
                                .small()
                                .text_color(c.primary),
                        )
                        .child(div().max_w(rems(8.5)).truncate().font_bold().child(val))
                        .child(
                            Icon::new(IconName::ChevronRight)
                                .small()
                                .text_color(c.primary),
                        )
                        .into_any_element(),
                )
            }
            PageRow::Performance => Some(
                Icon::new(IconName::ChevronRight)
                    .small()
                    .text_color(ink.opacity(0.6))
                    .into_any_element(),
            ),
            PageRow::Mods => {
                let (vanilla, expanded, mods) = self
                    .page
                    .as_ref()
                    .map(|p| (p.mods_vanilla, p.mods_expanded, &p.extras.mods))
                    .map_or((false, false, None), |(v, e, m)| (v, e, Some(m)));
                let can_expand = mods.is_some_and(|m| m.items.len() > 1);
                let active = !vanilla && mods.is_some_and(|m| m.enabled_mods > 0);
                let control: AnyElement = if mods.is_some_and(|m| m.profiles.len() > 1) {
                    let value: SharedString = if vanilla {
                        t("bigpicture.page.mods_vanilla")
                    } else {
                        mods.map(|m| m.active_profile_name().to_string())
                            .unwrap_or_else(|| "Default".into())
                            .into()
                    };
                    h_flex()
                        .flex_shrink_0()
                        .gap_1p5()
                        .items_center()
                        .text_sm()
                        .child(
                            Icon::new(IconName::ChevronLeft)
                                .small()
                                .text_color(c.primary),
                        )
                        .child(div().max_w(rems(8.0)).truncate().font_bold().child(value))
                        .child(
                            Icon::new(IconName::ChevronRight)
                                .small()
                                .text_color(c.primary),
                        )
                        .into_any_element()
                } else {
                    toggle(active)
                };
                if can_expand {
                    let game_toggle = game.clone();
                    Some(
                        h_flex()
                            .flex_shrink_0()
                            .gap_2()
                            .items_center()
                            .child(
                                div()
                                    .id("bp-row-mods-toggle")
                                    .cursor_pointer()
                                    .on_click(cx.listener(
                                        move |this, event: &ClickEvent, window, cx| {
                                            cx.stop_propagation();
                                            if !click_acts(event.click_count()) {
                                                return;
                                            }
                                            if let Some(page) = &mut this.page {
                                                page.ix = ix;
                                            }
                                            this.change_value(
                                                PageRow::Mods,
                                                &game_toggle,
                                                true,
                                                cx,
                                            );
                                            this.focus.focus(window, cx);
                                        },
                                    ))
                                    .child(control),
                            )
                            .child(
                                Icon::new(if expanded {
                                    IconName::ChevronDown
                                } else {
                                    IconName::ChevronRight
                                })
                                .small()
                                .text_color(ink.opacity(0.65)),
                            )
                            .into_any_element(),
                    )
                } else {
                    Some(control)
                }
            }
            PageRow::ModItem(mod_ix) => {
                let enabled = self
                    .page
                    .as_ref()
                    .and_then(|p| p.extras.mods.items.get(mod_ix))
                    .is_some_and(|m| m.enabled);
                Some(toggle(enabled))
            }
            PageRow::Favourite => Some(toggle(state.favourite)),
            PageRow::Hidden => Some(toggle(state.hidden)),
            PageRow::Manage => Some(
                Icon::new(IconName::ChevronRight)
                    .small()
                    .text_color(ink.opacity(0.6))
                    .into_any_element(),
            ),
            PageRow::Log => Some(toggle(self.show_log)),
            PageRow::LogErrors => Some(toggle(self.log_filter.errors_only)),
            PageRow::LogFilter => {
                let query = self.log_filter.query(cx);
                Some(if query.is_empty() {
                    Icon::new(IconName::ChevronRight)
                        .small()
                        .text_color(ink.opacity(0.6))
                        .into_any_element()
                } else {
                    div()
                        .min_w_0()
                        .max_w(rems(10.))
                        .truncate()
                        .text_sm()
                        .font_bold()
                        .child(t_args("bigpicture.log.filter_value", &[("text", &query)]))
                        .into_any_element()
                })
            }
        };

        let mods_vanilla = self.page.as_ref().is_some_and(|p| p.mods_vanilla);
        let subtitle: Option<SharedString> = match row {
            PageRow::Action(GameAction::Play) if is_primary_cta => Some(t_args(
                if mods_vanilla {
                    "bigpicture.page.ready_to_launch_vanilla"
                } else {
                    "bigpicture.page.ready_to_launch"
                },
                &[("store", store_name(game.runner()).as_str())],
            )),
            PageRow::Mods => {
                if mods_vanilla {
                    Some(t("bigpicture.page.mods_vanilla"))
                } else {
                    let count = self.page.as_ref().map_or(0, |p| p.extras.mods.enabled_mods);
                    Some(match count {
                        1 => t("bigpicture.page.mods_active_one"),
                        other => t_args(
                            "bigpicture.page.mods_active_other",
                            &[("count", &other.to_string())],
                        ),
                    })
                }
            }
            PageRow::Action(GameAction::Install) if is_primary_cta && !disabled => {
                let platform = self
                    .page
                    .as_ref()
                    .and_then(|p| p.platform)
                    .unwrap_or_else(|| default_platform(game));
                Some(t_args(
                    "bigpicture.page.install_summary",
                    &[("platform", platform.label())],
                ))
            }
            _ => None,
        };

        let is_mod_subrow = matches!(row, PageRow::ModItem(_));
        let mod_subrow_enabled = match row {
            PageRow::ModItem(mod_ix) => self
                .page
                .as_ref()
                .and_then(|p| p.extras.mods.items.get(mod_ix))
                .is_some_and(|m| m.enabled),
            _ => false,
        };
        let icon_color = if is_primary_cta && focused {
            c.primary_foreground
        } else if is_primary_cta || focused || (row == PageRow::Favourite && state.favourite) {
            c.primary
        } else {
            c.muted_foreground
        };
        let element = h_flex()
            .id(row.id())
            .role(Role::MenuItem)
            .aria_label(label.clone())
            .aria_selected(focused)
            .when(focused, |d| d.aria_active_descendant())
            .w_full()
            .h_full()
            .when(is_mod_subrow, |d| d.pl_7().pr_3p5().text_sm().font_medium())
            .when(!is_mod_subrow, |d| d.px_3p5().text_base())
            .gap_3()
            .items_center()
            .rounded(rems(0.75))
            .border_1()
            .cursor_pointer()
            .map(|d| {
                if is_primary_cta && focused {
                    d.bg(c.primary)
                        .border_color(c.primary)
                        .text_color(c.primary_foreground)
                        .font_bold()
                        .shadow_lg()
                } else if focused {
                    d.bg(c.primary.opacity(if is_dark { 0.22 } else { 0.14 }))
                        .border_color(c.primary.opacity(0.88))
                        .text_color(c.foreground)
                        .font_bold()
                        .shadow_sm()
                } else if is_primary_cta {
                    d.bg(c.primary.opacity(if is_dark { 0.16 } else { 0.12 }))
                        .border_color(c.primary.opacity(0.45))
                        .text_color(c.foreground)
                        .font_semibold()
                        .hover(|s| s.bg(c.primary.opacity(0.24)))
                } else {
                    d.border_color(gpui_kit::transparent_black())
                        .text_color(c.foreground.opacity(0.92))
                        .font_medium()
                        .hover(|s| s.bg(c.foreground.opacity(0.08)))
                }
            })
            .when(disabled, |d| d.opacity(0.5))
            .when(is_mod_subrow && mods_vanilla && !focused, |d| {
                d.opacity(0.55)
            })
            .map(|d| {
                if is_mod_subrow {
                    d.child(div().flex_shrink_0().size_2().rounded_full().bg(
                        if mod_subrow_enabled && !mods_vanilla {
                            c.primary
                        } else {
                            ink.opacity(0.3)
                        },
                    ))
                } else {
                    d.child(Icon::new(icon).text_color(icon_color))
                }
            })
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .justify_center()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .line_height(rems(1.25))
                            .child(label),
                    )
                    .when_some(subtitle, |d, sub| {
                        d.child(
                            div()
                                .min_w_0()
                                .truncate()
                                .line_height(rems(1.05))
                                .text_xs()
                                .text_color(ink.opacity(if is_primary_cta && focused {
                                    0.82
                                } else {
                                    0.68
                                }))
                                .child(sub),
                        )
                    }),
            )
            .when_some(trailing, |d, t| d.child(t))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                if !click_acts(event.click_count()) {
                    return;
                }
                if let Some(page) = &mut this.page {
                    page.focus = PageFocus::Dock;
                    page.ix = ix;
                }
                if let Some(game) = this.page_game(cx) {
                    this.activate_row(row, game, window, cx);
                }
                this.focus.focus(window, cx);
                cx.notify();
            }));

        div()
            .w_full()
            .h(rems(row_h))
            .py_0p5()
            .child(element)
            .into_any_element()
    }
}
