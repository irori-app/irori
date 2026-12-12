//! Multi-game preset application dialog for [`super::LaunchPresetsPanel`].

use std::collections::HashSet;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _, h_flex, v_flex,
    v_virtual_list,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, Focusable as _,
    InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Render, Size, Styled as _,
    Subscription, Window, div, px, rems, size,
};
use irori_core::{GameId, LaunchPreset};
use irori_ui::backend;
use irori_ui::components::runner_icon;
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::surface_inset;

use super::{preset_description, preset_name};
use crate::widgets::{CAPSULE_RADIUS, capsule_input_shell, muted};

/// Height of one game row in the apply dialog, in rems.
const ROW_REMS: f32 = 2.5;
/// Rows visible before the list scrolls.
const VISIBLE_ROWS: usize = 9;

/// Installed games whose title contains `query` (case-insensitive), in
/// library order.
pub(crate) fn filter_games(games: &[(GameId, String)], query: &str) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    games
        .iter()
        .enumerate()
        .filter(|(_, (_, title))| query.is_empty() || title.to_lowercase().contains(&query))
        .map(|(ix, _)| ix)
        .collect()
}

/// Open the dialog that applies `preset` to the games the user picks.
pub(crate) fn open_apply_dialog(preset: LaunchPreset, window: &mut Window, cx: &mut App) {
    let title = t_args(
        "settings.presets.dialog.title",
        &[("preset", &preset_name(&preset))],
    );
    let view = cx.new(|cx| ApplyPresetDialog::new(preset, window, cx));
    let search = view.read(cx).search.clone();
    let focus = std::cell::Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        if focus.replace(false) {
            search.focus_handle(cx).focus(window, cx);
        }
        dialog
            .title(title.clone())
            .w(window.rem_size() * 34.)
            .child(view.clone())
    });
}

struct ApplyPresetDialog {
    preset: LaunchPreset,
    /// Installed games in library order.
    games: Vec<(GameId, String)>,
    /// Indices into `games` matching the search.
    shown: Vec<usize>,
    selected: HashSet<GameId>,
    search: Entity<InputState>,
    sizes: Rc<Vec<Size<Pixels>>>,
    sized_for: (usize, Pixels),
    applying: bool,
    _subscriptions: Vec<Subscription>,
}

