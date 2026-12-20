//! Settings -> Saves & backup: unified data protection hub with three tabs
//! (`Game saves`, `Library backup`, and `Sync`).

mod danger_zone;
mod io;
mod library_list;
mod library_tab;
mod overlays;
mod saves_tab;
mod tab_cards;

pub(crate) use danger_zone::spawn_reset_all_settings;
pub(super) use io::file_name;

use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::select::{SelectEvent, SelectState};
use gpui_kit::component::{WindowExt as _, v_flex};
use gpui_kit::{
    AppContext as _, Context, Entity, IntoElement, ParentElement as _, PathPromptOptions, Render,
    SharedString, Styled as _, Subscription, Task, Window,
};
use irori_core::BackupPrefs;
use irori_services::backup::LibraryPrefixesEstimate;
use irori_services::{Backup, BackupEntry, BackupParts, ExportFormat};
use irori_ui::i18n::{t, t_args};
use irori_ui::save_backups::LudusaviPanel;
use irori_ui::{backend, models};

use io::{clear_choice, load, report, run_backend, start_dir, today};

use crate::form::ChoiceItem;
use crate::i18n::LanguageStamp;
use crate::restore_paths::RestorePaths;
use crate::sync::{SyncPanel, SyncPanelEvent};
use crate::widgets::{ConfirmDialogSpec, open_confirm_dialog};

/// Tabs of Settings → Saves & backup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BackupTab {
    Saves,
    Library,
    Sync,
}

/// Most scheduled backups kept.
pub(super) const MAX_KEEP: u32 = 50;
/// Most pre-sync safety snapshots kept per game.
pub(super) const MAX_SNAPSHOTS: u32 = 50;

/// Unified Saves & backup settings panel.
pub struct BackupPanel {
    pub(super) tab: BackupTab,
    /// Status-only Ludusavi detector shared between Game saves, tabs, and Sync.
    pub(super) ludusavi: Entity<LudusaviPanel>,
    ludusavi_sub: Subscription,
    /// Game saves tab controls.
    pub(super) ludusavi_path: Entity<InputState>,
    pub(super) ludusavi_backup_path: Entity<InputState>,
    pub(super) ludusavi_full_limit: Entity<SelectState<Vec<ChoiceItem>>>,
    pub(super) ludusavi_diff_limit: Entity<SelectState<Vec<ChoiceItem>>>,
    /// Whether the optional Ludusavi program path disclosure is expanded.
    pub(super) ludusavi_path_expanded: bool,
    /// Highlighted field path after a deep link from global search.
    pub(super) highlighted_field: Option<&'static str>,
    highlight_timer: Option<Task<()>>,
    /// What a standalone manual backup file holds.
    pub(super) parts: BackupParts,
    /// Opt-in: bundle Wine/Proton prefixes into a `.tar.zst` library backup.
    pub(super) include_wine_prefixes: bool,
    /// Estimated Wine prefix count and size loaded when opening Save Copy.
    pub(super) prefixes_estimate: Option<LibraryPrefixesEstimate>,
    /// Whether the "Save copy to file" modal dialog is open.
    pub(super) manual_save_dialog_open: bool,
    /// Whether the "Restore backup" modal dialog is open.
    pub(super) restore_dialog_open: bool,
    /// Whether the "Included in backups" checklist is expanded.
    pub(super) included_open: bool,
    /// Whether all backups beyond the default preview limit are shown.
    pub(super) show_all_backups: bool,
    /// A backup chosen for restoring, and the parts to restore from it.
    pub(super) chosen: Option<(PathBuf, Backup)>,
    pub(super) restore_parts: BackupParts,
    /// Restore bundled Wine/Proton prefixes when the chosen archive contains them.
    pub(super) restore_wine_prefixes: bool,
    /// The chosen backup's paths, as found on this computer.
    pub(crate) paths: RestorePaths,
    /// A restore is running.
    pub(super) restoring: bool,
    /// A standalone save is running.
    pub(super) saving: bool,
    /// Reading a chosen backup file before opening the Restore dialog.
    pub(super) loading_backup: bool,
    /// The backups in the backup folder, newest first.
    pub(super) listed: Vec<BackupEntry>,
    /// The backup folder is there (read with the list).
    pub(super) folder_exists: bool,
    pub(super) backing_up: bool,
    pub(super) sync: Entity<SyncPanel>,
    language: LanguageStamp,
    _subscriptions: Vec<Subscription>,
}

