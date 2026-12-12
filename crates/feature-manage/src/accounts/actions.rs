//! Account refresh, sign-out, disconnect, and Xbox market actions for `AccountsView`.

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::{Context, Focusable as _, PathPromptOptions, Window};
use irori_core::{Runner, StoreAccount};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use crate::common::{backend_op, notify_error, notify_success};

use super::AccountsView;
use super::importers::{self, ExternalLauncher};
use super::model::{
    AccountSection, STORE_WIDE, SourceSelection, account_name, classify_card, reordered_after_drop,
    reordered_after_shift, store_cards, store_priority_rank,
};

impl AccountsView {
    pub(super) fn sync_xbox_market(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .xbox_market
            .read(cx)
            .focus_handle(cx)
            .is_focused(window)
        {
            return;
        }
        let current = models(cx).settings.read(cx).app.xbox_market.clone();
        if self.xbox_market.read(cx).value().as_ref() != current {
            self.xbox_market
                .update(cx, |s, cx| s.set_value(current, window, cx));
        }
    }

    pub(super) fn commit_xbox_market(&self, window: &mut Window, cx: &mut Context<Self>) {
        let next = self
            .xbox_market
            .read(cx)
            .value()
            .trim()
            .to_ascii_uppercase();
        if self.xbox_market.read(cx).value().as_ref() != next {
            self.xbox_market
                .update(cx, |s, cx| s.set_value(next.clone(), window, cx));
        }
        if models(cx).settings.read(cx).app.xbox_market != next {
            backend_op(cx, move |b| b.settings.update_app(|s| s.xbox_market = next));
        }
    }

    pub(super) fn rebuild(&mut self, cx: &mut Context<Self>) {
        let cards = store_cards(cx);
        let online = models(cx).accounts.read(cx).online;
        #[cfg(target_os = "linux")]
        let xbox_live_changed = {
            let next = crate::launchers::launchers_store(cx)
                .map(|s| s.xbox_account_status())
                .unwrap_or_default();
            let changed = next != self.xbox_live;
            self.xbox_live = next;
            changed
        };
        #[cfg(not(target_os = "linux"))]
        let xbox_live_changed = false;
        super::detail::aurelia_session::sync_session_from_store(&self.aurelia_ops, cx);
        if cards != self.cards || online != self.online || xbox_live_changed {
            self.cards = cards;
            self.online = online;
            self.ensure_valid_selection(cx);
            cx.notify();
        }
    }

    pub(super) fn ensure_valid_selection(&mut self, cx: &mut Context<Self>) {
        let valid = match self.selected {
            Some(SourceSelection::Store(r)) => self.cards.iter().any(|c| c.runner == r),
            Some(SourceSelection::Importer(_) | SourceSelection::Romm) => true,
            Some(SourceSelection::WineLauncher(_)) => self.launchers.is_some(),
            None => false,
        };
        if valid {
            return;
        }
        let priority = models(cx)
            .settings
            .read(cx)
            .app
            .ui
            .effective_store_priority();
        let next = self
            .cards
            .iter()
            .filter(|c| classify_card(c) == AccountSection::Connected)
            .min_by_key(|c| store_priority_rank(&priority, c.runner))
            .or_else(|| {
                self.cards
                    .iter()
                    .find(|c| classify_card(c) == AccountSection::Available)
            })
            .or_else(|| self.cards.first())
            .map(|c| SourceSelection::Store(c.runner));
        if let Some(sel) = next {
            self.select_source(sel, cx);
        }
    }

    pub(super) fn select_source(&mut self, selection: SourceSelection, cx: &mut Context<Self>) {
        self.selected = Some(selection);
        self.hidden_open = false;
        if let Some(launchers) = &self.launchers {
            let focused = match selection {
                SourceSelection::WineLauncher(kind) => Some(kind),
                _ => None,
            };
            launchers.update(cx, |l, cx| l.set_focused(focused, cx));
        }
        cx.notify();
    }

