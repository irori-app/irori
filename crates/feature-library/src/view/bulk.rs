//! Bulk actions on the games picked in selection mode (install, uninstall,
//! remove from the library, add to Steam, categories, play status, details,
//! favourite and hide), from a bar
//! floating over the library. Edits of library data say what they did in a
//! notification with an Undo that puts every game back as it was.

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, Modifiers, ParentElement as _,
    SharedString, Styled as _, Window, div, rems,
};
use irori_core::settings::LibraryLayout;
use irori_core::{GameId, GameInfo, RemoveArgs, StatusKind};
use irori_services::smart_categories::matches_rules_only;
use irori_services::{CategoryRef, PlayStatus, UserDataService};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use super::LibraryView;
use crate::commands::GameState;
use crate::dialogs::collection::open_collection_dialog_with_games;
use crate::layouts::{self, Click};

/// Titles listed in the uninstall confirmation before "and N more".
pub(super) const LISTED: usize = 8;

/// Summary of one hybrid/smart collection for the bulk bar's Collections menu.
#[derive(Clone)]
struct BulkCollection {
    id: String,
    name: String,
    icon: Option<String>,
    inside: usize,
}

/// What the bulk bar offers for the picked games.
#[derive(Clone, Default)]
pub(super) struct BulkSummary {
    count: usize,
    installable: Rc<Vec<Arc<GameInfo>>>,
    removable: Rc<Vec<Arc<GameInfo>>>,
    /// What "Remove from library" would do with the picks.
    to_remove: Rc<super::remove::RemovalPlan>,
    for_steam: Rc<Vec<Arc<GameInfo>>>,
    ids: Rc<Vec<GameId>>,
    all_favourite: bool,
    all_hidden: bool,
    /// How many of the picked games lack at least one managed artwork slot.
    missing_art_count: usize,
    /// Each hybrid/smart collection and how many of the picked games are in it.
    collections: Rc<Vec<BulkCollection>>,
    /// Each manual category, and how many of the picked games are in it.
    categories: Rc<Vec<(String, usize)>>,
}

/// How many of the picked games a category holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Membership {
    None,
    /// Some of them: this many.
    Some(usize),
    All,
}

impl Membership {
    pub(crate) fn of(inside: usize, picked: usize) -> Self {
        match inside {
            0 => Membership::None,
            n if n >= picked => Membership::All,
            n => Membership::Some(n),
        }
    }

    /// Picking the category's row adds every picked game to it unless all
    /// are in already, which takes them out.
    pub(crate) fn adds(self) -> bool {
        self != Membership::All
    }
}

/// A category's row in the bulk Categories menu: its name, with "3 of 7"
/// when only some of the `picked` games are in it.
pub(crate) fn category_row_label(
    name: &str,
    membership: Membership,
    picked: usize,
) -> SharedString {
    match membership {
        Membership::Some(n) => t_args(
            "library.bulk.category_some",
            &[
                ("name", name),
                ("count", &n.to_string()),
                ("total", &picked.to_string()),
            ],
        ),
        _ => name.to_owned().into(),
    }
}

/// What a [`BulkSummary`] depends on: the picks, the shown list and the
/// library data by identity, and the few games that are busy right now.
#[derive(PartialEq)]
struct BulkKey {
    picks: u64,
    games: usize,
    user: usize,
    categories_index: usize,
    statuses: Vec<(GameId, StatusKind)>,
    launching: Vec<GameId>,
}

/// The last [`BulkSummary`], so drawing the bar with thousands of games
/// picked doesn't go through them on every frame.
#[derive(Default)]
pub(super) struct BulkCache {
    key: Option<BulkKey>,
    summary: Rc<BulkSummary>,
    computes: usize,
}

impl LibraryView {
    /// A click on a game: Shift extends the selection, Ctrl (or any click in
    /// selection mode) picks it. Otherwise the list opens its page; the grid
    /// and Focus select it (the grid opens its drawer, unless
    /// `libraryOpenDetailsOnSelect` is off) and open the page on a double
    /// click.
    pub(super) fn click_game(
        &mut self,
        id: &GameId,
        modifiers: Modifiers,
        count: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focused = Some(id.clone());
        self.focused_ix = self.games.position(id);
        let click = layouts::click(
            self.layout,
            count,
            modifiers.shift,
            modifiers.secondary(),
            self.selection.is_active(),
        );
        match click {
            Click::Extend => self.selection.extend_to(id, &self.frame.games),
            Click::Pick => self.selection.toggle(id),
            Click::Open => {
                irori_ui::navigate(irori_ui::Route::Game(id.clone()), cx);
                return;
            }
            Click::Select => {
                // Arrow keys go on from the clicked game.
                self.grid_focus.focus(window, cx);
                match self.layout {
                    LibraryLayout::Grid if self.ui_prefs.library_open_details_on_select => {
                        self.open_drawer(window, cx)
                    }
                    // An open drawer follows the click; a closed one stays
                    // closed until `I`, Enter or a double click.
                    _ => self.show_focused(false, window, cx),
                }
            }
        }
        cx.notify();
    }