impl BackupPanel {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let app = backend(cx).settings.app();
        let ludusavi = cx.new(|cx| LudusaviPanel::new(window, cx).status_only(true));
        let sync = cx.new(|cx| SyncPanel::new(ludusavi.clone(), window, cx));

        let ludusavi_full_limit =
            saves_tab::build_full_limit_select(app.ludusavi_full_limit, window, cx);
        let ludusavi_diff_limit =
            saves_tab::build_diff_limit_select(&app.ludusavi_differential_limit, window, cx);

        let ludusavi_path = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("settings.field.ludusavi_path.placeholder"))
                .default_value(app.ludusavi_path.clone())
        });
        let ludusavi_backup_path = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("settings.field.ludusavi_backup_path.placeholder"))
                .default_value(app.ludusavi_backup_path.clone())
        });

        let ludusavi_sub = cx.observe(&ludusavi, |_, _, cx| cx.notify());
        let settings = models(cx).settings.clone();
        let subscriptions = vec![
            cx.observe_in(&settings, window, |this, _, window, cx| {
                this.sync_saves_controls(window, cx);
                this.list(cx);
            }),
            cx.observe(&sync, |_, _, cx| cx.notify()),
            cx.subscribe(&sync, |this, _, event: &SyncPanelEvent, cx| match event {
                SyncPanelEvent::OpenSaves => this.set_tab(BackupTab::Saves, cx),
            }),
            cx.subscribe_in(
                &ludusavi_full_limit,
                window,
                |_, _, event: &SelectEvent<Vec<ChoiceItem>>, _, cx| {
                    if let SelectEvent::Confirm(Some(key)) = event
                        && let Some(limit) = saves_tab::parse_full_limit_key(key)
                    {
                        backend(cx)
                            .settings
                            .update_app(|s| s.ludusavi_full_limit = limit);
                    }
                },
            ),
            cx.subscribe_in(
                &ludusavi_diff_limit,
                window,
                |_, _, event: &SelectEvent<Vec<ChoiceItem>>, _, cx| {
                    if let SelectEvent::Confirm(Some(key)) = event {
                        let val = saves_tab::parse_diff_limit_key(key);
                        backend(cx)
                            .settings
                            .update_app(|s| s.ludusavi_differential_limit = val);
                    }
                },
            ),
            cx.subscribe_in(
                &ludusavi_path,
                window,
                |this, _, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                        this.commit_ludusavi_paths(cx);
                    }
                },
            ),
            cx.subscribe_in(
                &ludusavi_backup_path,
                window,
                |this, _, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                        this.commit_ludusavi_paths(cx);
                    }
                },
            ),
        ];

        let mut this = Self {
            tab: BackupTab::Saves,
            ludusavi,
            ludusavi_sub,
            ludusavi_path,
            ludusavi_backup_path,
            ludusavi_full_limit,
            ludusavi_diff_limit,
            ludusavi_path_expanded: false,
            highlighted_field: None,
            highlight_timer: None,
            parts: BackupParts::ALL,
            include_wine_prefixes: false,
            prefixes_estimate: None,
            manual_save_dialog_open: false,
            restore_dialog_open: false,
            included_open: false,
            show_all_backups: false,
            chosen: None,
            restore_parts: BackupParts::ALL,
            restore_wine_prefixes: false,
            paths: RestorePaths::default(),
            restoring: false,
            saving: false,
            loading_backup: false,
            listed: Vec::new(),
            folder_exists: false,
            backing_up: false,
            sync,
            language: LanguageStamp::new(),
            _subscriptions: subscriptions,
        };
        this.list(cx);
        this
    }

    pub(crate) fn has_active_work(&self, cx: &gpui_kit::App) -> bool {
        self.restoring
            || self.saving
            || self.loading_backup
            || self.backing_up
            || self.sync.read(cx).has_active_work()
    }

    pub(crate) fn set_tab(&mut self, tab: BackupTab, cx: &mut Context<Self>) {
        if self.tab != tab {
            self.tab = tab;
            cx.notify();
        }
    }

    pub(crate) fn step_tab(&mut self, delta: isize, cx: &mut Context<Self>) {
        const ORDER: [BackupTab; 3] = [BackupTab::Saves, BackupTab::Library, BackupTab::Sync];
        let idx = ORDER.iter().position(|&t| t == self.tab).unwrap_or(0);
        let len = ORDER.len();
        let next = if delta >= 0 {
            (idx + 1) % len
        } else {
            (idx + len - 1) % len
        };
        self.set_tab(ORDER[next], cx);
    }

    /// Re-probe Ludusavi and keep `SyncPanel` referencing the fresh detector.
    pub(super) fn refresh_ludusavi(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ludusavi = cx.new(|cx| LudusaviPanel::new(window, cx).status_only(true));
        self.ludusavi_sub = cx.observe(&ludusavi, |_, _, cx| cx.notify());
        self.ludusavi = ludusavi.clone();
        self.sync
            .update(cx, |sync, cx| sync.set_ludusavi(ludusavi, cx));
        cx.notify();
    }

    /// Deep-link from global search into a `FieldSection::Saves` setting:
    /// opens the `Saves` tab and highlights the target row briefly.
    pub(crate) fn reveal_field(
        &mut self,
        path: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.tab = BackupTab::Saves;
        if path == "iroriLudusaviPath" {
            self.ludusavi_path_expanded = true;
        }
        self.highlighted_field = Some(path);
        self.highlight_timer = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(2500))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.highlighted_field == Some(path) {
                    this.highlighted_field = None;
                    cx.notify();
                }
            });
        }));
        cx.notify();
        true
    }

    #[cfg(test)]
    pub(crate) fn set_tab_for_test(&mut self, tab: BackupTab, cx: &mut Context<Self>) {
        self.set_tab(tab, cx);
    }

    #[cfg(test)]
    pub(crate) fn tab_for_test(&self) -> BackupTab {
        self.tab
    }

    #[cfg(test)]
    pub(crate) fn highlighted_field_for_test(&self) -> Option<&'static str> {
        self.highlighted_field
    }

    #[cfg(test)]
    pub(crate) fn set_manual_save_for_test(
        &mut self,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if open {
            self.open_save_copy_dialog(window, cx);
        } else {
            self.close_save_copy_dialog(window, cx);
        }
    }

    /// Close the "Save copy to file" modal and clear its open flag.
    pub(super) fn close_save_copy_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.manual_save_dialog_open {
            self.manual_save_dialog_open = false;
            window.close_dialog(cx);
            cx.notify();
        }
    }

    /// Close the "Restore backup" modal and clear its state unless a restore
    /// is actively running.
    pub(crate) fn close_restore_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.restoring {
            return;
        }
        if self.restore_dialog_open {
            self.restore_dialog_open = false;
            self.chosen = None;
            self.paths = RestorePaths::default();
            window.close_dialog(cx);
            cx.notify();
        }
    }

    #[cfg(test)]
    pub(crate) fn set_included_open_for_test(&mut self, open: bool, cx: &mut Context<Self>) {
        self.included_open = open;
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn sync_panel_for_test(&self) -> Entity<SyncPanel> {
        self.sync.clone()
    }

    /// Read the backup folder off the UI thread.
    pub(super) fn list(&mut self, cx: &mut Context<Self>) {
        let b = backend(cx);
        let task = irori_ui::state::run_infallible(cx, async move {
            let b2 = b.clone();
            b.spawn_blocking(move || {
                let folder = b2.backup_status().folder;
                (b2.scheduled_backups(), folder.is_dir())
            })
            .await
        });
        cx.spawn(async move |this, cx| {
            let Some(Ok((listed, folder_exists))) = task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.listed = listed;
                this.folder_exists = folder_exists;
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn update_prefs(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut BackupPrefs),
    ) {
        backend(cx).settings.update_app(|s| f(&mut s.backups));
        cx.notify();
    }

    /// Back up into the backup folder now.
    pub(super) fn back_up_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.backing_up {
            return;
        }
        self.backing_up = true;
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.back_up_now().await });
        let view = cx.entity().downgrade();
        window
            .spawn(cx, async move |cx| {
                let result = task.await;
                let _ = view.update(cx, |this, cx| {
                    this.backing_up = false;
                    this.list(cx);
                });
                report(
                    cx,
                    result.map(|_| t("settings.backup.backed_up")),
                    "settings.backup.save_failed",
                );
            })
            .detach();
    }

    pub(super) fn pick_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t("settings.backup.choose_folder_prompt")),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(p) = paths.into_iter().next()
            {
                let _ = this.update(cx, |this, cx| {
                    let folder = p.to_string_lossy().into_owned();
                    this.update_prefs(cx, |b| b.folder = folder);
                    this.list(cx);
                });
            }
        })
        .detach();
    }

    /// Estimate Wine/Proton prefix count and size off the UI thread.
    pub(super) fn load_prefixes_estimate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if cfg!(windows) {
            return;
        }
        self.prefixes_estimate = None;
        let b = backend(cx);
        let task =
            irori_ui::state::run_infallible(cx, async move { b.estimate_library_prefixes().await });
        cx.spawn_in(window, async move |this, cx| {
            let Some(est) = task.await else {
                return;
            };
            if let Err(e) = this.update(cx, |this, cx| {
                this.prefixes_estimate = Some(est);
                if est.count == 0 {
                    this.include_wine_prefixes = false;
                }
                cx.notify();
            }) {
                tracing::debug!("prefix estimate dropped after panel closed: {e:#}");
            }
        })
        .detach();
    }

    /// Ask where to save a standalone backup file, then write it.
    pub(super) fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let parts = self.parts;
        let include_prefixes = !cfg!(windows) && self.include_wine_prefixes;
        let ext = if include_prefixes { "tar.zst" } else { "json" };
        let name = format!("irori-backup-{}.{ext}", today());
        let rx = cx.prompt_for_new_path(&start_dir(), Some(&name));
        let view = cx.entity().downgrade();
        window
            .spawn(cx, async move |cx| {
                let Ok(Ok(Some(path))) = rx.await else { return };
                let _ = view.update(cx, |this, cx| {
                    this.saving = true;
                    cx.notify();
                });
                let result = if include_prefixes {
                    let task = cx.update(|_, cx| {
                        let b = backend(cx);
                        irori_ui::run(cx, async move {
                            b.start_write_backup_bundle(path, parts).await.map(|_| ())
                        })
                    });
                    match task {
                        Ok(task) => task.await,
                        Err(e) => Err(e),
                    }
                } else {
                    run_backend(cx, move |b| b.write_backup(&path, parts)).await
                };
                let _ = view.update(cx, |this, cx| {
                    this.saving = false;
                    cx.notify();
                });
                if result.is_ok() {
                    let should_close = view
                        .update(cx, |this, cx| {
                            let open = this.manual_save_dialog_open;
                            this.manual_save_dialog_open = false;
                            cx.notify();
                            open
                        })
                        .unwrap_or(false);
                    if should_close {
                        let _ = cx.update(|window, cx| window.close_dialog(cx));
                    }
                }
                let ok_msg = if include_prefixes {
                    t("settings.backup.bundle_started")
                } else {
                    t("settings.backup.saved")
                };
                report(cx, result.map(|()| ok_msg), "settings.backup.save_failed");
            })
            .detach();
    }

    /// Ask for a backup file and read it, ready to restore inline.
    pub(super) fn choose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t("settings.backup.choose_prompt")),
        });
        let view = cx.entity().downgrade();
        window
            .spawn(cx, async move |cx| {
                let Ok(Ok(Some(mut paths))) = rx.await else {
                    return;
                };
                let Some(path) = paths.pop() else { return };
                load(view, path, cx).await;
            })
            .detach();
    }

    /// Read a backup from the list and open the Restore dialog.
    pub(super) fn choose_listed(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = cx.entity().downgrade();
        window
            .spawn(cx, async move |cx| load(view, path, cx).await)
            .detach();
    }

    /// Check the chosen backup's paths on this computer, with the folders
    /// the user found.
    pub(crate) fn plan_paths(&mut self, cx: &mut Context<Self>) {
        let Some((_, backup)) = self.chosen.clone() else {
            return;
        };
        let parts = self.restore_parts;
        let remaps = self.paths.remaps.clone();
        self.paths.automatic = backup.automatic_remaps();
        self.paths.checks = None;
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::state::run_infallible(cx, async move {
            b.plan_restore(&backup, parts, &remaps).await
        });
        cx.spawn(async move |this, cx| {
            let Some(checks) = task.await else { return };
            let _ = this.update(cx, |this, cx| {
                this.paths.checks = Some(checks);
                cx.notify();
            });
        })
        .detach();
    }

    /// Confirm before overwriting Settings, Per-game settings, or Wine prefixes, then restore.
    pub(super) fn request_restore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let wants_prefixes = !cfg!(windows)
            && self.restore_wine_prefixes
            && self
                .chosen
                .as_ref()
                .is_some_and(|(_, b)| b.has_wine_prefixes());
        if self.restoring || (!self.restore_parts.any() && !wants_prefixes) || self.chosen.is_none()
        {
            return;
        }
        let wants_settings = self.restore_parts.settings || self.restore_parts.game_settings;
        if wants_settings || wants_prefixes {
            let (title, description) = match (wants_settings, wants_prefixes) {
                (true, true) => (
                    t("settings.backup.restore_confirm_all_title"),
                    t("settings.backup.restore_confirm_all_description"),
                ),
                (false, true) => (
                    t("settings.backup.restore_confirm_prefixes_title"),
                    t("settings.backup.restore_confirm_prefixes_description"),
                ),
                (true, false) => (
                    t("settings.backup.restore_confirm_title"),
                    t("settings.backup.restore_confirm_description"),
                ),
                (false, false) => unreachable!(),
            };
            let weak = cx.entity().downgrade();
            open_confirm_dialog(
                ConfirmDialogSpec {
                    id_prefix: "backup-restore-overwrite",
                    icon: IconName::TriangleAlert,
                    title,
                    description,
                    confirm_label: t("settings.backup.restore_confirm_action"),
                    danger: true,
                },
                move |window, cx| {
                    let _ = weak.update(cx, |this, cx| this.restore(window, cx));
                },
                window,
                cx,
            );
        } else {
            self.restore(window, cx);
        }
    }

    /// Restore the chosen parts of the chosen backup. Bundled Wine prefixes
    /// run in the background (tracked in Downloads) so the dialog closes
    /// immediately instead of blocking the window during multi-GB extraction.
    pub(super) fn restore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((path, backup)) = self.chosen.clone() else {
            return;
        };
        if self.restoring {
            return;
        }
        self.restoring = true;
        window.refresh();
        cx.notify();
        let parts = self.restore_parts;
        let restore_prefixes =
            !cfg!(windows) && self.restore_wine_prefixes && backup.has_wine_prefixes();
        let remaps = self.paths.remaps.clone();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            let summary = if parts.any() {
                b.restore_backup_with(&backup, parts, &remaps).await?
            } else {
                irori_services::RestoreSummary::default()
            };
            let prefixes_started = if restore_prefixes {
                b.start_restore_bundle_prefixes(path.clone(), backup, remaps)
                    .await?
                    .is_some()
            } else {
                false
            };
            // Art saved beside an automatic backup comes back too.
            let art = b.clone();
            let _ = b
                .spawn_blocking(move || {
                    if let Err(e) = art.restore_backup_art(&path) {
                        tracing::warn!("restoring backed-up art: {e:#}");
                    }
                })
                .await;
            Ok((summary, prefixes_started))
        });
        let view = cx.entity().downgrade();
        window
            .spawn(cx, async move |cx| {
                let result = task.await;
                let _ = view.update_in(cx, |this, window, cx| {
                    this.restoring = false;
                    window.refresh();
                    cx.notify();
                });
                match result {
                    Ok((summary, prefixes_started)) => {
                        let should_close = clear_choice(&view, cx);
                        let details = crate::restore_paths::restored_details(&summary);
                        let _ = cx.update(|window, cx| {
                            if should_close {
                                window.close_dialog(cx);
                            }
                            if parts.any() {
                                let note = match details {
                                    Some(details) => Notification::success(details)
                                        .title(t("settings.backup.restored")),
                                    None => Notification::success(t("settings.backup.restored")),
                                };
                                window.push_notification(note, cx);
                            }
                            if prefixes_started {
                                window.push_notification(
                                    Notification::info(t(
                                        "settings.backup.prefixes_restore_started",
                                    ))
                                    .title(t("settings.backup.prefixes_restore_started_title")),
                                    cx,
                                );
                            }
                        });
                    }
                    Err(e) => report::<SharedString>(cx, Err(e), "settings.backup.restore_failed"),
                }
            })
            .detach();
    }

    /// Ask where to save the game list, then write it.
    pub(super) fn export(
        &mut self,
        format: ExportFormat,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ext = match format {
            ExportFormat::Csv => "csv",
            ExportFormat::Json => "json",
        };
        let name = format!("irori-games-{}.{ext}", today());
        let rx = cx.prompt_for_new_path(&start_dir(), Some(&name));
        window
            .spawn(cx, async move |cx| {
                let Ok(Ok(Some(path))) = rx.await else { return };
                let result = run_backend(cx, move |b| b.export_games(&path, format)).await;
                report(
                    cx,
                    result
                        .map(|n| t_args("settings.backup.exported", &[("count", &n.to_string())])),
                    "settings.backup.export_failed",
                );
            })
            .detach();
    }
}

impl Render for BackupPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.language.changed() {
            cx.defer_in(window, |this, window, cx| {
                this.retranslate_saves_controls(window, cx);
            });
        }
        let body = match self.tab {
            BackupTab::Saves => self.render_saves_tab(cx).into_any_element(),
            BackupTab::Library => self.render_library_tab(cx).into_any_element(),
            BackupTab::Sync => self.sync.clone().into_any_element(),
        };

        v_flex()
            .w_full()
            .gap_3()
            .child(self.render_tab_cards(cx))
            .child(body)
    }
}
