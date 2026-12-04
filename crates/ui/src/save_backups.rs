//! Ludusavi save backups of one game (restoring one into the game's current
//! prefix, undoing a restore, naming, locking and deleting backups), and
//! Ludusavi's status for the settings page. The game page shows the panel as a sheet and the game's
//! settings embed it, so both live here.

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Selectable as _, Sizable as _, StyledExt as _,
    WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, Focusable as _, IntoElement,
    ParentElement as _, PathPromptOptions, Render, SharedString, Styled as _, Subscription,
    UniformListScrollHandle, Window, div, rems, uniform_list,
};
use irori_core::process::CancellationToken;
use irori_core::{GameId, GameInfo, Runner, util};
use irori_services::ludusavi::{
    Change, INSTALL_URL, Source, TitleMatch, can_install, is_install_cancelled,
};
use irori_services::{BackupItem, GameBackups, LudusaviInfo, RestorePlan, SavesKeeper};
use serde_json::Value;

use crate::i18n::{t, t_args};
use crate::state::{backend, run, run_infallible};
use crate::{models, web_url};

/// Rows of the backups list shown before it scrolls.
const VISIBLE_ROWS: usize = 6;

/// Whether Ludusavi can back up `game`: browser games keep no saves, and
/// Ludusavi's data set knows programs, not the ROMs an emulator plays.
pub fn offers_backups(game: &GameInfo) -> bool {
    game.browser_url.is_none() && !matches!(game.runner(), Runner::Emulation | Runner::Psn)
}

/// Open the save backups of a game as a sheet.
pub fn open_save_backups_sheet(id: GameId, window: &mut Window, cx: &mut App) {
    let Some(game) = backend(cx).game(&id) else {
        return;
    };
    let title = t_args("ui.backups.sheet_title", &[("title", &game.title)]);
    let panel = cx.new(|cx| SaveBackupsPanel::new(id, window, cx));
    window.open_sheet(cx, move |sheet, _, _| {
        sheet
            .title(title.clone())
            .size(rems(32.))
            .child(panel.clone())
    });
}

/// Back up `id`'s saves now and say how it went.
pub fn back_up_now(id: &GameId, window: &mut Window, cx: &mut App) {
    let b = backend(cx);
    let game = b
        .game(id)
        .map(|g| g.title.clone())
        .unwrap_or_else(|| id.app_name.to_string());
    let id = id.clone();
    let task = run(cx, async move { b.back_up_saves(&id).await });
    window
        .spawn(cx, async move |cx| {
            let result = task.await;
            let _ = cx.update(|window, cx| report_backup(&game, result, window, cx));
        })
        .detach();
}

fn report_backup(
    game: &str,
    result: anyhow::Result<irori_services::SavesDone>,
    window: &mut Window,
    cx: &mut App,
) {
    let note = match result {
        Ok(done) if done.failed > 0 => Notification::warning(t_args(
            plural(
                done.failed,
                "ui.backups.some_failed_one",
                "ui.backups.some_failed_other",
            ),
            &[("count", &done.failed.to_string())],
        ))
        .title(t_args("ui.backups.backed_up_title", &[("title", game)])),
        Ok(done) if done.change == Change::Same => {
            Notification::success(t_args("ui.backups.unchanged", &[("title", game)]))
        }
        Ok(done) => Notification::success(t_args(
            plural(
                done.files,
                "ui.backups.backed_up_one",
                "ui.backups.backed_up_other",
            ),
            &[
                ("count", &done.files.to_string()),
                ("size", &util::format_bytes(done.bytes)),
                ("title", game),
            ],
        )),
        Err(e) => Notification::error(format!("{e:#}"))
            .title(t_args("ui.backups.backup_failed", &[("title", game)])),
    };
    window.push_notification(note, cx);
}

/// The key for `count`: `one` for a single item, else `other`.
fn plural(count: usize, one: &'static str, other: &'static str) -> &'static str {
    if count == 1 { one } else { other }
}

/// What a restore moves or leaves out, in sentences for its confirmation.
fn restore_notes(plan: &RestorePlan) -> Vec<SharedString> {
    let mut notes = Vec::new();
    if let (Some(from), Some(into)) = (&plan.moved_from, &plan.into) {
        notes.push(t_args(
            "ui.backups.restore_moved",
            &[
                ("from", &from.display().to_string()),
                ("into", &into.display().to_string()),
            ],
        ));
    }
    for (count, one, other) in [
        (
            plan.left_out_registry,
            "ui.backups.left_out_registry_one",
            "ui.backups.left_out_registry_other",
        ),
        (
            plan.left_out_other_prefix,
            "ui.backups.left_out_other_prefix_one",
            "ui.backups.left_out_other_prefix_other",
        ),
        (
            plan.left_out_no_place,
            "ui.backups.left_out_no_place_one",
            "ui.backups.left_out_no_place_other",
        ),
    ] {
        if count > 0 {
            notes.push(t_args(
                plural(count, one, other),
                &[("count", &count.to_string())],
            ));
        }
    }
    notes.push(t("ui.backups.restore_undo_note"));
    notes
}

/// Days between two local dates, and the date and time of `rfc3339` in
/// local time.
fn local_when(
    rfc3339: &str,
    now: chrono::DateTime<chrono::Local>,
) -> Option<(i64, String, String)> {
    let when = chrono::DateTime::parse_from_rfc3339(rfc3339)
        .ok()?
        .with_timezone(&chrono::Local);
    let days = (now.date_naive() - when.date_naive()).num_days();
    Some((
        days,
        when.format("%Y-%m-%d").to_string(),
        when.format("%H:%M").to_string(),
    ))
}

