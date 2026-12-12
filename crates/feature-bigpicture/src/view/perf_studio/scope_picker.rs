//! Inline 10-foot Scope / Game Picker inside `Overlay::PerfStudio` (`Y` or
//! clicking the scope pill) allowing instant switching between `Global`,
//! Steam games, and any other installed game without closing Performance Studio.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_core::{GameId, GameInfo, Runner};
use irori_ui::components::{GameCover, StoreLogo};
use irori_ui::i18n::t;
use irori_ui::models;

use super::PerfScope;
use crate::gamepad::GamepadInput;
use crate::text::store_name;
use crate::view::glyphs::{active_kind, glyph};
use crate::view::{BigPictureView, Colors};

/// One selectable entry inside the Performance Studio scope picker.
#[derive(Debug, Clone)]
pub(crate) struct ScopePickerEntry {
    pub scope: PerfScope,
    pub runner: Option<Runner>,
    pub game: Option<Arc<GameInfo>>,
    pub is_running: bool,
}

/// Filter mode inside the scope picker (`All` installed vs `Steam` games only).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum ScopePickerFilter {
    #[default]
    All,
    Steam,
}

/// Open state of the Performance Studio inline game switcher.
pub(crate) struct ScopePickerState {
    pub all_entries: Vec<ScopePickerEntry>,
    pub filter: ScopePickerFilter,
    pub ix: usize,
    pub scroll: ScrollHandle,
}

impl ScopePickerState {
    pub fn visible_entries(&self) -> Vec<&ScopePickerEntry> {
        match self.filter {
            ScopePickerFilter::All => self.all_entries.iter().collect(),
            ScopePickerFilter::Steam => self
                .all_entries
                .iter()
                .filter(|e| e.runner == Some(Runner::Steam))
                .collect(),
        }
    }

    pub fn steam_count(&self) -> usize {
        self.all_entries
            .iter()
            .filter(|e| e.runner == Some(Runner::Steam))
            .count()
    }

    pub fn toggle_filter(&mut self) {
        if self.steam_count() == 0 {
            self.filter = ScopePickerFilter::All;
            return;
        }
        self.filter = match self.filter {
            ScopePickerFilter::All => ScopePickerFilter::Steam,
            ScopePickerFilter::Steam => ScopePickerFilter::All,
        };
        self.ix = 0;
        self.scroll.scroll_to_item(0);
    }
}

/// Build the ordered picker entries: `Global` first, then all installed games
/// with running game first, candidate/focused game next, then Steam games and
/// remaining installed games sorted alphabetically.
pub(crate) fn build_scope_entries(
    running: &[GameId],
    candidate: Option<&GameId>,
    cx: &App,
) -> Vec<ScopePickerEntry> {
    let lib = models(cx).library.read(cx);
    let mut games: Vec<ScopePickerEntry> = lib
        .snapshot
        .games
        .iter()
        .filter(|g| g.is_installed && !g.runner().is_read_only())
        .map(|g| {
            let id = g.id();
            ScopePickerEntry {
                is_running: running.contains(&id),
                runner: Some(g.runner()),
                game: Some(g.clone()),
                scope: PerfScope::Game(id, g.title.clone()),
            }
        })
        .collect();

    // Ensure candidate/running games are present even in minimal test libraries.
    for id in running.iter().chain(candidate) {
        if !games.iter().any(|e| e.scope.game_id() == Some(id)) {
            let found = lib.snapshot.games.iter().find(|g| g.id() == *id).cloned();
            let title = found
                .as_ref()
                .map(|g| g.title.clone())
                .unwrap_or_else(|| id.app_name.to_string());
            games.push(ScopePickerEntry {
                is_running: running.contains(id),
                runner: Some(id.runner),
                game: found,
                scope: PerfScope::Game(id.clone(), title),
            });
        }
    }

    games.sort_by(|a, b| {
        let a_cand = candidate.is_some() && a.scope.game_id() == candidate;
        let b_cand = candidate.is_some() && b.scope.game_id() == candidate;
        let a_steam = a.runner == Some(Runner::Steam);
        let b_steam = b.runner == Some(Runner::Steam);
        let a_title = match &a.scope {
            PerfScope::Game(_, t) => t.to_ascii_lowercase(),
            PerfScope::Global => String::new(),
        };
        let b_title = match &b.scope {
            PerfScope::Game(_, t) => t.to_ascii_lowercase(),
            PerfScope::Global => String::new(),
        };
        b.is_running
            .cmp(&a.is_running)
            .then_with(|| b_cand.cmp(&a_cand))
            .then_with(|| b_steam.cmp(&a_steam))
            .then_with(|| a_title.cmp(&b_title))
    });

    let mut out = Vec::with_capacity(games.len() + 1);
    out.push(ScopePickerEntry {
        scope: PerfScope::Global,
        runner: None,
        game: None,
        is_running: false,
    });
    out.extend(games);
    out
}

