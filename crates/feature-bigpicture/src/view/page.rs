//! A game's 10-foot page: portrait cover, store mark, dark wordmark or light
//! title, metadata and cached compatibility pills above two columns: the
//! controller-driven action list on the left and the `LB`/`RB` tabbed info
//! pane (or live log) on the right (`preview`).

mod preview;

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, ClickEvent, Context, Hsla,
    InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _, Role, SharedString,
    SpringAnimation, StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window, div,
    rems,
};
use irori_core::settings::{GameSettings, GameSettingsOverrides};
use irori_core::{ControllerSupport, GameInfo};
use irori_services::{GameAchievements, GameModsSummary};
use irori_ui::components::{GameCover, StoreLogo, art_img, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::motion::{QUICK, rise_in};
use irori_ui::style::{ICON_CONTRAST, TEXT_CONTRAST, legible};

use super::home::SCROLL_SPRING;
use super::{BigPictureView, Colors};
use crate::layout::{Metrics, end_scroll, list_scroll};
use crate::model::{
    GameAction, GameState, PageRow, click_acts, default_platform, disabled_reason,
    install_platforms, page_rows,
};
use crate::text::store_name;

/// Height of a row, of the "Manage" caption, and of the action dock's padding,
/// in rem.
const ROW_H: f32 = 3.0;
const COMPACT_ROW_H: f32 = 2.75;
const CAPTION_H: f32 = 1.85;
const DOCK_PAD: f32 = 0.625;
/// Pages narrower than this (in rem) leave out the right info pane.
const DETAILS_FROM: f32 = 56.0;
/// Portrait cover width in the 10-foot header, in rem.
const COVER_W: f32 = 7.5;
const COMPACT_COVER_W: f32 = 5.0;
/// Logo height and max width in the 10-foot header, in rem.
const LOGO_H: f32 = 4.75;
const LOGO_MAX_W: f32 = 22.0;

/// Cached ProtonDB and Steam Deck ratings read off disk off the UI thread.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct CachedCompat {
    pub protondb: Option<&'static str>,
    pub steam_deck: Option<&'static str>,
}

/// Locally cached game details loaded asynchronously when a game page opens
/// so `render` never blocks on disk or network I/O.
#[derive(Debug, Clone, Default)]
pub(super) struct PageExtras {
    pub compat: Option<CachedCompat>,
    pub achievements: Option<GameAchievements>,
    pub hltb_main_hours: Option<u32>,
    pub overrides_count: Option<usize>,
    pub mods: GameModsSummary,
}

/// Number of per-game settings keys differing from `defaults`.
pub(super) fn count_effective_overrides(
    defaults: &GameSettings,
    overrides: &GameSettingsOverrides,
) -> usize {
    if overrides.0.is_empty() {
        return 0;
    }
    GameSettingsOverrides::diff(defaults, &overrides.apply(defaults))
        .0
        .keys()
        .filter(|k| k.as_str() != "savesPathFound")
        .count()
}

/// `a` moved toward `b` by `t` (0…1).
fn mix(a: Hsla, b: Hsla, t: f32) -> Hsla {
    Hsla {
        h: a.h + (b.h - a.h) * t,
        s: a.s + (b.s - a.s) * t,
        l: a.l + (b.l - a.l) * t,
        a: a.a + (b.a - a.a) * t,
    }
}

/// Theme token colour for a ProtonDB tier label.
pub(super) fn protondb_color(tier: &str, c: Colors) -> Hsla {
    match tier {
        "Native" => c.blue,
        "Platinum" | "Gold" => c.green,
        "Silver" | "Bronze" => c.yellow,
        "Borked" => c.danger,
        _ => c.muted_foreground,
    }
}

/// Icon, translated label, and semantic colour for a Steam Deck status label.
pub(super) fn deck_badge(status: &str, c: Colors) -> Option<(IconName, SharedString, Hsla)> {
    let (icon, key, color) = match status {
        "Verified" => (
            IconName::CircleCheck,
            "bigpicture.page.deck_verified",
            c.green,
        ),
        "Playable" => (IconName::Info, "bigpicture.page.deck_playable", c.yellow),
        "Unsupported" => (IconName::Ban, "bigpicture.page.deck_unsupported", c.danger),
        _ => return None,
    };
    Some((icon, t(key), color))
}