/// "Today at 18:30", "Yesterday at 09:12" or "2024-11-02 at 10:15".
fn when_label(rfc3339: &str) -> SharedString {
    match local_when(rfc3339, chrono::Local::now()) {
        Some((0, _, time)) => t_args("ui.backups.today_at", &[("time", &time)]),
        Some((1, _, time)) => t_args("ui.backups.yesterday_at", &[("time", &time)]),
        Some((_, date, time)) => t_args("ui.backups.date_at", &[("date", &date), ("time", &time)]),
        None => rfc3339.to_string().into(),
    }
}

/// Who keeps a game's saves, in a sentence.
pub fn keeper_text(keeper: SavesKeeper) -> SharedString {
    let after = keeper.ludusavi_after_session;
    match keeper.cloud {
        Some((runner, auto)) => {
            let key = match (auto, after) {
                (true, true) => "ui.backups.keeper_cloud_and_ludusavi",
                (true, false) => "ui.backups.keeper_cloud",
                (false, true) => "ui.backups.keeper_ludusavi_cloud_manual",
                (false, false) => "ui.backups.keeper_manual_both",
            };
            t_args(key, &[("store", runner.store_name())])
        }
        None if after => t("ui.backups.keeper_ludusavi"),
        None => t("ui.backups.keeper_nobody"),
    }
}

fn open_folder(path: PathBuf, window: &mut Window, cx: &mut App) {
    if let Err(e) = open::that_detached(&path) {
        window.push_notification(
            Notification::error(format!("{}: {e}", path.display()))
                .title(t("ui.backups.open_failed")),
            cx,
        );
    }
}

/// Open Ludusavi's installation instructions in the browser.
pub fn open_install_page(window: &mut Window, cx: &mut App) {
    if let Some(url) = web_url(INSTALL_URL)
        && let Err(e) = open::that_detached(&url)
    {
        window.push_notification(
            Notification::error(format!("{url}: {e}")).title(t("ui.backups.open_link_failed")),
            cx,
        );
    }
}

fn report_install(result: &anyhow::Result<LudusaviInfo>, window: &mut Window, cx: &mut App) {
    match result {
        Ok(info) => {
            let msg = match &info.version {
                Some(v) => t_args("ui.backups.installed_version", &[("version", v)]),
                None => t("ui.backups.installed"),
            };
            window.push_notification(Notification::success(msg), cx);
        }
        Err(e) if !is_install_cancelled(e) => {
            window.push_notification(
                Notification::error(format!("{e:#}")).title(t("ui.backups.install_failed")),
                cx,
            );
        }
        Err(_) => {}
    }
}

/// Let the user choose the Ludusavi program, and remember it.
fn choose_program(
    window: &mut Window,
    cx: &mut App,
    then: impl FnOnce(&mut Window, &mut App) + 'static,
) {
    let rx = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some(t("ui.backups.choose_program")),
    });
    window
        .spawn(cx, async move |cx| {
            let Ok(Ok(Some(mut paths))) = rx.await else {
                return;
            };
            let Some(path) = paths.pop() else {
                return;
            };
            let _ = cx.update(|window, cx| {
                let value = path.to_string_lossy().into_owned();
                backend(cx).settings.update_app(|a| a.ludusavi_path = value);
                then(window, cx);
            });
        })
        .detach();
}

/// What the panel shows.
enum Load {
    Loading,
    /// Ludusavi isn't installed.
    Missing,
    Ready(GameBackups),
    Failed(SharedString),
}