impl BigPictureView {
    pub(crate) fn open_perf_scope_picker(&mut self, cx: &mut Context<Self>) {
        let running = irori_ui::backend(cx).running_games();
        let (candidate, current_scope) = {
            let Some(st) = self.perf_studio.as_ref() else {
                return;
            };
            (
                st.candidate_game.as_ref().map(|(id, _)| id.clone()),
                st.scope.clone(),
            )
        };
        let all_entries = build_scope_entries(&running, candidate.as_ref(), cx);
        // When opening from Global with games available, pre-focus row 1 so
        // `Y -> A` is a 2-tap shortcut to the running/focused game.
        let initial_ix = match current_scope {
            PerfScope::Global if all_entries.len() > 1 => 1,
            _ => all_entries
                .iter()
                .position(|e| e.scope == current_scope)
                .unwrap_or(0),
        };
        let scroll = ScrollHandle::new();
        scroll.scroll_to_item(initial_ix);
        if let Some(st) = self.perf_studio.as_mut() {
            st.scope_picker = Some(ScopePickerState {
                all_entries,
                filter: ScopePickerFilter::All,
                ix: initial_ix,
                scroll,
            });
        }
        self.emit_cue(crate::nav_sound::Cue::MenuOpen, cx);
        cx.notify();
    }

    pub(crate) fn select_perf_scope(&mut self, next: PerfScope, cx: &mut Context<Self>) {
        let b = irori_ui::backend(cx);
        if let Some(st) = self.perf_studio.as_mut() {
            st.scope_picker = None;
            st.scope = next.clone();
            st.game_settings = match &next {
                PerfScope::Game(id, _) => Some(b.settings.game(id)),
                PerfScope::Global => None,
            };
            st.ix = 0;
            st.scroll.scroll_to_item(0);
            st.status_msg = None;
        }
        self.refresh_perf_game_probes(cx);
        self.emit_cue(crate::nav_sound::Cue::Toggle, cx);
        cx.notify();
    }

    pub(crate) fn handle_scope_picker_input(
        &mut self,
        input: GamepadInput,
        cx: &mut Context<Self>,
    ) {
        match input {
            GamepadInput::Up => {
                if let Some(picker) = self
                    .perf_studio
                    .as_mut()
                    .and_then(|s| s.scope_picker.as_mut())
                {
                    picker.ix = picker.ix.saturating_sub(1);
                    picker.scroll.scroll_to_item(picker.ix);
                }
            }
            GamepadInput::Down => {
                if let Some(picker) = self
                    .perf_studio
                    .as_mut()
                    .and_then(|s| s.scope_picker.as_mut())
                {
                    let last = picker.visible_entries().len().saturating_sub(1);
                    picker.ix = (picker.ix + 1).min(last);
                    picker.scroll.scroll_to_item(picker.ix);
                }
            }
            GamepadInput::Left
            | GamepadInput::Right
            | GamepadInput::PrevPage
            | GamepadInput::NextPage => {
                if let Some(picker) = self
                    .perf_studio
                    .as_mut()
                    .and_then(|s| s.scope_picker.as_mut())
                {
                    picker.toggle_filter();
                }
                self.emit_cue(crate::nav_sound::Cue::Toggle, cx);
            }
            GamepadInput::Confirm => {
                let chosen = self
                    .perf_studio
                    .as_ref()
                    .and_then(|s| s.scope_picker.as_ref())
                    .and_then(|p| p.visible_entries().get(p.ix).map(|e| e.scope.clone()));
                if let Some(scope) = chosen {
                    self.select_perf_scope(scope, cx);
                }
            }
            GamepadInput::Back | GamepadInput::Search | GamepadInput::Menu => {
                if let Some(st) = self.perf_studio.as_mut() {
                    st.scope_picker = None;
                }
            }
            _ => {}
        }
        cx.notify();
    }