    /// Shift+Space (Ctrl+Space): pick or unpick the focused game, starting
    /// selection mode, as a Ctrl-click does.
    pub(super) fn pick_focused(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.grid_focus.is_focused(window) {
            cx.propagate();
            return;
        }
        if let Some(id) = self.focused_in_view() {
            self.selection.toggle(&id);
            cx.notify();
        }
    }

    /// The toolbar's "Select" / "Done".
    pub(super) fn toggle_selection_mode(&mut self, cx: &mut Context<Self>) {
        if self.selection.is_active() {
            self.selection.end();
        } else {
            self.selection.start();
        }
        cx.notify();
    }

    pub(super) fn select_all(&mut self, cx: &mut Context<Self>) {
        self.selection.select_all(&self.frame.games);
        cx.notify();
    }

    pub(super) fn clear_selection(&mut self, cx: &mut Context<Self>) {
        self.selection.clear();
        cx.notify();
    }

    /// "Combine with other copies…" on `id`: selection mode with it picked,
    /// so the user picks its other copies and combines them from the bar.
    pub(super) fn start_combining(&mut self, id: &GameId, cx: &mut Context<Self>) {
        self.selection.end();
        self.selection.toggle(id);
        cx.notify();
    }

    /// Make the picked games one entry, and leave selection mode.
    fn combine_picked(&mut self, ids: Vec<GameId>, window: &mut Window, cx: &mut Context<Self>) {
        let count = ids.len();
        irori_ui::copies::combine(ids, cx);
        self.selection.end();
        window.push_notification(
            Notification::success(t_args(
                "library.bulk.done.combined",
                &[("count", &count.to_string())],
            )),
            cx,
        );
        cx.notify();
    }

    /// Escape: leave selection mode, else close the drawer.
    pub(super) fn end_selection(&mut self, cx: &mut Context<Self>) {
        if self.selection.is_active() {
            self.selection.end();
            cx.notify();
        } else if !self.close_drawer(cx) {
            cx.propagate();
        }
    }

    fn picked(&self) -> Vec<Arc<GameInfo>> {
        self.selection.games(&self.frame.games)
    }