/// Ludusavi backups of one game: its title in Ludusavi, the prefix it
/// searches, who keeps its saves, back up now, the backups with their
/// dates and sizes, and restoring one.
pub struct SaveBackupsPanel {
    id: GameId,
    game: String,
    load: Load,
    installing: bool,
    install_cancel: Option<CancellationToken>,
    backing_up: bool,
    /// The backup a restore is being prepared or run for.
    restoring: Option<String>,
    /// The backup being locked, named or deleted.
    editing: Option<String>,
    /// Undoing the latest restore.
    undoing: bool,
    /// Restore the Wine prefix's registry files too.
    restore_registry: bool,
    /// Choosing the title by hand.
    picking: bool,
    search: Entity<InputState>,
    results: Option<Vec<TitleMatch>>,
    searching: bool,
    scroll: UniformListScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl Drop for SaveBackupsPanel {
    fn drop(&mut self) {
        if let Some(cancel) = self.install_cancel.take() {
            cancel.cancel();
        }
    }
}

impl SaveBackupsPanel {
    pub fn new(id: GameId, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let game = backend(cx)
            .game(&id)
            .map(|g| g.title.clone())
            .unwrap_or_else(|| id.app_name.to_string());
        let search = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("ui.backups.search_placeholder"))
                .default_value(game.clone())
        });
        let settings = models(cx).settings.clone();
        let subscriptions = vec![
            cx.subscribe_in(&search, window, |this, _, e: &InputEvent, window, cx| {
                if matches!(e, InputEvent::PressEnter { .. }) {
                    this.run_search(window, cx);
                }
            }),
            cx.observe(&settings, |_, _, cx| cx.notify()),
        ];
        let mut this = Self {
            id,
            game,
            load: Load::Loading,
            installing: false,
            install_cancel: None,
            backing_up: false,
            restoring: None,
            editing: None,
            undoing: false,
            restore_registry: false,
            picking: false,
            search,
            results: None,
            searching: false,
            scroll: UniformListScrollHandle::new(),
            _subscriptions: subscriptions,
        };
        this.reload(window, cx);
        this
    }

    fn install(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.installing {
            return;
        }
        self.installing = true;
        let cancel = CancellationToken::new();
        self.install_cancel = Some(cancel.clone());
        cx.notify();
        let b = backend(cx);
        let task = run(cx, async move { b.install_ludusavi(cancel).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.installing = false;
                this.install_cancel = None;
                report_install(&result, window, cx);
                if result.is_ok() {
                    this.load = Load::Loading;
                    this.reload(window, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let id = self.id.clone();
        let task = run(cx, async move {
            if b.ludusavi().await.is_none() {
                return Ok(None);
            }
            b.ludusavi_backups(&id).await.map(Some)
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.load = match result {
                    Ok(Some(backups)) => Load::Ready(backups),
                    Ok(None) => Load::Missing,
                    Err(e) => Load::Failed(format!("{e:#}").into()),
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn back_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.backing_up = true;
        cx.notify();
        let b = backend(cx);
        let id = self.id.clone();
        let task = run(cx, async move { b.back_up_saves(&id).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.backing_up = false;
                report_backup(&this.game, result, window, cx);
                this.reload(window, cx);
            });
        })
        .detach();
    }

    /// Ask what a restore would write, then ask the user.
    fn request_restore(&mut self, backup: BackupItem, window: &mut Window, cx: &mut Context<Self>) {
        self.restoring = Some(backup.id.clone());
        cx.notify();
        let b = backend(cx);
        let id = self.id.clone();
        let backup_id = backup.id.clone();
        let registry = self.restore_registry;
        let task = run(cx, async move {
            let plan = b.preview_restore(&id, &backup_id, registry).await?;
            Ok((plan, b.saves_keeper(&id)))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok((plan, keeper)) => this.confirm_restore(backup, plan, keeper, window, cx),
                Err(e) => {
                    this.restoring = None;
                    window.push_notification(
                        Notification::error(format!("{e:#}")).title(t_args(
                            "ui.backups.restore_failed",
                            &[("title", &this.game)],
                        )),
                        cx,
                    );
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn confirm_restore(
        &mut self,
        backup: BackupItem,
        plan: RestorePlan,
        keeper: SavesKeeper,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.restoring = None;
        cx.notify();
        let mut text = vec![t_args(
            plural(
                plan.files,
                "ui.backups.restore_files_one",
                "ui.backups.restore_files_other",
            ),
            &[
                ("when", &when_label(&backup.when)),
                ("count", &plan.files.to_string()),
                ("size", &util::format_bytes(plan.bytes)),
            ],
        )];
        text.extend(restore_notes(&plan));
        if let Some((runner, true)) = keeper.cloud {
            text.push(t_args(
                "ui.backups.restore_cloud",
                &[("store", runner.store_name())],
            ));
        }
        let description: SharedString = text.join("\n\n").into();
        let title = t_args("ui.backups.restore_title", &[("title", &self.game)]);
        let this = cx.entity();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (this, backup) = (this.clone(), backup.id.clone());
            alert
                .title(title.clone())
                .description(description.clone())
                .confirm()
                .ok_text(t("ui.backups.restore"))
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    let (this, backup) = (this.clone(), backup.clone());
                    // The dialog's own update is still running.
                    window.defer(cx, move |window, cx| {
                        this.update(cx, |p, cx| p.restore(backup, window, cx));
                    });
                    true
                })
        });
    }

    fn restore(&mut self, backup: String, window: &mut Window, cx: &mut Context<Self>) {
        self.restoring = Some(backup.clone());
        cx.notify();
        let b = backend(cx);
        let id = self.id.clone();
        let registry = self.restore_registry;
        let task = run(
            cx,
            async move { b.restore_saves(&id, &backup, registry).await },
        );
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.restoring = None;
                let note = match result {
                    Ok(done) if done.failed > 0 => Notification::warning(t_args(
                        plural(
                            done.failed,
                            "ui.backups.some_failed_one",
                            "ui.backups.some_failed_other",
                        ),
                        &[("count", &done.failed.to_string())],
                    ))
                    .title(t_args(
                        "ui.backups.restored_title",
                        &[("title", &this.game)],
                    )),
                    Ok(done) => Notification::success(t_args(
                        plural(
                            done.files,
                            "ui.backups.restored_one",
                            "ui.backups.restored_other",
                        ),
                        &[("count", &done.files.to_string()), ("title", &this.game)],
                    )),
                    Err(e) => Notification::error(format!("{e:#}")).title(t_args(
                        "ui.backups.restore_failed",
                        &[("title", &this.game)],
                    )),
                };
                window.push_notification(note, cx);
                this.reload(window, cx);
            });
        })
        .detach();
    }

    /// Ask before undoing the latest restore.
    fn request_undo(&mut self, when: String, window: &mut Window, cx: &mut Context<Self>) {
        let title = t_args("ui.backups.undo_title", &[("title", &self.game)]);
        let description = t_args(
            "ui.backups.undo_description",
            &[("when", &when_label(&when))],
        );
        let this = cx.entity();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let this = this.clone();
            alert
                .title(title.clone())
                .description(description.clone())
                .confirm()
                .ok_text(t("ui.backups.undo"))
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    let this = this.clone();
                    window.defer(cx, move |window, cx| {
                        this.update(cx, |p, cx| p.undo(window, cx));
                    });
                    true
                })
        });
    }

    fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.undoing = true;
        cx.notify();
        let b = backend(cx);
        let id = self.id.clone();
        let task = run(cx, async move { b.undo_restore(&id).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.undoing = false;
                let note = match result {
                    Ok(count) => Notification::success(t_args(
                        plural(count, "ui.backups.undone_one", "ui.backups.undone_other"),
                        &[("count", &count.to_string()), ("title", &this.game)],
                    )),
                    Err(e) => Notification::error(format!("{e:#}"))
                        .title(t_args("ui.backups.undo_failed", &[("title", &this.game)])),
                };
                window.push_notification(note, cx);
                this.reload(window, cx);
            });
        })
        .detach();
    }

    /// Lock or unlock a backup.
    fn set_locked(
        &mut self,
        backup: String,
        locked: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = backend(cx);
        let id = self.id.clone();
        let edited = backup.clone();
        self.run_edit(
            backup,
            run(cx, async move {
                b.set_saves_backup_locked(&id, &edited, locked)
                    .await
                    .map(|_| None)
            }),
            window,
            cx,
        );
    }

    /// Ask before deleting a backup.
    fn request_delete(&mut self, backup: BackupItem, window: &mut Window, cx: &mut Context<Self>) {
        let title = t_args("ui.backups.delete_title", &[("title", &self.game)]);
        let key = if backup.differential {
            "ui.backups.delete_description_differential"
        } else {
            "ui.backups.delete_description_full"
        };
        let description = t_args(key, &[("when", &when_label(&backup.when))]);
        let this = cx.entity();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (this, id) = (this.clone(), backup.id.clone());
            alert
                .title(title.clone())
                .description(description.clone())
                .confirm()
                .ok_text(t("ui.backups.delete"))
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    let (this, id) = (this.clone(), id.clone());
                    window.defer(cx, move |window, cx| {
                        this.update(cx, |p, cx| p.delete(id, window, cx));
                    });
                    true
                })
        });
    }

    fn delete(&mut self, backup: String, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let id = self.id.clone();
        let deleted = backup.clone();
        self.run_edit(
            backup,
            run(cx, async move {
                b.delete_saves_backup(&id, &deleted).await.map(Some)
            }),
            window,
            cx,
        );
    }

    /// Name a backup, in a small dialog.
    fn request_rename(&mut self, backup: BackupItem, window: &mut Window, cx: &mut Context<Self>) {
        let panel = cx.entity();
        let form = cx.new(|cx| RenameForm::new(panel, backup, window, cx));
        let focus = form.read(cx).input.focus_handle(cx);
        focus.focus(window, cx);
        let heading = t("ui.backups.rename_title");
        window.open_dialog(cx, move |dialog, _, _| {
            dialog.title(heading.clone()).child(form.clone())
        });
    }

    fn rename(
        &mut self,
        backup: String,
        comment: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = backend(cx);
        let id = self.id.clone();
        let edited = backup.clone();
        self.run_edit(
            backup,
            run(cx, async move {
                b.set_saves_backup_comment(&id, &edited, &comment)
                    .await
                    .map(|_| None)
            }),
            window,
            cx,
        );
    }

    /// Run an edit of `backup`, then reload; a deletion reports how many
    /// backups went.
    fn run_edit(
        &mut self,
        backup: String,
        task: gpui_kit::Task<anyhow::Result<Option<usize>>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editing = Some(backup);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.editing = None;
                match result {
                    Ok(Some(count)) => window.push_notification(
                        Notification::success(t_args(
                            plural(count, "ui.backups.deleted_one", "ui.backups.deleted_other"),
                            &[("count", &count.to_string())],
                        )),
                        cx,
                    ),
                    Ok(None) => {}
                    Err(e) => window.push_notification(
                        Notification::error(format!("{e:#}")).title(t("ui.backups.edit_failed")),
                        cx,
                    ),
                }
                this.reload(window, cx);
            });
        })
        .detach();
    }

    fn run_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.search.read(cx).value().to_string();
        self.searching = true;
        cx.notify();
        let b = backend(cx);
        let task = run(cx, async move { b.ludusavi_search(&text).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.searching = false;
                match result {
                    Ok(found) => this.results = Some(found),
                    Err(e) => window.push_notification(
                        Notification::error(format!("{e:#}")).title(t("ui.backups.search_failed")),
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn choose_title(&mut self, title: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        backend(cx).set_ludusavi_title(&self.id, title.as_deref());
        self.picking = false;
        self.results = None;
        self.load = Load::Loading;
        self.reload(window, cx);
        cx.notify();
    }

    fn set_after_session(&mut self, on: bool, cx: &mut Context<Self>) {
        backend(cx).settings.set_game_value(
            &self.id,
            "iroriLudusaviAutoBackup",
            Some(Value::Bool(on)),
        );
        cx.notify();
    }
}

fn section_title(title: SharedString, cx: &App) -> AnyElement {
    div()
        .text_sm()
        .font_semibold()
        .text_color(cx.theme().muted_foreground)
        .child(title)
        .into_any_element()
}

/// Ludusavi isn't installed: what it is and how to get it.
fn render_missing(
    installing: bool,
    on_install: impl Fn(&mut Window, &mut App) + 'static,
    on_found: impl Fn(&mut Window, &mut App) + Clone + 'static,
    cx: &App,
) -> AnyElement {
    let retry = on_found.clone();
    let offer_install = can_install();
    let description = if offer_install {
        t("ui.backups.missing_description_install")
    } else {
        t("ui.backups.missing_description")
    };
    let buttons = if offer_install {
        h_flex()
            .gap_2()
            .flex_wrap()
            .child(
                Button::new("ludusavi-install")
                    .primary()
                    .icon(IconName::Download)
                    .label(if installing {
                        t("ui.backups.installing")
                    } else {
                        t("ui.backups.install_ludusavi")
                    })
                    .loading(installing)
                    .disabled(installing)
                    .on_click(move |_, window, cx| on_install(window, cx)),
            )
            .child(
                Button::new("ludusavi-choose")
                    .outline()
                    .icon(IconName::FolderOpen)
                    .label(t("ui.backups.choose_program"))
                    .disabled(installing)
                    .on_click(move |_, window, cx| choose_program(window, cx, on_found.clone())),
            )
            .child(
                Button::new("ludusavi-retry")
                    .ghost()
                    .icon(IconName::RefreshCw)
                    .label(t("ui.backups.check_again"))
                    .disabled(installing)
                    .on_click(move |_, window, cx| retry(window, cx)),
            )
            .child(
                Button::new("ludusavi-get")
                    .ghost()
                    .icon(IconName::ExternalLink)
                    .label(t("ui.backups.website"))
                    .disabled(installing)
                    .on_click(|_, window, cx| open_install_page(window, cx)),
            )
    } else {
        h_flex()
            .gap_2()
            .flex_wrap()
            .child(
                Button::new("ludusavi-get")
                    .primary()
                    .icon(IconName::ExternalLink)
                    .label(t("ui.backups.get_ludusavi"))
                    .on_click(|_, window, cx| open_install_page(window, cx)),
            )
            .child(
                Button::new("ludusavi-choose")
                    .outline()
                    .icon(IconName::FolderOpen)
                    .label(t("ui.backups.choose_program"))
                    .on_click(move |_, window, cx| choose_program(window, cx, on_found.clone())),
            )
            .child(
                Button::new("ludusavi-retry")
                    .ghost()
                    .icon(IconName::RefreshCw)
                    .label(t("ui.backups.check_again"))
                    .on_click(move |_, window, cx| retry(window, cx)),
            )
    };
    v_flex()
        .gap_3()
        .child(Alert::info("ludusavi-missing", description).title(t("ui.backups.missing_title")))
        .child(buttons)
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(t("ui.backups.missing_help")),
        )
        .into_any_element()
}

impl SaveBackupsPanel {
    fn is_busy(&self) -> bool {
        self.backing_up || self.restoring.is_some() || self.editing.is_some() || self.undoing
    }

    fn render_match(&self, backups: &GameBackups, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let (name, how) = match &backups.title {
            Some(title) if backups.chosen => (title.clone(), t("ui.backups.match_chosen")),
            Some(title) => (title.clone(), t("ui.backups.match_automatic")),
            None => (
                t("ui.backups.no_match").to_string(),
                t("ui.backups.no_match_help"),
            ),
        };
        let mut col = v_flex()
            .gap_2()
            .child(section_title(t("ui.backups.match"), cx))
            .child(
                h_flex()
                    .gap_3()
                    .items_center()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(div().font_semibold().truncate().child(name))
                            .child(div().text_xs().text_color(muted).child(how)),
                    )
                    .child(
                        Button::new("ludusavi-change-title")
                            .outline()
                            .small()
                            .icon(IconName::Search)
                            .label(t("ui.backups.change_match"))
                            .selected(self.picking)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.picking = !this.picking;
                                if this.picking && this.results.is_none() {
                                    this.run_search(window, cx);
                                }
                                cx.notify();
                            })),
                    ),
            );
        if backups.title.is_none() {
            col = col.child(Alert::warning(
                "ludusavi-no-match",
                t("ui.backups.no_match_alert"),
            ));
        }
        if self.picking {
            col = col.child(self.render_picker(backups.chosen, cx));
        }
        col.into_any_element()
    }

    fn render_picker(&self, chosen: bool, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let results = self.results.clone().unwrap_or_default();
        let list = if self.searching {
            div()
                .text_sm()
                .text_color(muted)
                .child(t("ui.backups.searching"))
                .into_any_element()
        } else if self.results.is_some() && results.is_empty() {
            div()
                .text_sm()
                .text_color(muted)
                .child(t("ui.backups.no_results"))
                .into_any_element()
        } else {
            v_flex()
                .gap_0p5()
                .children(results.into_iter().enumerate().map(|(i, found)| {
                    let label = match found.score {
                        Some(score) => t_args(
                            "ui.backups.result_score",
                            &[
                                ("title", &found.title),
                                ("score", &format!("{:.0}", score * 100.0)),
                            ],
                        ),
                        None => found.title.clone().into(),
                    };
                    let title = found.title.clone();
                    Button::new(("ludusavi-result", i))
                        .ghost()
                        .small()
                        .w_full()
                        .justify_start()
                        .label(label)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.choose_title(Some(title.clone()), window, cx)
                        }))
                }))
                .into_any_element()
        };
        v_flex()
            .gap_2()
            .p_3()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&self.search).small()),
                    )
                    .child(
                        Button::new("ludusavi-search")
                            .outline()
                            .small()
                            .icon(IconName::Search)
                            .label(t("ui.backups.search"))
                            .loading(self.searching)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.run_search(window, cx)),
                            ),
                    ),
            )
            .child(list)
            .when(chosen, |col| {
                col.child(
                    h_flex().child(
                        Button::new("ludusavi-automatic")
                            .ghost()
                            .small()
                            .icon(IconName::Undo2)
                            .label(t("ui.backups.use_automatic"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.choose_title(None, window, cx)
                            })),
                    ),
                )
            })
            .into_any_element()
    }

    fn render_list(&self, backups: &GameBackups, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let header = section_title(
            t_args(
                "ui.backups.list_title",
                &[("count", &backups.backups.len().to_string())],
            ),
            cx,
        );
        if backups.backups.is_empty() {
            return v_flex()
                .gap_2()
                .child(header)
                .child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child(t("ui.backups.none_yet")),
                )
                .into_any_element();
        }
        let items = backups.backups.clone();
        let count = items.len();
        let this = cx.entity();
        let restoring = self.restoring.clone();
        let editing = self.editing.clone();
        let busy = self.is_busy();
        let (border, mono) = (cx.theme().border, cx.theme().mono_font_family.clone());
        let list = uniform_list("ludusavi-backups", count, move |range, _, _| {
            range
                .filter_map(|i| items.get(i).map(|b| (i, b.clone())))
                .map(|(i, backup)| {
                    let mut detail = vec![util::format_bytes(backup.bytes)];
                    detail.push(if backup.differential {
                        t("ui.backups.differential").to_string()
                    } else {
                        t("ui.backups.full").to_string()
                    });
                    if let Some(comment) = &backup.comment {
                        detail.push(comment.clone());
                    }
                    let loading = restoring.as_deref() == Some(backup.id.as_str());
                    let edited = editing.as_deref() == Some(backup.id.as_str());
                    let legacy = backup.id == ".";
                    let this = this.clone();
                    let (lock_this, rename_this, delete_this) =
                        (this.clone(), this.clone(), this.clone());
                    let (lock_id, rename_backup, delete_backup) =
                        (backup.id.clone(), backup.clone(), backup.clone());
                    let locked = backup.locked;
                    h_flex()
                        .w_full()
                        .gap_3()
                        .py_2()
                        .items_center()
                        .border_b_1()
                        .border_color(border)
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    h_flex()
                                        .gap_1()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .text_sm()
                                                .font_semibold()
                                                .truncate()
                                                .child(when_label(&backup.when)),
                                        )
                                        .when(backup.locked, |row| {
                                            row.child(
                                                Icon::new(IconName::Lock)
                                                    .xsmall()
                                                    .text_color(muted),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(muted)
                                        .truncate()
                                        .child(detail.join(" · ")),
                                ),
                        )
                        .child(
                            Button::new(("ludusavi-lock", i))
                                .ghost()
                                .small()
                                .icon(if locked {
                                    IconName::LockOpen
                                } else {
                                    IconName::Lock
                                })
                                .accessibility_label(if locked {
                                    t("ui.backups.unlock")
                                } else {
                                    t("ui.backups.lock")
                                })
                                .tooltip(if locked {
                                    t("ui.backups.unlock")
                                } else {
                                    t("ui.backups.lock_help")
                                })
                                .loading(edited)
                                .disabled(busy || legacy)
                                .on_click(move |_, window, cx| {
                                    let id = lock_id.clone();
                                    lock_this
                                        .update(cx, |p, cx| p.set_locked(id, !locked, window, cx));
                                }),
                        )
                        .child(
                            Button::new(("ludusavi-rename", i))
                                .ghost()
                                .small()
                                .icon(IconName::Pencil)
                                .accessibility_label(t("ui.backups.rename"))
                                .tooltip(t("ui.backups.rename"))
                                .disabled(busy || legacy)
                                .on_click(move |_, window, cx| {
                                    let backup = rename_backup.clone();
                                    rename_this
                                        .update(cx, |p, cx| p.request_rename(backup, window, cx));
                                }),
                        )
                        .child(
                            Button::new(("ludusavi-delete", i))
                                .ghost()
                                .small()
                                .icon(IconName::Trash)
                                .accessibility_label(t("ui.backups.delete"))
                                .tooltip(if locked {
                                    t("ui.backups.delete_locked")
                                } else {
                                    t("ui.backups.delete")
                                })
                                .disabled(busy || legacy || locked)
                                .on_click(move |_, window, cx| {
                                    let backup = delete_backup.clone();
                                    delete_this
                                        .update(cx, |p, cx| p.request_delete(backup, window, cx));
                                }),
                        )
                        .child(
                            Button::new(("ludusavi-restore", i))
                                .outline()
                                .small()
                                .icon(IconName::ArchiveRestore)
                                .label(t("ui.backups.restore"))
                                .loading(loading)
                                .disabled(busy)
                                .on_click(move |_, window, cx| {
                                    let backup = backup.clone();
                                    this.update(cx, |p, cx| p.request_restore(backup, window, cx));
                                }),
                        )
                })
                .collect()
        })
        .track_scroll(&self.scroll)
        .h(rems(3.75 * count.min(VISIBLE_ROWS) as f32));
        let folder = backups.folder.clone();
        v_flex()
            .gap_2()
            .child(header)
            .child(list)
            .when_some(folder, |col, folder| {
                col.child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .font_family(mono)
                        .truncate()
                        .child(folder.display().to_string()),
                )
            })
            .into_any_element()
    }
}