    pub(crate) fn render_perf_scope_picker(
        &self,
        c: Colors,
        is_dark: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let st = self.perf_studio.as_ref()?;
        let picker = st.scope_picker.as_ref()?;
        let kind = active_kind(cx);
        let steam_count = picker.steam_count();
        let visible = picker.visible_entries();
        let active_ix = picker.ix.min(visible.len().saturating_sub(1));

        let filter_pill =
            |id: &'static str, label: SharedString, target: ScopePickerFilter, active: bool| {
                h_flex()
                    .id(id)
                    .px_3()
                    .h(rems(1.9))
                    .items_center()
                    .rounded_full()
                    .border_1()
                    .cursor_pointer()
                    .text_xs()
                    .font_semibold()
                    .map(|d| {
                        if active {
                            d.bg(c.primary.opacity(if is_dark { 0.24 } else { 0.16 }))
                                .border_color(c.primary.opacity(0.75))
                                .text_color(c.foreground)
                        } else {
                            d.bg(c.foreground.opacity(0.06))
                                .border_color(gpui_kit::transparent_black())
                                .text_color(c.muted_foreground)
                                .hover(|s| s.bg(c.foreground.opacity(0.12)))
                        }
                    })
                    .child(label)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(p) = this
                            .perf_studio
                            .as_mut()
                            .and_then(|s| s.scope_picker.as_mut())
                        {
                            p.filter = target;
                            p.ix = 0;
                            p.scroll.scroll_to_item(0);
                        }
                        this.focus.focus(window, cx);
                        cx.notify();
                    }))
            };

        let all_label = SharedString::from(format!(
            "{} ({})",
            t("bigpicture.perf.scope_all"),
            picker.all_entries.len().saturating_sub(1)
        ));
        let steam_label = SharedString::from(format!("Steam ({steam_count})"));

        let list = v_flex()
            .id("bp-perf-scope-list")
            .track_scroll(&picker.scroll)
            .flex_1()
            .min_h_0()
            .w_full()
            .gap_1p5()
            .pr_1()
            .overflow_y_scroll()
            .children(visible.into_iter().enumerate().map(|(ix, entry)| {
                let focused = ix == active_ix;
                let selected = entry.scope == st.scope;
                let scope_click = entry.scope.clone();
                let title: SharedString = match &entry.scope {
                    PerfScope::Global => t("bigpicture.perf.scope_global"),
                    PerfScope::Game(_, name) => SharedString::from(name.clone()),
                };
                let store_badge: Option<SharedString> = if entry.is_running {
                    Some(t("bigpicture.badge.playing"))
                } else {
                    entry.runner.map(store_name)
                };
                let thumb: AnyElement = match &entry.game {
                    Some(game) => div()
                        .flex_shrink_0()
                        .w(rems(2.05))
                        .h(rems(2.75))
                        .rounded(rems(0.35))
                        .overflow_hidden()
                        .border_1()
                        .border_color(if focused {
                            c.primary.opacity(0.7)
                        } else {
                            c.foreground.opacity(0.14)
                        })
                        .child(
                            GameCover::new(game.clone())
                                .width(rems(2.05))
                                .radius(gpui_kit::px(6.0)),
                        )
                        .into_any_element(),
                    None => div()
                        .flex_shrink_0()
                        .w(rems(2.05))
                        .h(rems(2.75))
                        .rounded(rems(0.35))
                        .bg(if focused {
                            c.primary.opacity(0.20)
                        } else {
                            c.foreground.opacity(0.08)
                        })
                        .border_1()
                        .border_color(if focused {
                            c.primary.opacity(0.55)
                        } else {
                            c.foreground.opacity(0.12)
                        })
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(Icon::new(IconName::Globe).small().text_color(if focused {
                            c.primary
                        } else {
                            c.muted_foreground
                        }))
                        .into_any_element(),
                };
                h_flex()
                    .id(SharedString::from(format!("bp-perf-scope-row-{ix}")))
                    .role(Role::MenuItem)
                    .aria_selected(focused)
                    .w_full()
                    .h(rems(3.55))
                    .px_3()
                    .gap_3()
                    .items_center()
                    .justify_between()
                    .rounded(rems(0.75))
                    .border_1()
                    .cursor_pointer()
                    .map(|d| {
                        if focused {
                            d.bg(c.primary.opacity(if is_dark { 0.24 } else { 0.16 }))
                                .border_color(c.primary.opacity(0.85))
                                .text_color(c.foreground)
                                .font_bold()
                        } else {
                            d.bg(c.foreground.opacity(if is_dark { 0.04 } else { 0.03 }))
                                .border_color(gpui_kit::transparent_black())
                                .text_color(c.foreground.opacity(0.9))
                                .font_medium()
                                .hover(|s| s.bg(c.foreground.opacity(0.10)))
                        }
                    })
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_3()
                            .items_center()
                            .child(thumb)
                            .child(div().flex_1().min_w_0().truncate().text_base().child(title)),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .gap_2()
                            .items_center()
                            .when_some(store_badge, |d, badge| {
                                let badge_color = if entry.is_running {
                                    c.primary
                                } else {
                                    c.muted_foreground
                                };
                                d.child(
                                    h_flex()
                                        .gap_1()
                                        .items_center()
                                        .px_2p5()
                                        .py_0p5()
                                        .rounded_full()
                                        .bg(if entry.is_running {
                                            c.primary.opacity(0.20)
                                        } else {
                                            c.foreground.opacity(0.08)
                                        })
                                        .text_xs()
                                        .font_semibold()
                                        .text_color(badge_color)
                                        .when_some(
                                            (!entry.is_running)
                                                .then(|| {
                                                    entry.runner.and_then(StoreLogo::of_runner)
                                                })
                                                .flatten(),
                                            |d, logo| {
                                                d.child(
                                                    logo.icon().xsmall().text_color(badge_color),
                                                )
                                            },
                                        )
                                        .child(badge),
                                )
                            })
                            .when(selected, |d| {
                                d.child(Icon::new(IconName::Check).small().text_color(c.primary))
                            }),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.select_perf_scope(scope_click.clone(), cx);
                        this.focus.focus(window, cx);
                    }))
            }));

        Some(
            div()
                .id("bp-perf-scope-backdrop")
                .absolute()
                .inset_0()
                .bg(gpui_kit::black().opacity(if is_dark { 0.56 } else { 0.32 }))
                .rounded(rems(1.1))
                .flex()
                .items_center()
                .justify_center()
                .on_click(cx.listener(|this, _, window, cx| {
                    if let Some(st) = this.perf_studio.as_mut() {
                        st.scope_picker = None;
                    }
                    this.focus.focus(window, cx);
                    cx.notify();
                }))
                .child(
                    v_flex()
                        .id("bp-perf-scope-dialog")
                        .w(rems(34.0))
                        .max_h(rems(28.0))
                        .p_5()
                        .gap_3()
                        .rounded(rems(1.0))
                        .bg(c.popover)
                        .border_1()
                        .border_color(c.primary.opacity(0.45))
                        .shadow_2xl()
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(
                            h_flex()
                                .w_full()
                                .justify_between()
                                .items_center()
                                .gap_3()
                                .child(
                                    div()
                                        .text_lg()
                                        .font_bold()
                                        .child(t("bigpicture.perf.scope_pick_title")),
                                )
                                .when(steam_count > 0, |d| {
                                    d.child(
                                        h_flex()
                                            .gap_1p5()
                                            .items_center()
                                            .child(glyph(GamepadInput::PrevPage, kind, c, cx))
                                            .child(filter_pill(
                                                "bp-perf-scope-all",
                                                all_label,
                                                ScopePickerFilter::All,
                                                picker.filter == ScopePickerFilter::All,
                                            ))
                                            .child(filter_pill(
                                                "bp-perf-scope-steam",
                                                steam_label,
                                                ScopePickerFilter::Steam,
                                                picker.filter == ScopePickerFilter::Steam,
                                            ))
                                            .child(glyph(GamepadInput::NextPage, kind, c, cx)),
                                    )
                                }),
                        )
                        .child(list),
                )
                .into_any_element(),
        )
    }
}
