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
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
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
        statuses.sort_by_key(|(id, _)| id.key());
        let mut launching: Vec<_> = self.launching.iter().cloned().collect();
        launching.sort_by_key(GameId::key);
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
                    window.push_notification(
                        Notification::error(error)
                            .title(t_args("library.bulk.install_failed", &[("title", &title)])),
                        cx,
                    );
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
            irori_extras::shortcuts::add_to_steam(&games, &app).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(report) => {
                        let (key, count) = if report.queued > 0 {
                            ("library.bulk.steam_queued", report.queued)
                        } else {
                            ("library.bulk.steam_added", report.added)
                        };
                        window.push_notification(
                            Notification::success(t_args(key, &[("count", &count.to_string())])),
                            cx,
                        )
                    }
                    Err(e) => crate::notify_error(t("library.bulk.steam_failed"), &e, window, cx),
                }
                this.selection.end();
                cx.notify();
            });
        })
        .detach();
    }

    /// Ask, then remove Irori's Steam shortcuts of every picked game in one
    /// pass (other programs' shortcuts stay).
    fn confirm_remove_from_steam(
        &mut self,
        games: Vec<Arc<GameInfo>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let count = games.len();
        let heading = if count == 1 {
            t_args(
                "library.bulk.steam_remove_title_one",
                &[("title", &games[0].title)],
            )
        } else {
            t_args(
                "library.bulk.steam_remove_title_other",
                &[("count", &count.to_string())],
            )
        };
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
                    let games = games.clone();
                    // The dialog is still open here; act once it has closed.
                    let view = view.clone();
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
            irori_extras::shortcuts::remove_from_steam(Some(&ids), &app).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(report) => {
                        let (key, count) = if report.queued > 0 {
                            ("library.bulk.steam_remove_queued", report.queued)
                        } else {
                            ("library.bulk.steam_removed", report.removed)
                        };
                        window.push_notification(
                            Notification::success(t_args(key, &[("count", &count.to_string())])),
                            cx,
                        )
                    }
                    Err(e) => {
                        crate::notify_error(t("library.bulk.steam_remove_failed"), &e, window, cx)
                    }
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
        let count = games.len();
        let heading = if count == 1 {
            t_args(
                "library.bulk.uninstall_title_one",
                &[("title", &games[0].title)],
            )
        } else {
            t_args(
                "library.bulk.uninstall_title_other",
                &[("count", &count.to_string())],
            )
        };
        let mut lines: Vec<String> = games.iter().take(LISTED).map(|g| g.title.clone()).collect();
        if count > LISTED {
            lines.push(
                t_args(
                    "library.bulk.and_more",
                    &[("count", &(count - LISTED).to_string())],
                )
                .to_string(),
            );
        }
        let view = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, cx| {
            let muted = cx.theme().muted_foreground;
            let (games, view) = (games.clone(), view.clone());
            dialog.title(heading.clone()).child(
                v_flex()
                    .gap_4()
                    .child(
                        div()
                            .text_sm()
                            .child(t("library.bulk.uninstall_description")),
                    )
                    .child(
                        v_flex()
                            .gap_1()
                            .text_sm()
                            .text_color(muted)
                            .children(lines.iter().map(|l| div().truncate().child(l.clone()))),
                    )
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

    /// The bar over the library while selection mode is on.
    pub(super) fn render_bulk_bar(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.selection.is_active() {
            return None;
        }
        let summary = self.bulk_summary(cx);
        let BulkSummary {
            count,
            installable,
            removable,
            to_remove,
            for_steam,
            ids,
            all_favourite,
            all_hidden,
            collections,
            categories,
        } = (*summary).clone();
        let details = self.details_button(ids.clone(), cx);
        let theme = cx.theme();
        let status: SharedString = match count {
            0 => t("library.bulk.none"),
            1 => t("library.bulk.count_one"),
            n => t_args("library.bulk.count_other", &[("count", &n.to_string())]),
        };
        let nothing = count == 0;

        let install = (!installable.is_empty()).then(|| {
            let games = installable.clone();
            Button::new("bulk-install")
                .small()
                .primary()
                .rounded_full()
                .icon(IconName::Download)
                .label(t_args(
                    "library.bulk.install",
                    &[("count", &installable.len().to_string())],
                ))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.install_picked(games.to_vec(), window, cx)
                }))
        });
        let uninstall = (!removable.is_empty()).then(|| {
            let games = removable.clone();
            Button::new("bulk-uninstall")
                .small()
                .outline()
                .rounded_full()
                .icon(IconName::Trash)
                .label(t_args(
                    "library.bulk.uninstall",
                    &[("count", &removable.len().to_string())],
                ))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.confirm_uninstall(games.to_vec(), window, cx)
                }))
        });
        // Into another library folder (`iroriLibraryFolders`), when there is
        // one besides the default.
        let folders: Vec<_> = irori_ui::library_folders::all(cx)
            .into_iter()
            .filter(|f| !f.path.trim().is_empty())
            .collect();
        let move_to = (folders.len() > 1 && !removable.is_empty()).then(|| {
            let games = removable.clone();
            Button::new("bulk-move")
                .small()
                .outline()
                .rounded_full()
                .icon(IconName::FolderInput)
                .label(t("library.bulk.move"))
                .tooltip(t("library.bulk.move_tooltip"))
                .dropdown_menu(move |mut menu, _, _| {
                    for folder in &folders {
                        let (games, folder) = (games.clone(), folder.clone());
                        menu = menu.item(
                            PopupMenuItem::new(irori_ui::library_folders::label(&folder)).on_click(
                                move |_, window, cx| {
                                    let ids =
                                        irori_ui::library_folders::movable(&games, &folder, cx);
                                    irori_ui::library_folders::confirm_move(
                                        ids,
                                        folder.clone(),
                                        window,
                                        cx,
                                    );
                                },
                            ),
                        );
                    }
                    menu
                })
        });
        let remove = (!to_remove.remove.is_empty()).then(|| {
            let plan = to_remove.clone();
            Button::new("bulk-remove")
                .small()
                .outline()
                .rounded_full()
                .icon(IconName::ListX)
                .label(t_args(
                    "library.bulk.remove",
                    &[("count", &to_remove.remove.len().to_string())],
                ))
                .tooltip(t("library.bulk.remove_tooltip"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.confirm_remove((*plan).clone(), window, cx)
                }))
        });
        let steam = (!for_steam.is_empty()).then(|| {
            let games = for_steam.clone();
            Button::new("bulk-steam")
                .small()
                .outline()
                .rounded_full()
                .icon(IconName::Gamepad2)
                .label(t_args(
                    "library.bulk.add_to_steam",
                    &[("count", &for_steam.len().to_string())],
                ))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.add_picked_to_steam(games.to_vec(), window, cx)
                }))
        });
        let steam_remove = (!for_steam.is_empty()).then(|| {
            let games = for_steam.clone();
            Button::new("bulk-steam-remove")
                .debug_selector(|| "bulk-steam-remove".into())
                .small()
                .outline()
                .rounded_full()
                .icon(IconName::CircleMinus)
                .label(t_args(
                    "library.bulk.remove_from_steam",
                    &[("count", &for_steam.len().to_string())],
                ))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.confirm_remove_from_steam(games.to_vec(), window, cx)
                }))
        });
        let combine = (count >= 2).then(|| {
            let ids = ids.clone();
            Button::new("bulk-combine")
                .small()
                .ghost()
                .rounded_full()
                .icon(IconName::Combine)
                .label(t("library.bulk.combine"))
                .tooltip(t("library.bulk.combine_tooltip"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.combine_picked(ids.to_vec(), window, cx)
                }))
        });
        let category_ids = ids.clone();
        let view = cx.entity().downgrade();
        let categories_button = Button::new("bulk-categories")
            .small()
            .outline()
            .rounded_full()
            .icon(IconName::Layers)
            .label(t("library.bulk.collections"))
            .disabled(nothing)
            .dropdown_menu(move |mut menu, _, _| {
                for col in collections.iter() {
                    let membership = Membership::of(col.inside, category_ids.len());
                    let (ids, sid, name, add) = (
                        category_ids.clone(),
                        col.id.clone(),
                        col.name.clone(),
                        membership.adds(),
                    );
                    let mut row = PopupMenuItem::new(category_row_label(
                        &name,
                        membership,
                        category_ids.len(),
                    ))
                    .checked(membership == Membership::All);
                    if let Membership::Some(_) = membership {
                        row = row.icon(IconName::Minus);
                    } else if membership == Membership::None {
                        let glyph = irori_ui::categories::icon_for(
                            &CategoryRef::Smart(sid.clone()),
                            col.icon.as_deref(),
                        );
                        row = row.icon(glyph);
                    }
                    menu = menu.item(row.on_click(move |_, window, cx| {
                        let b = backend(cx);
                        let lib = models(cx).library.read(cx);
                        let inputs = b.category_inputs();
                        let today = chrono::Local::now().date_naive();
                        let rule_flags: std::collections::HashMap<GameId, bool> = lib
                            .user
                            .smart_categories
                            .get(&sid)
                            .map(|cat| {
                                ids.iter()
                                    .map(|gid| {
                                        let m = matches_rules_only(
                                            cat,
                                            &lib.snapshot,
                                            &lib.user,
                                            &inputs,
                                            gid,
                                            today,
                                            &chrono::Local,
                                        );
                                        (gid.clone(), m)
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                        let message = counted(
                            if add {
                                (
                                    "library.bulk.done.categorized_one",
                                    "library.bulk.done.categorized_other",
                                )
                            } else {
                                (
                                    "library.bulk.done.uncategorized_one",
                                    "library.bulk.done.uncategorized_other",
                                )
                            },
                            ids.len(),
                            &[("category", &name)],
                        );
                        let sid = sid.clone();
                        edit_with_undo(
                            ids.to_vec(),
                            message,
                            move |u, ids| {
                                if add {
                                    u.add_to_smart_category_many(&sid, ids, |gid| {
                                        !rule_flags.get(gid).copied().unwrap_or(false)
                                    });
                                } else {
                                    u.remove_from_smart_category_many(&sid, ids, |gid| {
                                        rule_flags.get(gid).copied().unwrap_or(false)
                                    });
                                }
                            },
                            window,
                            cx,
                        )
                    }));
                }
                if !collections.is_empty() {
                    menu = menu.separator();
                }
                let new_keys: Vec<String> = category_ids.iter().map(GameId::key).collect();
                menu = menu.item(
                    PopupMenuItem::new(t("library.collection.new_menu"))
                        .icon(IconName::Plus)
                        .on_click(move |_, window, cx| {
                            open_collection_dialog_with_games(None, new_keys.clone(), window, cx);
                        }),
                );
                if !categories.is_empty() {
                    menu = menu.separator().label(t("library.menu.manual_categories"));
                    for (name, inside) in categories.iter() {
                        let membership = Membership::of(*inside, category_ids.len());
                        let (ids, name, add) =
                            (category_ids.clone(), name.clone(), membership.adds());
                        let mut row = PopupMenuItem::new(category_row_label(
                            &name,
                            membership,
                            category_ids.len(),
                        ))
                        .checked(membership == Membership::All);
                        if let Membership::Some(_) = membership {
                            row = row.icon(IconName::Minus);
                        }
                        menu = menu.item(row.on_click(move |_, window, cx| {
                            let message = counted(
                                if add {
                                    (
                                        "library.bulk.done.categorized_one",
                                        "library.bulk.done.categorized_other",
                                    )
                                } else {
                                    (
                                        "library.bulk.done.uncategorized_one",
                                        "library.bulk.done.uncategorized_other",
                                    )
                                },
                                ids.len(),
                                &[("category", &name)],
                            );
                            let name = name.clone();
                            edit_with_undo(
                                ids.to_vec(),
                                message,
                                move |u, ids| u.set_category_many(ids, &name, add),
                                window,
                                cx,
                            )
                        }));
                    }
                }
                menu = menu.separator();
                let view = view.clone();
                menu.item(
                    PopupMenuItem::new(t("library.bulk.manage_categories"))
                        .icon(IconName::Settings2)
                        .on_click(move |_, window, cx| {
                            let _ = view.update(cx, |_, cx| cx.notify());
                            crate::dialogs::categories::open_categories_dialog(None, window, cx)
                        }),
                )
            });
        let status_ids = ids.clone();
        let status_button = Button::new("bulk-play-status")
            .small()
            .outline()
            .rounded_full()
            .icon(IconName::Flag)
            .label(irori_ui::play_status::title())
            .disabled(nothing)
            .dropdown_menu(move |menu, _, cx| {
                irori_ui::play_status::menu_many_with(menu, status_ids.to_vec(), cx, set_statuses)
            });
        let favourite = {
            let ids = ids.clone();
            Button::new("bulk-favourite")
                .small()
                .ghost()
                .rounded_full()
                .icon(if all_favourite {
                    IconName::StarOff
                } else {
                    IconName::Star
                })
                .label(if all_favourite {
                    t("library.bulk.unfavourite")
                } else {
                    t("library.bulk.favourite")
                })
                .disabled(nothing)
                .on_click(move |_, window, cx| {
                    let on = !all_favourite;
                    let key = if on {
                        (
                            "library.bulk.done.favourited_one",
                            "library.bulk.done.favourited_other",
                        )
                    } else {
                        (
                            "library.bulk.done.unfavourited_one",
                            "library.bulk.done.unfavourited_other",
                        )
                    };
                    let message = counted(key, ids.len(), &[]);
                    edit_with_undo(
                        ids.to_vec(),
                        message,
                        move |u, ids| u.set_favourites(ids, on),
                        window,
                        cx,
                    )
                })
        };
        let hide = Button::new("bulk-hide")
            .small()
            .ghost()
            .rounded_full()
            .icon(if all_hidden {
                IconName::Eye
            } else {
                IconName::EyeOff
            })
            .label(if all_hidden {
                t("library.bulk.unhide")
            } else {
                t("library.bulk.hide")
            })
            .disabled(nothing)
            .on_click(move |_, window, cx| {
                let on = !all_hidden;
                let key = if on {
                    (
                        "library.bulk.done.hidden_one",
                        "library.bulk.done.hidden_other",
                    )
                } else {
                    (
                        "library.bulk.done.unhidden_one",
                        "library.bulk.done.unhidden_other",
                    )
                };
                let message = counted(key, ids.len(), &[]);
                edit_with_undo(
                    ids.to_vec(),
                    message,
                    move |u, ids| u.set_hidden_many(ids, on),
                    window,
                    cx,
                )
            });

        let is_dark = theme.mode.is_dark();
        let glass_bg = theme.popover.opacity(if is_dark { 0.95 } else { 0.98 });
        let glass_border = irori_ui::surface::hairline_strong(cx);
        let specular = if is_dark {
            gpui_kit::white().opacity(0.08)
        } else {
            gpui_kit::white().opacity(0.6)
        };
        let accent = irori_ui::style::legible(
            theme.primary,
            &[theme.popover],
            irori_ui::style::TEXT_CONTRAST,
            cx,
        );
        let count_pill = h_flex()
            .flex_shrink_0()
            .items_center()
            .px_2p5()
            .py_1()
            .rounded_full()
            .bg(theme.primary.opacity(if nothing { 0.08 } else { 0.16 }))
            .border_1()
            .border_color(theme.primary.opacity(if nothing { 0.2 } else { 0.36 }))
            .font_family(theme.mono_font_family.clone())
            .text_xs()
            .font_semibold()
            .text_color(if nothing {
                theme.muted_foreground
            } else {
                accent
            })
            .child(status);

        let has_manage_actions = install.is_some()
            || uninstall.is_some()
            || move_to.is_some()
            || remove.is_some()
            || steam.is_some()
            || steam_remove.is_some();
        let hairline = irori_ui::surface::hairline_color(cx);

        Some(
            div()
                .absolute()
                .bottom_6()
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .px_4()
                .child(
                    h_flex()
                        .id("library-bulk-bar")
                        .relative()
                        .overflow_hidden()
                        .track_focus(self.nav_focus.band(super::gamepad_nav::Band::Bulk))
                        .on_key_down(cx.listener(|this, e, window, cx| {
                            this.on_band_key_down(super::gamepad_nav::Band::Bulk, e, window, cx);
                        }))
                        .items_center()
                        .gap_2p5()
                        .px_3()
                        .py_2()
                        .max_w_full()
                        .rounded(rems(1.05))
                        .bg(glass_bg)
                        .text_color(theme.popover_foreground)
                        .border_1()
                        .border_color(glass_border)
                        .shadow(irori_ui::surface::elevation_shadow(cx))
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .left_0()
                                .right_0()
                                .h(gpui_kit::px(1.))
                                .bg(specular),
                        )
                        .child(count_pill)
                        .when(!nothing, |bar| {
                            bar.child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .items_center()
                                    .gap_1p5()
                                    .flex_wrap()
                                    .children(install)
                                    .children(uninstall)
                                    .children(move_to)
                                    .children(remove)
                                    .children(steam)
                                    .children(steam_remove)
                                    .when(has_manage_actions, |row| {
                                        row.child(
                                            div()
                                                .w(gpui_kit::px(1.))
                                                .h(rems(1.1))
                                                .mx_0p5()
                                                .bg(hairline),
                                        )
                                    })
                                    .child(categories_button)
                                    .child(status_button)
                                    .child(favourite)
                                    .child(hide)
                                    .child(details)
                                    .children(combine),
                            )
                        })
                        .child(
                            h_flex()
                                .flex_shrink_0()
                                .items_center()
                                .gap_1p5()
                                .pl_2()
                                .border_l_1()
                                .border_color(hairline)
                                .child(
                                    Button::new("bulk-select-all")
                                        .small()
                                        .ghost()
                                        .rounded_full()
                                        .label(t("library.bulk.select_all"))
                                        .on_click(
                                            cx.listener(|this, _, _, cx| this.select_all(cx)),
                                        ),
                                )
                                .child(
                                    Button::new("bulk-done")
                                        .small()
                                        .outline()
                                        .rounded_full()
                                        .label(t("library.bulk.done"))
                                        .on_click(
                                            cx.listener(|this, _, _, cx| this.end_selection(cx)),
                                        ),
                                ),
                        ),
                )
                .into_any_element(),
        )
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
    window.push_notification(
        Notification::success(message)
            .action(move |_, _, cx| {
                let note = cx.entity().downgrade();
                let before = before.clone();
                Button::new("bulk-undo")
                    .label(t("library.bulk.undo"))
                    .small()
                    .on_click(move |_, window, cx| {
                        let (b, before) = (backend(cx), before.clone());
                        irori_ui::state::run_infallible(
                            cx,
                            async move { b.userdata.restore(&before) },
                        )
                        .detach();
                        let _ = note.update(cx, |n, cx| n.dismiss(window, cx));
                    })
            })
            .autohide(true),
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
                    window.push_notification(
                        Notification::error(error).title(t_args(
                            "library.bulk.uninstall_failed",
                            &[("title", &title)],
                        )),
                        cx,
                    );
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