impl Render for SaveBackupsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match &self.load {
            Load::Loading => div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(t("ui.backups.loading"))
                .into_any_element(),
            Load::Missing => {
                let this = cx.entity().downgrade();
                let install_this = this.clone();
                render_missing(
                    self.installing,
                    move |window, cx| {
                        if let Some(this) = install_this.upgrade() {
                            this.update(cx, |p, cx| p.install(window, cx));
                        }
                    },
                    move |window, cx| {
                        if let Some(this) = this.upgrade() {
                            this.update(cx, |p, cx| {
                                p.load = Load::Loading;
                                p.reload(window, cx);
                                cx.notify();
                            });
                        }
                    },
                    cx,
                )
            }
            Load::Failed(error) => v_flex()
                .gap_2()
                .child(
                    Alert::error("ludusavi-failed", error.clone())
                        .title(t("ui.backups.load_failed")),
                )
                .child(
                    h_flex().child(
                        Button::new("ludusavi-reload")
                            .outline()
                            .icon(IconName::RefreshCw)
                            .label(t("ui.backups.check_again"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.load = Load::Loading;
                                this.reload(window, cx);
                                cx.notify();
                            })),
                    ),
                )
                .into_any_element(),
            Load::Ready(backups) => {
                let backups = backups.clone();
                self.render_ready(&backups, cx)
            }
        };
        v_flex().w_full().gap_6().py_2().child(content)
    }
}