    pub(super) fn probe_importers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = models(cx).settings.read(cx).app.launcher_paths.clone();
        let task = irori_ui::run(cx, async move {
            irori_core::task::spawn_blocking(move || importers::probe_all(&paths))
                .await
                .map_err(anyhow::Error::from)
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(results) = task.await {
                let _ = this.update(cx, |this, cx| {
                    this.importers = results;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Pick a custom data folder for an external launcher importer (e.g. a
    /// portable install or config stored on another disk).
    pub(super) fn pick_importer_folder(
        &mut self,
        launcher: ExternalLauncher,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t_args(
                "manage.importers.folder_prompt",
                &[("launcher", launcher.display_name())],
            )),
        });
        let b = backend(cx);
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(folder) = paths.into_iter().next() else {
                return;
            };
            let validated = b
                .spawn_blocking(move || launcher.validate_custom_folder(&folder))
                .await
                .ok()
                .flatten();
            let _ = this.update_in(cx, |this, window, cx| match validated {
                Some(resolved) => {
                    let id = launcher.id();
                    let folder_str = resolved.to_string_lossy().into_owned();
                    backend_op(cx, move |b| {
                        b.settings.update_app(|s| {
                            s.launcher_paths.set_for_id(id, Some(folder_str.clone()));
                        });
                    });
                    notify_success(
                        t_args(
                            "manage.importers.folder_saved",
                            &[("launcher", launcher.display_name())],
                        ),
                        window,
                        cx,
                    );
                    this.probe_importers(window, cx);
                }
                None => {
                    notify_error(
                        t_args(
                            "manage.importers.folder_invalid",
                            &[("launcher", launcher.display_name())],
                        ),
                        &anyhow::anyhow!(""),
                        window,
                        cx,
                    );
                }
            });
        })
        .detach();
    }

    /// Clear a custom data folder override for an external launcher, returning
    /// to automatic detection.
    pub(super) fn reset_importer_folder(
        &mut self,
        launcher: ExternalLauncher,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = launcher.id();
        backend_op(cx, move |b| {
            b.settings.update_app(|s| {
                s.launcher_paths.set_for_id(id, None);
            });
        });
        notify_success(
            t_args(
                "manage.importers.folder_reset",
                &[("launcher", launcher.display_name())],
            ),
            window,
            cx,
        );
        self.probe_importers(window, cx);
    }

    fn connected_runners_ordered(&self, priority: &[Runner]) -> Vec<Runner> {
        let mut connected: Vec<Runner> = self
            .cards
            .iter()
            .filter(|c| classify_card(c) == AccountSection::Connected)
            .map(|c| c.runner)
            .collect();
        irori_core::util::sort_by_key(&mut connected, |&r| store_priority_rank(priority, r));
        connected
    }

    /// Reorder connected stores after dropping `from` onto `to` in the rail.
    pub(crate) fn drop_connected_store(
        &mut self,
        from: Runner,
        to: Runner,
        cx: &mut Context<Self>,
    ) {
        let full = models(cx)
            .settings
            .read(cx)
            .app
            .ui
            .effective_store_priority();
        let visible = self.connected_runners_ordered(&full);
        let Some(next) = reordered_after_drop(&full, &visible, from, to) else {
            return;
        };
        backend_op(cx, move |b| {
            b.settings.update_app(|s| s.ui.set_store_priority(next));
        });
    }

    /// Shift `runner` by `delta` (`-1` up, `+1` down) among connected stores.
    pub(super) fn shift_connected_store(
        &mut self,
        runner: Runner,
        delta: isize,
        cx: &mut Context<Self>,
    ) {
        let full = models(cx)
            .settings
            .read(cx)
            .app
            .ui
            .effective_store_priority();
        let visible = self.connected_runners_ordered(&full);
        let Some(next) = reordered_after_shift(&full, &visible, runner, delta) else {
            return;
        };
        backend_op(cx, move |b| {
            b.settings.update_app(|s| s.ui.set_store_priority(next));
        });
    }

    /// Move `runner` to the top of connected stores (highest copy priority).
    pub(super) fn move_connected_store_to_top(&mut self, runner: Runner, cx: &mut Context<Self>) {
        let full = models(cx)
            .settings
            .read(cx)
            .app
            .ui
            .effective_store_priority();
        let visible = self.connected_runners_ordered(&full);
        let Some(&first) = visible.first() else {
            return;
        };
        let Some(next) = reordered_after_drop(&full, &visible, runner, first) else {
            return;
        };
        backend_op(cx, move |b| {
            b.settings.update_app(|s| s.ui.set_store_priority(next));
        });
    }

    /// Clear custom store priority back to Irori's default order.
    pub(super) fn reset_store_priority(&mut self, cx: &mut Context<Self>) {
        backend_op(cx, move |b| {
            b.settings.update_app(|s| s.ui.reset_store_priority());
        });
    }

    /// Issue #479: set or clear the default account for `runner`.
    pub(super) fn set_store_default_account(
        &mut self,
        runner: Runner,
        account_id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let key = runner.id().to_string();
        backend_op(cx, move |b| {
            b.settings.update_app(|s| match &account_id {
                Some(id) => {
                    s.store_default_accounts.insert(key.clone(), id.clone());
                }
                None => {
                    s.store_default_accounts.remove(&key);
                }
            });
            b.bus.emit(irori_core::Event::AccountChanged(runner));
            b.bus.emit(irori_core::Event::LibraryChanged(runner));
        });
    }

    /// Pick a custom default install folder for `runner`.
    pub(super) fn pick_install_folder(
        &mut self,
        runner: Runner,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t_args(
                "manage.accounts.folder.custom_source",
                &[("store", runner.store_name())],
            )),
        });
        cx.spawn_in(window, async move |_this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(folder) = paths.into_iter().next() else {
                return;
            };
            let folder_str = folder.to_string_lossy().into_owned();
            let key = runner.id().to_string();
            let _ = cx.update(|_, cx| {
                backend_op(cx, move |b| {
                    b.settings.update_app(|s| {
                        s.store_install_folders
                            .insert(key.clone(), folder_str.clone());
                    });
                });
            });
        })
        .detach();
    }

    /// Clear custom install folder override for `runner`, falling back to global default.
    pub(super) fn reset_install_folder(&mut self, runner: Runner, cx: &mut Context<Self>) {
        let key = runner.id().to_string();
        backend_op(cx, move |b| {
            b.settings.update_app(|s| {
                s.store_install_folders.remove(&key);
            });
        });
    }

    /// Trigger a one-click import from an external launcher.
    pub(super) fn run_importer(
        &mut self,
        launcher: ExternalLauncher,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.importing.insert(launcher) {
            return;
        }
        cx.notify();
        let task = launcher.run_import(cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.importing.remove(&launcher);
                match result {
                    Ok(count) if count > 0 => {
                        notify_success(
                            t_args(
                                "manage.importers.imported_summary",
                                &[
                                    ("count", &count.to_string()),
                                    ("launcher", launcher.short_name()),
                                ],
                            ),
                            window,
                            cx,
                        );
                    }
                    Ok(_) => {
                        notify_success(
                            t_args(
                                "manage.importers.nothing_new",
                                &[("launcher", launcher.short_name())],
                            ),
                            window,
                            cx,
                        );
                    }
                    Err(e) => {
                        notify_error(
                            t_args(
                                "manage.importers.failed",
                                &[("launcher", launcher.short_name())],
                            ),
                            &e,
                            window,
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Toggle 15-minute background auto-sync for an external launcher.
    pub(super) fn toggle_importer_auto_sync(
        &mut self,
        launcher: ExternalLauncher,
        on: bool,
        cx: &mut Context<Self>,
    ) {
        backend_op(cx, move |b| {
            b.settings.update_app(|s| launcher.set_auto_sync(s, on));
        });
    }

    /// Refresh every connected store in one action.
    pub(crate) fn refresh_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.syncing_all || !self.online {
            return;
        }
        self.syncing_all = true;
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            b.refresh_all(true).await;
            Ok(())
        });
        cx.spawn_in(window, async move |this, cx| {
            let _ = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.syncing_all = false;
                notify_success(t("manage.accounts.synced_all"), window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Refresh one account (`slot`), or the whole store for [`STORE_WIDE`].
    pub(super) fn refresh(
        &mut self,
        runner: Runner,
        slot: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = (runner, slot.clone());
        if !self.refreshing.insert(key.clone()) {
            return;
        }
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            if slot == STORE_WIDE {
                b.refresh_store(runner, true).await?;
            } else {
                b.refresh_account(runner, &slot, true).await?;
            }
            b.refresh_updates().await;
            Ok(())
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.refreshing.remove(&key);
                if let Err(e) = result {
                    notify_error(
                        t_args(
                            "manage.accounts.refresh_failed",
                            &[("store", runner.store_name())],
                        ),
                        &e,
                        window,
                        cx,
                    );
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Ask before logging out of `account`; with several accounts, name it.
    pub(super) fn confirm_logout(
        &mut self,
        runner: Runner,
        account: StoreAccount,
        several: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = cx.entity().downgrade();
        let store = runner.store_name();
        let name = account_name(&account);
        let title = if several {
            t_args(
                "manage.accounts.logout_account_confirm.title",
                &[("name", &name), ("store", store)],
            )
        } else {
            t_args("manage.accounts.logout_confirm.title", &[("store", store)])
        };
        let description = match account.installed {
            _ if runner.has_optional_account() => t_args(
                "manage.accounts.optional_logout_description",
                &[("store", store)],
            ),
            0 => t("manage.accounts.logout_confirm.description"),
            1 if several => t("manage.accounts.logout_account_confirm.installed_one"),
            n if several => t_args(
                "manage.accounts.logout_account_confirm.installed_other",
                &[("count", &n.to_string())],
            ),
            _ => t("manage.accounts.logout_confirm.description"),
        };
        let slot = account.slot.clone();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let view = view.clone();
            let slot = slot.clone();
            let name = name.clone();
            alert
                .confirm()
                .title(title.clone())
                .description(description.clone())
                .ok_text(t("manage.accounts.logout_confirm.ok"))
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    let (slot, name) = (slot.clone(), several.then(|| name.clone()));
                    let _ = view.update(cx, |this, cx| this.logout(runner, slot, name, window, cx));
                    true
                })
        });
    }

    /// Log out of the account in `slot`; `name` names it in the outcome.
    pub(super) fn logout(
        &mut self,
        runner: Runner,
        slot: String,
        name: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(store) = backend(cx).store(runner) else {
            return;
        };
        let key = (runner, slot.clone());
        if !self.logging_out.insert(key.clone()) {
            return;
        }
        cx.notify();
        let task = irori_ui::run(cx, async move { store.account_logout(&slot).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.logging_out.remove(&key);
                let store = runner.store_name();
                match result {
                    Ok(()) => {
                        backend(cx).forget_expired_login(runner);
                        let message = match &name {
                            Some(name) => t_args(
                                "manage.accounts.logged_out_account",
                                &[("name", name), ("store", store)],
                            ),
                            None => t_args("manage.accounts.logged_out", &[("store", store)]),
                        };
                        notify_success(message, window, cx);
                        irori_ui::models::refresh_library(false, cx);
                    }
                    Err(e) => notify_error(
                        t_args(
                            "manage.accounts.logout_failed",
                            &[("store", runner.store_name())],
                        ),
                        &e,
                        window,
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Ask before disconnecting a store (all accounts + local detection/cookies).
    pub(super) fn confirm_disconnect(
        &mut self,
        runner: Runner,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = cx.entity().downgrade();
        let store = runner.store_name();
        let title = t_args(
            "manage.accounts.disconnect_confirm.title",
            &[("store", store)],
        );
        let description = if runner == Runner::Steam {
            t("manage.accounts.disconnect_steam_confirm.description")
        } else {
            t_args(
                "manage.accounts.disconnect_confirm.description",
                &[("store", store)],
            )
        };
        window.open_alert_dialog(cx, move |alert, _, _| {
            let view = view.clone();
            alert
                .confirm()
                .title(title.clone())
                .description(description.clone())
                .ok_text(t("manage.accounts.disconnect"))
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    let _ = view.update(cx, |this, cx| this.disconnect(runner, window, cx));
                    true
                })
        });
    }

    /// Disconnect a single store and return it to "Add a store".
    pub(crate) fn disconnect(
        &mut self,
        runner: Runner,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.disconnecting.insert(runner) {
            return;
        }
        cx.notify();
        let b = backend(cx);
        #[cfg(target_os = "linux")]
        let launchers = (runner == Runner::Xbox)
            .then(|| crate::launchers::launchers_store(cx))
            .flatten();
        let task = irori_ui::run(cx, async move {
            b.disconnect_store(runner).await?;
            #[cfg(target_os = "linux")]
            if let Some(store) = launchers
                && store.has_xbox_account()
            {
                irori_core::Store::logout(store.as_ref()).await?;
            }
            Ok(())
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.disconnecting.remove(&runner);
                match result {
                    Ok(()) => notify_success(
                        t_args(
                            "manage.accounts.disconnected",
                            &[("store", runner.store_name())],
                        ),
                        window,
                        cx,
                    ),
                    Err(e) => notify_error(
                        t_args(
                            "manage.accounts.disconnect_failed",
                            &[("store", runner.store_name())],
                        ),
                        &e,
                        window,
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Ask before disconnecting every connected store.
    pub(crate) fn confirm_disconnect_all(
        &mut self,
        runners: Vec<Runner>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if runners.is_empty() || self.disconnecting_all {
            return;
        }
        let view = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let view = view.clone();
            let runners = runners.clone();
            alert
                .confirm()
                .title(t("manage.accounts.disconnect_all_confirm.title"))
                .description(t("manage.accounts.disconnect_all_confirm.description"))
                .ok_text(t("manage.accounts.disconnect_all"))
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    let runners = runners.clone();
                    let _ = view.update(cx, |this, cx| this.disconnect_all(runners, window, cx));
                    true
                })
        });
    }

    /// Disconnect every store in `runners` and return them to "Add a store".
    pub(crate) fn disconnect_all(
        &mut self,
        runners: Vec<Runner>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if runners.is_empty() || self.disconnecting_all {
            return;
        }
        self.disconnecting_all = true;
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.disconnect_all_stores(&runners).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.disconnecting_all = false;
                match result {
                    Ok(()) => notify_success(t("manage.accounts.disconnected_all"), window, cx),
                    Err(e) => {
                        notify_error(t("manage.accounts.disconnect_all_failed"), &e, window, cx)
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    #[cfg(target_os = "linux")]
    pub(super) fn xbox_live_sign_out(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(store) = crate::launchers::launchers_store(cx) else {
            return;
        };
        if self.xbox_live_signing_out {
            return;
        }
        self.xbox_live_signing_out = true;
        cx.notify();
        let task = irori_ui::run(cx, async move {
            irori_core::Store::logout(store.as_ref()).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.xbox_live_signing_out = false;
                if let Err(e) = result {
                    notify_error(
                        t("manage.launchers.xbox.account.sign_out_failed"),
                        &e,
                        window,
                        cx,
                    );
                }
                this.rebuild(cx);
            });
        })
        .detach();
    }
}
