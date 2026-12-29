//! Ludusavi save backups of one game (restoring one into the game's current
//! prefix, undoing a restore, naming, locking and deleting backups), and
//! Ludusavi's status for the settings page. The game page shows the panel as a sheet and the game's
//! settings embed it, so both live here.

use irori_services_backups::BackupsServiceExt as _;
mod history;
mod render;

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::{
    App, AppContext as _, Context, Entity, Focusable as _, IntoElement, ParentElement as _,
    PathPromptOptions, Render, SharedString, Styled as _, Subscription, UniformListScrollHandle,
    Window, div, px, rems,
};
use irori_core::process::CancellationToken;
use irori_core::{GameId, GameInfo, Runner, util};
use irori_services_backups::ludusavi::{
    Change, INSTALL_URL, Source, TitleMatch, is_install_cancelled,
};
use irori_services_backups::{
    BackupItem, GameBackups, LudusaviInfo, RedirectKind, RemoteBackupItem, RestorePlan, SavesKeeper,
};
use serde_json::Value;

use irori_ui::i18n::{t, t_args};
use irori_ui::state::{backend, run, run_infallible};
use irori_ui::surface::hairline_strong;
use irori_ui::{models, web_url};
use render::render_missing;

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
    irori_ui::native::sheet(window, cx, move |sheet, _, _| {
        sheet
            .title(title.clone())
            .size(rems(32.))
            .child(panel.clone())
    });
}

/// Back up `id`'s saves now, auto-installing Ludusavi if missing.
pub fn back_up_now(id: &GameId, window: &mut Window, cx: &mut App) {
    crate::save_backups_menu::back_up_now(id, window, cx);
}