impl SaveBackupsPanel {
    fn render_ready(&self, backups: &GameBackups, cx: &mut Context<Self>) -> AnyElement {
        let b = backend(cx);
        let keeper = b.saves_keeper(&self.id);
        let after_session = b.settings.game(&self.id).ludusavi_auto_backup;
        let muted = cx.theme().muted_foreground;
        let mono = cx.theme().mono_font_family.clone();
        let matched = backups.title.is_some();
        let busy = self.is_busy();
        let folder = backups.folder.clone();
        v_flex()
            .gap_6()
            .child(self.render_match(backups, cx))
            .child(
                v_flex()
                    .gap_2()
                    .child(section_title(t("ui.backups.keeper"), cx))
                    .child(div().text_sm().child(keeper_text(keeper)))
                    .when_some(backups.wine_prefix.clone(), |col, prefix| {
                        col.child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child(t("ui.backups.prefix"))
                                .child(
                                    div()
                                        .font_family(mono.clone())
                                        .truncate()
                                        .child(prefix.display().to_string()),
                                ),
                        )
                    }),
            )
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        Button::new("ludusavi-back-up")
                            .primary()
                            .icon(IconName::DatabaseBackup)
                            .label(if self.backing_up {
                                t("ui.backups.backing_up")
                            } else {
                                t("ui.backups.back_up_now")
                            })
                            .loading(self.backing_up)
                            .disabled(busy || !matched)
                            .on_click(cx.listener(|this, _, window, cx| this.back_up(window, cx))),
                    )
                    .child(
                        Button::new("ludusavi-open-folder")
                            .outline()
                            .icon(IconName::FolderOpen)
                            .label(t("ui.backups.open_folder"))
                            .disabled(folder.is_none())
                            .on_click(move |_, window, cx| {
                                if let Some(folder) = folder.clone() {
                                    open_folder(folder, window, cx);
                                }
                            }),
                    ),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        Switch::new("ludusavi-after-session")
                            .label(t("ui.backups.after_session"))
                            .checked(after_session)
                            .disabled(!matched)
                            .on_change(
                                cx.listener(|this, v: &bool, _, cx| this.set_after_session(*v, cx)),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(t("ui.backups.after_session_help")),
                    ),
            )
            .when_some(backups.undo.clone(), |col, (when, _)| {
                col.child(
                    h_flex()
                        .gap_3()
                        .items_center()
                        .child(div().flex_1().min_w_0().text_sm().child(t_args(
                            "ui.backups.undo_offer",
                            &[("when", &when_label(&when))],
                        )))
                        .child(
                            Button::new("ludusavi-undo")
                                .outline()
                                .small()
                                .icon(IconName::Undo2)
                                .label(t("ui.backups.undo"))
                                .loading(self.undoing)
                                .disabled(busy)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.request_undo(when.clone(), window, cx)
                                })),
                        ),
                )
            })
            .when(backups.wine_prefix.is_some(), |col| {
                col.child(
                    v_flex()
                        .gap_1()
                        .child(
                            Switch::new("ludusavi-restore-registry")
                                .label(t("ui.backups.restore_registry"))
                                .checked(self.restore_registry)
                                .on_change(cx.listener(|this, on: &bool, _, cx| {
                                    this.restore_registry = *on;
                                    cx.notify();
                                })),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child(t("ui.backups.restore_registry_help")),
                        ),
                )
            })
            .child(self.render_list(backups, cx))
            .into_any_element()
    }
}