pub(super) fn genres(game: &GameInfo) -> &[String] {
    if !game.genres.is_empty() {
        &game.genres
    } else {
        game.extra.as_ref().map_or(&[], |e| e.genres.as_slice())
    }
}

pub(super) fn release_date(game: &GameInfo) -> Option<&str> {
    game.release_date
        .as_deref()
        .or_else(|| game.extra.as_ref().and_then(|e| e.release_date.as_deref()))
}

/// Compact semantic pill used for cached ProtonDB and Steam Deck badges.
pub(super) fn compat_pill(
    icon: Option<IconName>,
    dot: bool,
    label: SharedString,
    accent: Hsla,
    c: Colors,
    cx: &App,
) -> AnyElement {
    let dark = c.background.l < 0.5;
    let text_color = legible(accent, &[c.background], TEXT_CONTRAST, cx);
    let icon_color = legible(accent, &[c.background], ICON_CONTRAST, cx);
    h_flex()
        .flex_shrink_0()
        .items_center()
        .gap_1p5()
        .px_2p5()
        .py_0p5()
        .rounded_full()
        .bg(accent.opacity(if dark { 0.16 } else { 0.12 }))
        .border_1()
        .border_color(accent.opacity(if dark { 0.36 } else { 0.32 }))
        .text_xs()
        .font_semibold()
        .text_color(text_color)
        .when(dot, |d| {
            d.child(
                div()
                    .flex_shrink_0()
                    .size_1p5()
                    .rounded_full()
                    .bg(icon_color),
            )
        })
        .when_some(icon, |d, icon| {
            d.child(Icon::new(icon).xsmall().text_color(icon_color))
        })
        .child(label)
        .into_any_element()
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
        let state = Self::game_state(&game, cx);
        let platforms = install_platforms(&game);
        let (mods_count, mods_expanded) = self.page_mods_state();
        let rows = page_rows(
            state,
            platforms.len(),
            self.show_log,
            mods_count,
            mods_expanded,
        );
        let show_log = self.show_log && rows.contains(&PageRow::Log);
        self.sync_log(show_log.then(|| game.id()).as_ref(), cx);
        let focused = self
            .page
            .as_ref()
            .map_or(0, |p| p.ix.min(rows.len().saturating_sub(1)));
        let row_h = if m.compact { COMPACT_ROW_H } else { ROW_H };
        let cover_w = if m.compact { COMPACT_COVER_W } else { COVER_W };
        let header_h = cover_w * 1.5;
        // Padding, borders, and gaps around the header and action dock.
        let dock_chrome = DOCK_PAD * 2.0 + 0.5;
        let list_h = (m.height - m.top_bar - m.hints - header_h - 2.25 - dock_chrome).max(row_h);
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
                        .px_4()
                        .flex()
                        .items_end()
                        .pb_1()
                        .text_xs()
                        .font_bold()
                        .text_color(c.foreground.opacity(0.55))
                        .child(SharedString::from(
                            t("bigpicture.page.manage").to_uppercase(),
                        ))
                        .into_any_element(),
                );
            }
            list.push(self.render_row(row, ix, ix == focused, &game, state, row_h, c, cx));
        }

        let key = game.id().key();
        let header = self.render_page_header(&game, state, c, m, window, cx);

        // The log shows on narrow pages too: it is what the user asked for.
        let details = if show_log {
            Some(self.render_log(c, window, cx))
        } else {
            (m.width >= DETAILS_FROM).then(|| self.render_preview(&game, state, c, m, window, cx))
        };
        let is_dark = c.background.l < 0.5;
        let dock_bg = if irori_ui::theme::reduce_transparency(cx) {
            c.popover
        } else {
            c.popover.opacity(if is_dark { 0.82 } else { 0.92 })
        };
        let body = h_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .gap_6()
            .items_start()
            .child(
                div()
                    .id("bp-page-actions")
                    .role(Role::Menu)
                    .w(rems(if details.is_some() {
                        (m.width * 0.31).clamp(21.0, 26.0)
                    } else {
                        m.width - 2.0 * m.gutter
                    }))
                    .flex_shrink_0()
                    .h_full()
                    .p(rems(DOCK_PAD))
                    .rounded(c.radius_lg)
                    .bg(dock_bg)
                    .border_1()
                    .border_color(c.border.opacity(if is_dark { 0.85 } else { 1.0 }))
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

        rise_in(
            SharedString::from(format!("bp-page-{key}")),
            v_flex()
                .size_full()
                .px(rems(m.gutter))
                .pt_2()
                .pb_3()
                .gap_4()
                .child(header)
                .child(body),
            16.,
        )
    }

    fn render_page_header(
        &self,
        game: &Arc<GameInfo>,
        state: GameState,
        c: Colors,
        m: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let cover_w = if m.compact { COMPACT_COVER_W } else { COVER_W };
        let header_h = cover_w * 1.5;
        let is_dark = c.background.l < 0.5;
        // Store wordmarks are designed for dark backdrops; light themes show the bold title.
        let logo = Some(game)
            .filter(|_| is_dark && !m.compact)
            .and_then(|g| g.art_logo.as_deref())
            .filter(|url| !url.is_empty())
            .and_then(|url| art_img(url, physical_width(rems(LOGO_MAX_W), window), true, cx));

        let heading = match logo {
            Some(logo) => div()
                .id("bp-page-title")
                .role(Role::Heading)
                .aria_label(SharedString::from(game.title.clone()))
                .h(rems(LOGO_H))
                .max_w_full()
                .overflow_hidden()
                .child(
                    logo.image_cache(&self.image_cache)
                        .h(rems(LOGO_H))
                        .max_w(rems(LOGO_MAX_W))
                        .object_fit(ObjectFit::Contain),
                )
                .into_any_element(),
            None => div()
                .id("bp-page-title")
                .role(Role::Heading)
                .text_size(rems(if m.compact { 2.0 } else { 2.5 }))
                .line_height(rems(if m.compact { 2.4 } else { 2.85 }))
                .font_extrabold()
                .text_color(c.foreground)
                .line_clamp(if m.compact { 1 } else { 2 })
                .child(game.title.clone())
                .into_any_element(),
        };

        let compat = self.page.as_ref().and_then(|p| p.extras.compat);
        let mut pills: Vec<AnyElement> = Self::status_pill(game, state, cx)
            .map(|p| div().flex_shrink_0().child(p).into_any_element())
            .into_iter()
            .collect();
        if let Some(tier) = compat.and_then(|cc| cc.protondb) {
            pills.push(compat_pill(
                None,
                true,
                t_args("bigpicture.page.protondb_badge", &[("tier", tier)]),
                protondb_color(tier, c),
                c,
                cx,
            ));
        }
        if let Some((icon, label, color)) = compat
            .and_then(|cc| cc.steam_deck)
            .and_then(|s| deck_badge(s, c))
        {
            pills.push(compat_pill(Some(icon), false, label, color, c, cx));
        }
        if let Some(support) = (!m.compact).then_some(game.controller_support).flatten() {
            let key = match support {
                ControllerSupport::Full => "bigpicture.details.controller_full",
                ControllerSupport::Partial => "bigpicture.details.controller_partial",
            };
            pills.push(compat_pill(
                Some(IconName::Gamepad2),
                false,
                t(key),
                c.foreground,
                c,
                cx,
            ));
        }
        if !m.compact {
            let lib = models(cx).library.read(cx);
            let game_id = game.id();
            for (cat, name) in lib.user.categories_in_order() {
                if !irori_ui::categories::contains(&cat, &game_id, &lib.user, &lib.categories) {
                    continue;
                }
                let look = lib.user.category_look(&cat);
                let icon = irori_ui::categories::icon_for(&cat, look.icon.as_deref());
                let tint =
                    irori_ui::categories::colour(look.colour.as_deref(), cx).unwrap_or(c.primary);
                pills.push(compat_pill(Some(icon), false, name.into(), tint, c, cx));
                if pills.len() >= 6 {
                    break;
                }
            }
        }

        let subtitle = facts_line(game).unwrap_or_else(|| Self::meta_line(game, state, false, cx));

        h_flex()
            .min_h(rems(header_h))
            .flex_shrink_0()
            .gap_6()
            .items_end()
            .child(
                div()
                    .flex_shrink_0()
                    .rounded(c.radius_lg)
                    .overflow_hidden()
                    .shadow_lg()
                    .border_1()
                    .border_color(c.foreground.opacity(0.16))
                    .child(
                        GameCover::new(game.clone())
                            .width(rems(cover_w))
                            .radius(c.radius_lg),
                    ),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1p5()
                    .pb_0p5()
                    .child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .text_xs()
                            .font_bold()
                            .text_color(c.foreground.opacity(0.68))
                            .when_some(StoreLogo::of_runner(game.runner()), |d, logo| {
                                d.child(logo.icon().xsmall().text_color(c.foreground.opacity(0.68)))
                            })
                            .child(SharedString::from(store_name(game.runner()).to_uppercase())),
                    )
                    .child(heading)
                    .child(
                        h_flex()
                            .gap_2p5()
                            .min_w_0()
                            .items_center()
                            .flex_wrap()
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_base()
                                    .text_color(c.foreground.opacity(0.78))
                                    .child(subtitle),
                            )
                            .children(pills),
                    ),
            )
            .into_any_element()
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
        let focused = focused && self.overlay.is_none();
        let (icon, label) = match row {
            PageRow::Action(action) => (action.icon(), action.label()),
            PageRow::Platform => (IconName::Monitor, t("bigpicture.page.platform")),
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
            PageRow::Settings => (IconName::SlidersHorizontal, t("bigpicture.page.settings")),
            PageRow::Log => (IconName::ScrollText, t("bigpicture.page.log")),
            PageRow::LogErrors => (IconName::TriangleAlert, t("bigpicture.page.log_errors")),
            PageRow::LogFilter => (IconName::ListFilter, t("bigpicture.page.log_filter")),
            PageRow::Hidden => (IconName::EyeOff, t("bigpicture.page.hidden")),
        };
        let disabled = match row {
            PageRow::Action(action) => disabled_reason(action, state).is_some(),
            _ => false,
        };
        let pending =
            matches!(row, PageRow::Action(_)) && ix == 0 && self.pending.contains(&game.id());
        let (fg, bg) = (c.foreground, c.background);

        // On the focused row's highlight, secondary pills and values use its ink.
        let ink = if focused { bg } else { fg };
        let toggle = |on: bool| {
            div()
                .flex_shrink_0()
                .px_3()
                .py_0p5()
                .rounded_full()
                .text_sm()
                .font_bold()
                .map(|d| {
                    if on {
                        d.bg(c.primary).text_color(c.primary_foreground)
                    } else {
                        d.bg(ink.opacity(0.15)).text_color(ink.opacity(0.8))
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
            PageRow::Action(GameAction::Play) => game.install.as_ref().map(|install| {
                div()
                    .flex_shrink_0()
                    .text_sm()
                    .font_semibold()
                    .text_color(ink.opacity(0.75))
                    .child(install.platform.label())
                    .into_any_element()
            }),
            PageRow::Action(GameAction::Uninstall) => {
                Some(Icon::new(IconName::ChevronRight).into_any_element())
            }
            PageRow::Settings => {
                let count = self.page.as_ref().and_then(|p| p.extras.overrides_count);
                let summary = count.map(|n| match n {
                    0 => t("bigpicture.page.settings_defaults"),
                    1 => t("bigpicture.page.settings_override_one"),
                    other => t_args(
                        "bigpicture.page.settings_override_other",
                        &[("count", &other.to_string())],
                    ),
                });
                Some(
                    h_flex()
                        .flex_shrink_0()
                        .gap_2()
                        .items_center()
                        .when_some(summary, |d, text| {
                            d.child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(ink.opacity(0.75))
                                    .child(text),
                            )
                        })
                        .child(Icon::new(IconName::ChevronRight).small())
                        .into_any_element(),
                )
            }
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
                        .gap_2()
                        .items_center()
                        .text_sm()
                        .child(Icon::new(IconName::ChevronLeft).small())
                        .child(div().font_bold().child(current.label()))
                        .child(Icon::new(IconName::ChevronRight).small())
                        .into_any_element(),
                )
            }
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
                        .gap_2()
                        .items_center()
                        .text_sm()
                        .child(Icon::new(IconName::ChevronLeft).small())
                        .child(div().max_w(rems(8.0)).truncate().font_bold().child(value))
                        .child(Icon::new(IconName::ChevronRight).small())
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
            PageRow::Log => Some(toggle(self.show_log)),
            PageRow::LogErrors => Some(toggle(self.log_filter.errors_only)),
            PageRow::LogFilter => {
                let query = self.log_filter.query(cx);
                Some(if query.is_empty() {
                    Icon::new(IconName::ChevronRight).into_any_element()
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

        let is_primary_cta = ix == 0 && matches!(row, PageRow::Action(_));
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
                    let count = self
                        .page
                        .as_ref()
                        .map_or(0, |p| p.extras.mods.enabled_mods);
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
        let element = h_flex()
            .id(row.id())
            .role(Role::MenuItem)
            .aria_label(label.clone())
            .aria_selected(focused)
            .when(focused, |d| d.aria_active_descendant())
            .w_full()
            .h_full()
            .when(is_mod_subrow, |d| d.pl_7().pr_3p5().text_sm().font_medium())
            .when(!is_mod_subrow, |d| d.px_3p5().text_base().font_semibold())
            .gap_3()
            .items_center()
            .rounded(c.radius)
            .border_1()
            .cursor_pointer()
            .text_color(fg)
            .map(|d| {
                if is_primary_cta && !focused {
                    d.bg(c.primary.opacity(0.16))
                        .border_color(c.primary.opacity(0.42))
                        .hover(|s| s.bg(c.primary.opacity(0.24)))
                } else {
                    d.border_color(gpui_kit::transparent_black())
                        .when(!focused, |d| d.hover(|s| s.bg(c.foreground.opacity(0.08))))
                }
            })
            .when(disabled, |d| d.opacity(0.5))
            .when(is_mod_subrow && mods_vanilla && !focused, |d| {
                d.opacity(0.55)
            })
            .map(|d| {
                if is_mod_subrow {
                    d.child(
                        div()
                            .flex_shrink_0()
                            .size_2()
                            .rounded_full()
                            .bg(if mod_subrow_enabled && !mods_vanilla {
                                c.primary
                            } else {
                                ink.opacity(0.3)
                            }),
                    )
                } else {
                    d.child(Icon::new(icon))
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
                                .line_height(rems(1.0))
                                .text_xs()
                                .opacity(0.72)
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
                    page.ix = ix;
                }
                if let Some(game) = this.page_game(cx) {
                    this.activate_row(row, game, window, cx);
                }
                this.focus.focus(window, cx);
                cx.notify();
            }));
        let inner = if focused {
            // The highlight comes up quickly, its text turning with it.
            element
                .with_animation(
                    SharedString::from(format!("{}-focus", row.id())),
                    Animation::new(QUICK).with_easing(gpui_kit::ease_in_out),
                    move |el, t| el.bg(fg.opacity(t)).text_color(mix(fg, bg, t)),
                )
                .into_any_element()
        } else {
            element.into_any_element()
        };
        div()
            .w_full()
            .h(rems(row_h))
            .py_0p5()
            .child(inner)
            .into_any_element()
    }
}

/// Release year and genres under the title ("2026 · Action · Adventure").
fn facts_line(game: &GameInfo) -> Option<SharedString> {
    let mut parts: Vec<String> = release_date(game)
        .filter(|d| d.len() >= 4)
        .map(|d| d.chars().take(4).collect())
        .into_iter()
        .collect();
    parts.extend(genres(game).iter().take(3).cloned());
    (!parts.is_empty()).then(|| parts.join(" · ").into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn effective_overrides_skip_default_values_and_internal_keys() {
        let defaults = GameSettings::default();
        assert_eq!(
            count_effective_overrides(&defaults, &GameSettingsOverrides::default()),
            0
        );
        let overrides: GameSettingsOverrides = serde_json::from_value(json!({
            "enableEsync": !defaults.enable_esync,
            "showFps": defaults.show_fps,
            "launcherArgs": "-vulkan",
            "savesPathFound": { "prefix": "/p", "proton": true, "path": "/s", "gogSaves": [] }
        }))
        .unwrap();
        assert_eq!(count_effective_overrides(&defaults, &overrides), 2);
    }
}