pub(crate) fn report_backup(
    game: &str,
    result: anyhow::Result<irori_services_backups::SavesDone>,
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
    match plan.redirect_kind {
        Some(RedirectKind::WindowsToWine) => {
            if let Some(into) = plan.moved_into.as_ref().or(plan.into.as_ref()) {
                notes.push(t_args(
                    "ui.backups.restore_moved_windows_to_wine",
                    &[("into", &into.display().to_string())],
                ));
            }
        }
        Some(RedirectKind::WineToWindows) => {
            notes.push(t("ui.backups.restore_moved_wine_to_windows"));
        }
        Some(RedirectKind::UserFolder) => {
            if let (Some(from), Some(into)) = (&plan.moved_from, &plan.moved_into) {
                notes.push(t_args(
                    "ui.backups.restore_moved_user_folder",
                    &[
                        ("from", &from.display().to_string()),
                        ("into", &into.display().to_string()),
                    ],
                ));
            }
        }
        Some(RedirectKind::WinePrefix) | None => {
            if let (Some(from), Some(into)) = (&plan.moved_from, &plan.into) {
                notes.push(t_args(
                    "ui.backups.restore_moved",
                    &[
                        ("from", &from.display().to_string()),
                        ("into", &into.display().to_string()),
                    ],
                ));
            }
        }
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

pub(crate) fn open_folder(path: PathBuf, window: &mut Window, cx: &mut App) {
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

pub(crate) fn report_install(
    result: &anyhow::Result<LudusaviInfo>,
    window: &mut Window,
    cx: &mut App,
) {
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
    /// Remote backup (`<device_id>:<backup_id>`) currently being downloaded/staged.
    downloading_remote: Option<String>,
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
    /// Embedded inside `Game Settings -> Saves` (hides the duplicated
    /// after-session switch and renders flush edge-to-edge card rows).
    embedded: bool,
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
            downloading_remote: None,
            editing: None,
            undoing: false,
            restore_registry: false,
            picking: false,
            search,
            results: None,
            searching: false,
            embedded: false,
            scroll: UniformListScrollHandle::new(),
            _subscriptions: subscriptions,
        };
        this.reload(window, cx);
        this
    }

    /// Embedded inside `Game Settings -> Saves`: hides the duplicated
    /// after-session switch and aligns padding with `group_panel` rows.
    pub fn embedded(mut self, embedded: bool) -> Self {
        self.embedded = embedded;
        self
    }

    /// Whether Ludusavi is missing on this machine.
    pub fn is_missing(&self) -> bool {
        matches!(self.load, Load::Missing)
    }

    /// Whether Ludusavi matched a title for this game.
    pub fn is_matched(&self) -> bool {
        matches!(&self.load, Load::Ready(b) if b.title.is_some())
    }

    /// Whether at least one local or remote backup or an undoable restore exists.
    pub fn has_history(&self) -> bool {
        matches!(
            &self.load,
            Load::Ready(b) if !b.backups.is_empty() || !b.remote_backups.is_empty() || b.undo.is_some()
        )
    }

    /// Number of stored local and remote backups for this game (`0` while loading or missing).
    pub fn backup_count(&self) -> usize {
        match &self.load {
            Load::Ready(b) => b.backups.len() + b.remote_backups.len(),
            _ => 0,
        }
    }

    pub(super) fn is_busy(&self) -> bool {
        self.backing_up
            || self.restoring.is_some()
            || self.downloading_remote.is_some()
            || self.editing.is_some()
            || self.undoing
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
        irori_ui::native::alert(window, cx, move |alert, _, _| {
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
            if let Err(e) = this.update_in(cx, |this, window, cx| {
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
            }) {
                tracing::debug!("save backups panel dropped during remote restore: {e:#}");
            }
        })
        .detach();
    }

    pub(super) fn remote_key(remote: &RemoteBackupItem) -> String {
        format!("{}:{}", remote.device_id, remote.backup.id)
    }

    /// Stage and preview restoring a backup from another synced computer.
    pub(super) fn request_remote_restore(
        &mut self,
        remote: RemoteBackupItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.downloading_remote = Some(Self::remote_key(&remote));
        cx.notify();
        let b = backend(cx);
        let id = self.id.clone();
        let remote_for_task = remote.clone();
        let registry = self.restore_registry;
        let task = run(cx, async move {
            let plan = b
                .preview_remote_restore(&id, &remote_for_task, registry)
                .await?;
            Ok((plan, b.saves_keeper(&id)))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            if let Err(e) = this.update_in(cx, |this, window, cx| match result {
                Ok((plan, keeper)) => this.confirm_remote_restore(remote, plan, keeper, window, cx),
                Err(e) => {
                    this.downloading_remote = None;
                    window.push_notification(
                        Notification::error(format!("{e:#}")).title(t_args(
                            "ui.backups.restore_failed",
                            &[("title", &this.game)],
                        )),
                        cx,
                    );
                    cx.notify();
                }
            }) {
                tracing::debug!("save backups panel dropped during remote preview: {e:#}");
            }
        })
        .detach();
    }

    fn confirm_remote_restore(
        &mut self,
        remote: RemoteBackupItem,
        plan: RestorePlan,
        keeper: SavesKeeper,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.downloading_remote = None;
        cx.notify();
        let device = if remote.device_name.trim().is_empty() {
            t("ui.backups.another_computer")
        } else {
            SharedString::from(remote.device_name.clone())
        };
        let lead = if plan.files == 1 {
            t_args(
                "ui.backups.restore_remote_files_one",
                &[
                    ("when", &when_label(&remote.backup.when)),
                    ("device", &device),
                    ("count", &plan.files.to_string()),
                    ("size", &util::format_bytes(plan.bytes)),
                ],
            )
        } else {
            t_args(
                "ui.backups.restore_remote_files_other",
                &[
                    ("when", &when_label(&remote.backup.when)),
                    ("device", &device),
                    ("count", &plan.files.to_string()),
                    ("size", &util::format_bytes(plan.bytes)),
                ],
            )
        };
        let mut text = vec![lead];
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
        irori_ui::native::alert(window, cx, move |alert, _, _| {
            let (this, remote) = (this.clone(), remote.clone());
            alert
                .title(title.clone())
                .description(description.clone())
                .confirm()
                .ok_text(t("ui.backups.restore"))
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    let (this, remote) = (this.clone(), remote.clone());
                    window.defer(cx, move |window, cx| {
                        this.update(cx, |p, cx| p.restore_remote(remote, window, cx));
                    });
                    true
                })
        });
    }

    fn restore_remote(
        &mut self,
        remote: RemoteBackupItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.restoring = Some(Self::remote_key(&remote));
        cx.notify();
        let b = backend(cx);
        let id = self.id.clone();
        let registry = self.restore_registry;
        let task = run(cx, async move {
            b.restore_remote_saves(&id, &remote, registry).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            if let Err(e) = this.update_in(cx, |this, window, cx| {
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
            }) {
                tracing::debug!("save backups panel dropped during remote restore: {e:#}");
            }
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
        irori_ui::native::alert(window, cx, move |alert, _, _| {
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
        irori_ui::native::alert(window, cx, move |alert, _, _| {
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
        irori_ui::native::dialog(window, cx, move |dialog, _, _| {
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
        task: irori_ui::BackendTask<anyhow::Result<Option<usize>>>,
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
                            .rounded(gpui_kit::px(999.))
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
            .child(
                div()
                    .px_2()
                    .rounded_full()
                    .bg(cx.theme().background)
                    .border_1()
                    .border_color(hairline_strong(cx))
                    .child(Input::new(&self.input).appearance(false)),
            )
            .child(
                DialogFooter::new()
                    .child(
                        Button::new("ludusavi-rename-cancel")
                            .ghost()
                            .rounded(px(999.))
                            .label(t("ui.backups.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("ludusavi-rename-save")
                            .primary()
                            .rounded(px(999.))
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
        irori_ui::i18n::register(irori_ui::i18n::CATALOGS);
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

    #[test]
    fn restore_notes_matches_cross_os_redirect_kind() {
        irori_ui::i18n::register(irori_ui::i18n::CATALOGS);
        let base = |kind, from: Option<&str>, into: Option<&str>| RestorePlan {
            files: 2,
            bytes: 128,
            moved_from: from.map(PathBuf::from),
            moved_into: into.map(PathBuf::from),
            redirect_kind: kind,
            into: into.map(PathBuf::from),
            has_registry: false,
            left_out_registry: 0,
            left_out_other_prefix: 0,
            left_out_no_place: 0,
        };
        let win_to_wine = restore_notes(&base(
            Some(RedirectKind::WindowsToWine),
            Some("C:"),
            Some("/pfx"),
        ));
        assert!(win_to_wine[0].contains("Windows"));
        assert!(!win_to_wine[0].contains("another Wine prefix"));

        let wine_to_win = restore_notes(&base(
            Some(RedirectKind::WineToWindows),
            Some("/home/deck/pfx"),
            Some("C:"),
        ));
        assert!(wine_to_win[0].contains("Windows"));

        let user_folder = restore_notes(&base(
            Some(RedirectKind::UserFolder),
            Some("/home/alice"),
            Some("/home/deck"),
        ));
        assert!(user_folder[0].contains("/home/alice"));
        assert!(user_folder[0].contains("/home/deck"));
    }
}