/// Ludusavi's status on the settings page: where it was found and its
/// version, or how to get it; and optionally the default for backing up after
/// each session.
pub struct LudusaviPanel {
    info: Option<Option<LudusaviInfo>>,
    installing: bool,
    install_cancel: Option<CancellationToken>,
    status_only: bool,
    _subscriptions: Vec<Subscription>,
}

impl Drop for LudusaviPanel {
    fn drop(&mut self) {
        if let Some(cancel) = self.install_cancel.take() {
            cancel.cancel();
        }
    }
}

impl LudusaviPanel {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut previous = backend(cx).settings.app().ludusavi_path.clone();
        let settings = models(cx).settings.clone();
        let subscriptions = vec![
            cx.observe_in(&settings, window, move |this, _, window, cx| {
                // Choosing another program looks again.
                let path = backend(cx).settings.app().ludusavi_path.clone();
                if path != previous {
                    previous = path;
                    this.refresh(window, cx);
                }
                cx.notify();
            }),
        ];
        let mut this = Self {
            info: None,
            installing: false,
            install_cancel: None,
            status_only: false,
            _subscriptions: subscriptions,
        };
        this.refresh(window, cx);
        this
    }

    /// Render only the detection status banner without the after-session
    /// switch below it (for hosts that place the toggle in its own row).
    pub fn status_only(mut self, only: bool) -> Self {
        self.status_only = only;
        self
    }

    /// Detected Ludusavi status: `None` while probing, `Some(None)` when not
    /// installed, `Some(Some(info))` when ready.
    pub fn info(&self) -> Option<Option<&LudusaviInfo>> {
        self.info.as_ref().map(|inner| inner.as_ref())
    }

    fn install(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.installing {
            return;
        }
        self.installing = true;
        let cancel = CancellationToken::new();
        self.install_cancel = Some(cancel.clone());
        cx.notify();
        let b = backend(cx);
        let task = run(cx, async move { b.install_ludusavi(cancel).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.installing = false;
                this.install_cancel = None;
                report_install(&result, window, cx);
                if let Ok(info) = result {
                    this.info = Some(Some(info));
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.info = None;
        cx.notify();
        let b = backend(cx);
        let task = run_infallible(cx, async move { b.ludusavi_info().await });
        cx.spawn_in(window, async move |this, cx| {
            let info = task.await.flatten();
            let _ = this.update(cx, |this, cx| {
                this.info = Some(info);
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for LudusaviPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let status = match &self.info {
            None => div()
                .text_sm()
                .text_color(muted)
                .child(t("ui.backups.looking"))
                .into_any_element(),
            Some(None) => {
                let this = cx.entity().downgrade();
                let install_this = this.clone();
                render_missing(
                    self.installing,
                    move |window, cx| {
                        if let Some(this) = install_this.upgrade() {
                            this.update(cx, |p, cx| p.install(window, cx));
                        }
                    },
                    move |window, cx| {
                        if let Some(this) = this.upgrade() {
                            this.update(cx, |p, cx| p.refresh(window, cx));
                        }
                    },
                    cx,
                )
            }
            Some(Some(info)) => {
                let found = match (&info.version, info.source) {
                    (Some(v), Source::Flatpak) => {
                        t_args("ui.backups.found_flatpak", &[("version", v)])
                    }
                    (Some(v), _) => t_args("ui.backups.found", &[("version", v)]),
                    (None, _) => t("ui.backups.found_no_version"),
                };
                h_flex()
                    .gap_3()
                    .items_center()
                    .child(Icon::new(IconName::CircleCheck).text_color(cx.theme().success))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(div().text_sm().font_semibold().child(found))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted)
                                    .font_family(cx.theme().mono_font_family.clone())
                                    .truncate()
                                    .child(info.command.clone()),
                            ),
                    )
                    .child(
                        Button::new("ludusavi-refresh")
                            .ghost()
                            .small()
                            .icon(IconName::RefreshCw)
                            .accessibility_label(t("ui.backups.check_again"))
                            .tooltip(t("ui.backups.check_again"))
                            .on_click(cx.listener(|this, _, window, cx| this.refresh(window, cx))),
                    )
                    .into_any_element()
            }
        };
        if self.status_only {
            return v_flex().w_full().child(status);
        }
        let default_on = backend(cx).settings.app().game.ludusavi_auto_backup;
        v_flex().w_full().gap_4().child(status).child(
            v_flex()
                .gap_1()
                .child(
                    Switch::new("ludusavi-default-after-session")
                        .label(t("ui.backups.default_after_session"))
                        .checked(default_on)
                        .on_change(|on: &bool, _, cx| {
                            let on = *on;
                            backend(cx)
                                .settings
                                .update_app(|a| a.game.ludusavi_auto_backup = on);
                        }),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(t("ui.backups.default_after_session_help")),
                ),
        )
    }
}

/// The name of one backup, edited in a dialog.
struct RenameForm {
    panel: Entity<SaveBackupsPanel>,
    backup: String,
    input: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

impl RenameForm {
    fn new(
        panel: Entity<SaveBackupsPanel>,
        backup: BackupItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("ui.backups.rename_placeholder"))
                .default_value(backup.comment.clone().unwrap_or_default())
        });
        let subscriptions = vec![cx.subscribe_in(&input, window, |this, _, e, window, cx| {
            if let InputEvent::PressEnter { .. } = e {
                this.save(window, cx);
            }
        })];
        Self {
            panel,
            backup: backup.id,
            input,
            _subscriptions: subscriptions,
        }
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let comment = self.input.read(cx).value().trim().to_string();
        let backup = self.backup.clone();
        let panel = self.panel.clone();
        window.close_dialog(cx);
        window.defer(cx, move |window, cx| {
            panel.update(cx, |p, cx| p.rename(backup, comment, window, cx));
        });
    }
}

impl Render for RenameForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .gap_4()
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(t("ui.backups.rename_help")),
            )
            .child(Input::new(&self.input))
            .child(
                DialogFooter::new()
                    .child(
                        Button::new("ludusavi-rename-cancel")
                            .ghost()
                            .label(t("ui.backups.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("ludusavi-rename-save")
                            .primary()
                            .label(t("ui.backups.save_name"))
                            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_backups_in_local_time() {
        let now = chrono::Local::now();
        let iso = |d: chrono::DateTime<chrono::Local>| d.to_rfc3339();
        assert_eq!(local_when(&iso(now), now).unwrap().0, 0);
        let yesterday = now - chrono::Duration::days(1);
        assert_eq!(local_when(&iso(yesterday), now).unwrap().0, 1);
        // Thirty calendar days back at noon: subtracting 720 hours lands on
        // another day when a daylight-saving change sits in between.
        let month_ago = {
            use chrono::TimeZone as _;
            let date = now.date_naive() - chrono::Days::new(30);
            chrono::Local
                .from_local_datetime(&date.and_hms_opt(12, 0, 0).unwrap())
                .earliest()
                .unwrap()
        };
        let (days, date, time) = local_when(&iso(month_ago), now).unwrap();
        assert_eq!(days, 30);
        assert_eq!(date.len(), 10);
        assert_eq!(time.len(), 5);
        assert_eq!(local_when("yesterday", now), None);
    }

    #[test]
    fn says_who_keeps_the_saves() {
        crate::i18n::register(crate::i18n::CATALOGS);
        let keeper = |cloud, after| {
            keeper_text(SavesKeeper {
                cloud,
                ludusavi_after_session: after,
            })
        };
        let epic = |key: &str| t_args(key, &[("store", Runner::Legendary.store_name())]);
        assert_eq!(keeper(None, false), t("ui.backups.keeper_nobody"));
        assert_eq!(keeper(None, true), t("ui.backups.keeper_ludusavi"));
        assert_eq!(
            keeper(Some((Runner::Legendary, true)), true),
            epic("ui.backups.keeper_cloud_and_ludusavi")
        );
        assert_eq!(
            keeper(Some((Runner::Legendary, true)), false),
            epic("ui.backups.keeper_cloud")
        );
        assert_eq!(
            keeper(Some((Runner::Legendary, false)), true),
            epic("ui.backups.keeper_ludusavi_cloud_manual")
        );
        assert_eq!(
            keeper(Some((Runner::Legendary, false)), false),
            epic("ui.backups.keeper_manual_both")
        );
    }

    #[test]
    fn offers_backups_for_games_with_saves() {
        let game = |runner, browser: Option<&str>| GameInfo {
            runner: Some(runner),
            browser_url: browser.map(str::to_string),
            ..Default::default()
        };
        assert!(offers_backups(&game(Runner::Legendary, None)));
        assert!(offers_backups(&game(Runner::Sideload, None)));
        assert!(!offers_backups(&game(
            Runner::Sideload,
            Some("https://example.com")
        )));
        assert!(!offers_backups(&game(Runner::Emulation, None)));
    }
}