impl ApplyPresetDialog {
    fn new(preset: LaunchPreset, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let games = installed_games(&backend(cx).library());
        let search = cx
            .new(|cx| InputState::new(window, cx).placeholder(t("settings.presets.dialog.search")));
        let subscription = cx.subscribe_in(
            &search,
            window,
            |this: &mut Self, state, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.shown = filter_games(&this.games, &state.read(cx).value());
                    cx.notify();
                }
            },
        );
        Self {
            shown: filter_games(&games, ""),
            games,
            preset,
            selected: HashSet::new(),
            search,
            sizes: Rc::new(Vec::new()),
            sized_for: (usize::MAX, px(0.)),
            applying: false,
            _subscriptions: vec![subscription],
        }
    }

    fn apply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids: Vec<GameId> = self
            .games
            .iter()
            .filter(|(id, _)| self.selected.contains(id))
            .map(|(id, _)| id.clone())
            .collect();
        if ids.is_empty() {
            return;
        }
        self.applying = true;
        cx.notify();
        let b = backend(cx);
        let preset = self.preset.clone();
        let count = ids.len();
        // Reads each game's settings file, so it runs off the UI thread.
        let task = irori_ui::run(cx, async move {
            let worker = b.clone();
            b.spawn_blocking(move || worker.settings.apply_launch_preset(&preset, &ids))
                .await
                .map_err(anyhow::Error::from)
        });
        let name = preset_name(&self.preset);
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.applying = false;
                match result {
                    Ok(()) => {
                        window.close_dialog(cx);
                        window.push_notification(
                            Notification::success(t_args(
                                if count == 1 {
                                    "settings.presets.applied_games_one"
                                } else {
                                    "settings.presets.applied_games_other"
                                },
                                &[("preset", &name), ("count", &count.to_string())],
                            )),
                            cx,
                        );
                    }
                    Err(e) => {
                        window.push_notification(
                            Notification::error(format!("{e:#}"))
                                .title(t("settings.presets.apply_failed")),
                            cx,
                        );
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn render_rows(&self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let muted_fg = cx.theme().muted_foreground;
        range
            .filter_map(|row| {
                let ix = *self.shown.get(row)?;
                let (id, title) = self.games.get(ix)?;
                let checked = self.selected.contains(id);
                let runner = id.runner;
                let id = id.clone();
                Some(
                    h_flex()
                        .w_full()
                        .h(rems(ROW_REMS))
                        .px_3()
                        .gap_2()
                        .items_center()
                        .child(
                            runner_icon(runner, IconName::Gamepad2)
                                .small()
                                .flex_shrink_0()
                                .text_color(muted_fg),
                        )
                        .child(
                            div().flex_1().min_w_0().child(
                                Checkbox::new(ElementId::Name(format!("preset-game-{ix}").into()))
                                    .checked(checked)
                                    .label(title.clone())
                                    .on_click(cx.listener(move |this, on: &bool, _, cx| {
                                        if *on {
                                            this.selected.insert(id.clone());
                                        } else {
                                            this.selected.remove(&id);
                                        }
                                        cx.notify();
                                    })),
                            ),
                        )
                        .into_any_element(),
                )
            })
            .collect()
    }
}

impl Render for ApplyPresetDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted_fg = cx.theme().muted_foreground;
        let row_h = window.rem_size() * ROW_REMS;
        let count = self.shown.len();
        if self.sized_for != (count, row_h) {
            self.sizes = Rc::new(vec![size(px(0.), row_h); count]);
            self.sized_for = (count, row_h);
        }
        let selected = self.selected.len();
        let all_shown = count > 0
            && self
                .shown
                .iter()
                .all(|ix| self.selected.contains(&self.games[*ix].0));
        let list: AnyElement = if self.games.is_empty() {
            muted(t("settings.presets.dialog.no_games"), cx).into_any_element()
        } else if count == 0 {
            let query = self.search.read(cx).value();
            muted(
                t_args(
                    "settings.presets.dialog.no_match",
                    &[("query", query.trim())],
                ),
                cx,
            )
            .into_any_element()
        } else {
            surface_inset(cx)
                .id("preset-games")
                .w_full()
                .h(rems(ROW_REMS * count.min(VISIBLE_ROWS) as f32))
                .overflow_hidden()
                .child(
                    v_virtual_list(
                        cx.entity(),
                        "preset-game-rows",
                        self.sizes.clone(),
                        |this, range, _, cx| this.render_rows(range, cx),
                    )
                    .size_full(),
                )
                .into_any_element()
        };
        v_flex()
            .w_full()
            .gap_3()
            .child(
                div()
                    .text_sm()
                    .text_color(muted_fg)
                    .child(preset_description(&self.preset)),
            )
            .child(
                capsule_input_shell(cx)
                    .w_full()
                    .child(Input::new(&self.search).appearance(false)),
            )
            .when(count > 0, |col| {
                col.child(
                    Checkbox::new("preset-games-all")
                        .checked(all_shown)
                        .label(t("settings.presets.dialog.select_shown"))
                        .on_click(cx.listener(|this, on: &bool, _, cx| {
                            for ix in this.shown.clone() {
                                let id = this.games[ix].0.clone();
                                if *on {
                                    this.selected.insert(id);
                                } else {
                                    this.selected.remove(&id);
                                }
                            }
                            cx.notify();
                        })),
                )
            })
            .child(list)
            .child(muted(t("settings.presets.dialog.help"), cx).text_xs())
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        Button::new("preset-dialog-cancel")
                            .ghost()
                            .small()
                            .rounded(CAPSULE_RADIUS)
                            .label(t("settings.common.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("preset-dialog-apply")
                            .primary()
                            .small()
                            .rounded(CAPSULE_RADIUS)
                            .label(if selected == 1 {
                                t("settings.presets.dialog.apply_one")
                            } else {
                                t_args(
                                    "settings.presets.dialog.apply_other",
                                    &[("count", &selected.to_string())],
                                )
                            })
                            .loading(self.applying)
                            .disabled(selected == 0 || self.applying)
                            .on_click(cx.listener(|this, _, window, cx| this.apply(window, cx))),
                    ),
            )
    }
}

/// Installed games a preset can apply to, each installed copy of an entry
/// on its own: settings belong to a copy, not to the entry.
pub(crate) fn installed_games(library: &irori_services::LibrarySnapshot) -> Vec<(GameId, String)> {
    library
        .all_games()
        .filter(|g| g.is_installed)
        .map(|g| (g.id(), g.title.clone()))
        .collect()
}