    /// What the bulk bar offers, worked out again only when the picks, the
    /// shown games, the library data or a game's state changed.
    fn bulk_summary(&mut self, cx: &App) -> Rc<BulkSummary> {
        let (user, cat_index) = {
            let lib = models(cx).library.read(cx);
            (lib.user.clone(), lib.categories.clone())
        };
        let mut statuses: Vec<_> = models(cx)
            .statuses
            .read(cx)
            .all()
            .map(|s| (s.id.clone(), s.kind))
            .collect();
        irori_core::util::sort_by_key(&mut statuses, |(id, _)| id.key());
        let mut launching: Vec<_> = self.launching.iter().cloned().collect();
        irori_core::util::sort_by_key(&mut launching, GameId::key);
        let key = BulkKey {
            picks: self.selection.revision(),
            games: Arc::as_ptr(&self.frame.games) as *const () as usize,
            user: Arc::as_ptr(&user) as usize,
            categories_index: Arc::as_ptr(&cat_index) as usize,
            statuses,
            launching,
        };
        if self.bulk.key.as_ref() == Some(&key) {
            return self.bulk.summary.clone();
        }
        let picked = self.picked();
        let states: Vec<_> = picked
            .iter()
            .map(|g| self.state_for(g, false, cx))
            .collect();
        let pick = |keep: &dyn Fn(&Arc<GameInfo>, &GameState) -> bool| {
            Rc::new(
                picked
                    .iter()
                    .zip(&states)
                    .filter(|(g, s)| keep(g, s))
                    .map(|(g, _)| g.clone())
                    .collect::<Vec<_>>(),
            )
        };
        let installable = pick(&|g, s| {
            !s.installed
                && s.installable
                && !s.is_queued()
                && !s.is_busy()
                && !s.browser
                && g.third_party_managed_app.is_none()
        });
        let removable = pick(&|_, s| s.installed && !s.external && !s.is_playing() && !s.is_busy());
        let to_remove = {
            let busy: std::collections::HashSet<GameId> = picked
                .iter()
                .zip(&states)
                .filter(|(_, s)| s.is_playing() || s.is_busy())
                .map(|(g, _)| g.id())
                .collect();
            Rc::new(super::remove::plan_removal(&picked, |id| busy.contains(id)))
        };
        let for_steam = pick(&|_, s| !s.browser && !s.external && (s.installed || s.installable));
        let ids: Vec<GameId> = picked.iter().map(|g| g.id()).collect();
        let keys: Vec<String> = ids.iter().map(GameId::key).collect();
        let all_favourite = !keys.is_empty() && keys.iter().all(|k| user.favourites.contains(k));
        let all_hidden = !keys.is_empty() && keys.iter().all(|k| user.hidden.contains(k));
        let missing_art_count = picked
            .iter()
            .zip(&keys)
            .filter(|(g, k)| irori_services::has_missing_artwork(g, user.overrides.get(k.as_str())))
            .count();
        let collections = user
            .categories_in_order()
            .into_iter()
            .filter_map(|(cat_ref, name)| {
                let CategoryRef::Smart(sid) = &cat_ref else {
                    return None;
                };
                let cat = user.smart_categories.get(sid)?;
                if cat.is_unreadable() {
                    return None;
                }
                let inside = ids
                    .iter()
                    .filter(|id| irori_ui::categories::contains(&cat_ref, id, &user, &cat_index))
                    .count();
                Some(BulkCollection {
                    id: sid.clone(),
                    name,
                    icon: cat.look.icon.clone(),
                    inside,
                })
            })
            .collect();
        let categories = user
            .categories
            .iter()
            .map(|(name, games)| {
                (
                    name.clone(),
                    keys.iter().filter(|k| games.contains(*k)).count(),
                )
            })
            .collect();
        self.bulk.summary = Rc::new(BulkSummary {
            count: picked.len(),
            installable,
            removable,
            to_remove,
            for_steam,
            ids: Rc::new(ids),
            all_favourite,
            all_hidden,
            missing_art_count,
            collections: Rc::new(collections),
            categories: Rc::new(categories),
        });
        self.bulk.key = Some(key);
        self.bulk.computes += 1;
        self.bulk.summary.clone()
    }

    /// How many times the bulk bar's offers were worked out.
    #[cfg(test)]
    pub(crate) fn bulk_computes(&self) -> usize {
        self.bulk.computes
    }

    /// Queue every picked game that can be installed, with default options.
    fn install_picked(
        &mut self,
        games: Vec<Arc<GameInfo>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            let mut failed = Vec::new();
            let mut queued = 0usize;
            for g in games {
                match b.install_with_defaults(&g.id()).await {
                    Ok(()) => queued += 1,
                    Err(e) => failed.push((g.title.clone(), format!("{e:#}"))),
                }
            }
            Ok((queued, failed))
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok((queued, failed)) = task.await else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                if queued > 0 {
                    window.push_notification(
                        Notification::success(t_args(
                            "library.bulk.install_queued",
                            &[("count", &queued.to_string())],
                        )),
                        cx,
                    );
                }
                for (title, error) in failed {
                    notify_failed_one(&title, error, "library.bulk.install_failed", window, cx);
                }
                this.selection.end();
                cx.notify();
            });
        })
        .detach();
    }

    /// Add every picked game to Steam in one pass, installed or not.
    fn add_picked_to_steam(
        &mut self,
        games: Vec<Arc<GameInfo>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let app = backend(cx).settings.app();
        let task = irori_ui::run(cx, async move {
            irori_extras::shortcuts::add_to_steam(&games, &app)
                .await
                .map(|r| {
                    if r.queued > 0 {
                        ("library.bulk.steam_queued", r.queued)
                    } else {
                        ("library.bulk.steam_added", r.added)
                    }
                })
        });
        self.finish_steam_bulk(task, "library.bulk.steam_failed", window, cx);
    }

    /// Ask, then remove Irori's Steam shortcuts of every picked game in one
    /// pass (other programs' shortcuts stay).
    fn confirm_remove_from_steam(
        &mut self,
        games: Vec<Arc<GameInfo>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let heading = count_title(
            "library.bulk.steam_remove_title_one",
            "library.bulk.steam_remove_title_other",
            &games,
        );
        let view = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (games, view) = (games.clone(), view.clone());
            alert
                .title(heading.clone())
                .description(t("library.bulk.steam_remove_description"))
                .show_cancel(true)
                .cancel_text(t("library.bulk.cancel"))
                .ok_text(t("library.bulk.steam_remove_confirm"))
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    let (games, view) = (games.clone(), view.clone());
                    // The dialog is still open here; act once it has closed.
                    window.defer(cx, move |window, cx| {
                        let _ = view.update(cx, |this, cx| {
                            this.remove_picked_from_steam(games, window, cx)
                        });
                    });
                    true
                })
        });
    }

    fn remove_picked_from_steam(
        &mut self,
        games: Vec<Arc<GameInfo>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let app = backend(cx).settings.app();
        let ids: std::collections::HashSet<_> = games.iter().map(|g| g.id()).collect();
        let task = irori_ui::run(cx, async move {
            irori_extras::shortcuts::remove_from_steam(Some(&ids), &app)
                .await
                .map(|r| {
                    if r.queued > 0 {
                        ("library.bulk.steam_remove_queued", r.queued)
                    } else {
                        ("library.bulk.steam_removed", r.removed)
                    }
                })
        });
        self.finish_steam_bulk(task, "library.bulk.steam_remove_failed", window, cx);
    }

    fn finish_steam_bulk(
        &mut self,
        task: irori_ui::BackendTask<anyhow::Result<(&'static str, usize)>>,
        failed_key: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok((key, count)) => window.push_notification(
                        Notification::success(t_args(key, &[("count", &count.to_string())])),
                        cx,
                    ),
                    Err(e) => irori_ui::toast::notify_error(t(failed_key), &e, window, cx),
                }
                this.selection.end();
                cx.notify();
            });
        })
        .detach();
    }

    /// Ask, then uninstall every picked installed game one after another.
    fn confirm_uninstall(
        &mut self,
        games: Vec<Arc<GameInfo>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let heading = count_title(
            "library.bulk.uninstall_title_one",
            "library.bulk.uninstall_title_other",
            &games,
        );
        let view = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, cx| {
            let (games, view) = (games.clone(), view.clone());
            dialog.title(heading.clone()).child(
                v_flex()
                    .gap_4()
                    .child(
                        div()
                            .text_sm()
                            .child(t("library.bulk.uninstall_description")),
                    )
                    .child(listed_games_block(&games, cx))
                    .child(
                        DialogFooter::new()
                            .child(
                                Button::new("bulk-uninstall-cancel")
                                    .ghost()
                                    .label(t("library.bulk.cancel"))
                                    .on_click(|_, window, cx| window.close_dialog(cx)),
                            )
                            .child(
                                Button::new("bulk-uninstall-confirm")
                                    .danger()
                                    .label(t("library.bulk.uninstall_confirm"))
                                    .on_click(move |_, window, cx| {
                                        window.close_dialog(cx);
                                        let games = games.clone();
                                        let _ = view.update(cx, |this, cx| {
                                            this.selection.end();
                                            cx.notify();
                                        });
                                        uninstall_all(games, window, cx);
                                    }),
                            ),
                    ),
            )
        });
    }
}

mod bar;

/// Truncated list of up to [`LISTED`] game titles, followed by "and N more".
pub(super) fn listed_games_block(games: &[Arc<GameInfo>], cx: &App) -> AnyElement {
    let more = (games.len() > LISTED).then(|| {
        t_args(
            "library.bulk.and_more",
            &[("count", &(games.len() - LISTED).to_string())],
        )
        .to_string()
    });
    v_flex()
        .gap_1()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .children(
            games
                .iter()
                .take(LISTED)
                .map(|g| g.title.clone())
                .chain(more)
                .map(|l| div().truncate().child(l)),
        )
        .into_any_element()
}

pub(super) fn notify_failed_one(
    title: &str,
    error: String,
    key: &str,
    window: &mut Window,
    cx: &mut App,
) {
    window.push_notification(
        Notification::error(error).title(t_args(key, &[("title", title)])),
        cx,
    );
}

/// Heading for a bulk confirmation: singular with `{title}`, else plural with `{count}`.
pub(super) fn count_title(one: &str, other: &str, games: &[Arc<GameInfo>]) -> SharedString {
    if games.len() == 1 {
        t_args(one, &[("title", &games[0].title)])
    } else {
        t_args(other, &[("count", &games.len().to_string())])
    }
}

/// The `_one` or `_other` key of `keys` for `count`, with `count` and
/// `args` filled in.
pub(super) fn counted(keys: (&str, &str), count: usize, args: &[(&str, &str)]) -> SharedString {
    let count_text = count.to_string();
    let mut all: Vec<(&str, &str)> = vec![("count", &count_text)];
    all.extend_from_slice(args);
    t_args(if count == 1 { keys.0 } else { keys.1 }, &all)
}

/// Push a notification with an Undo action that restores `before`.
pub(crate) fn push_undo_notification(
    button_id: &'static str,
    note: Notification,
    before: irori_services::BulkSnapshot,
    window: &mut Window,
    cx: &mut App,
) {
    window.push_notification(
        note.action(move |_, _, cx| {
            let note = cx.entity().downgrade();
            let before = before.clone();
            Button::new(button_id)
                .label(t("library.bulk.undo"))
                .small()
                .on_click(move |_, window, cx| {
                    let (b, before) = (backend(cx), before.clone());
                    irori_ui::state::run_infallible(cx, async move {
                        b.userdata.restore(&before);
                    })
                    .detach();
                    let _ = note.update(cx, |n, cx| n.dismiss(window, cx));
                })
        })
        .autohide(true),
        cx,
    );
}

/// Set (or clear) the play status of the picked games, with an undo.
fn set_statuses(
    ids: Vec<GameId>,
    status: Option<PlayStatus>,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) {
    let message = match status {
        Some(status) => counted(
            (
                "library.bulk.done.status_one",
                "library.bulk.done.status_other",
            ),
            ids.len(),
            &[("status", &irori_ui::play_status::label(status))],
        ),
        None => counted(
            (
                "library.bulk.done.status_cleared_one",
                "library.bulk.done.status_cleared_other",
            ),
            ids.len(),
            &[],
        ),
    };
    edit_with_undo(
        ids,
        message,
        move |u, ids| u.set_play_status_many(ids, status),
        window,
        cx,
    );
}

/// Apply a bulk edit of library data off the UI thread and say so in a
/// notification whose Undo restores every game's previous favourite,
/// hidden, category and play-status values.
fn edit_with_undo(
    ids: Vec<GameId>,
    message: SharedString,
    edit: impl FnOnce(&UserDataService, &[GameId]) + Send + 'static,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) {
    let b = backend(cx);
    let before = b.userdata.capture(&ids);
    irori_ui::state::run_infallible(cx, async move { edit(&b.userdata, &ids) }).detach();
    push_undo_notification(
        "bulk-undo",
        Notification::success(message),
        before,
        window,
        cx,
    );
}

/// Uninstall `games` one after another, reporting each failure.
fn uninstall_all(games: Vec<Arc<GameInfo>>, window: &mut Window, cx: &mut gpui_kit::App) {
    let b = backend(cx);
    let args = RemoveArgs {
        remove_prefix: false,
        delete_files: true,
        remove_settings: false,
        remove_user_data: false,
    };
    let task = irori_ui::run(cx, async move {
        let mut failed = Vec::new();
        for g in games {
            if let Err(e) = b.uninstall(&g.id(), args).await {
                failed.push((g.title.clone(), format!("{e:#}")));
            }
        }
        Ok(failed)
    });
    window
        .spawn(cx, async move |cx| {
            let Ok(failed) = task.await else { return };
            let _ = cx.update(|window, cx| {
                for (title, error) in failed {
                    notify_failed_one(&title, error, "library.bulk.uninstall_failed", window, cx);
                }
            });
        })
        .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn categories_say_how_many_of_the_picks_they_hold() {
        crate::i18n::register();
        assert_eq!(Membership::of(0, 7), Membership::None);
        assert_eq!(Membership::of(3, 7), Membership::Some(3));
        assert_eq!(Membership::of(7, 7), Membership::All);
        assert_eq!(
            category_row_label("Unplayed", Membership::of(3, 7), 7),
            "Unplayed (3 of 7)"
        );
        assert_eq!(
            category_row_label("Unplayed", Membership::All, 7),
            "Unplayed"
        );
        assert_eq!(
            category_row_label("Unplayed", Membership::None, 7),
            "Unplayed"
        );
        // Some or none in: picking adds every game; all in: takes them out.
        assert!(Membership::Some(3).adds() && Membership::None.adds());
        assert!(!Membership::All.adds());
    }
}
