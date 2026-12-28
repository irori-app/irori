//! User-triggered install, toggle, upgrade review, kill-switch reset, pack
//! activation, and uninstall actions for [`AddonsView`].

use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::{Context, PathPromptOptions, Window};
use irori_extensions::InstalledExtensionInfo;
use irori_packs::InstalledPack;
use irori_ui::backend;
use irori_ui::components::{ConfirmModalSpec, open_confirm_modal};
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::extensions_port;
use irori_ui::toast::{notify_error, notify_success, notify_warning};

use crate::consent_modal::{ConsentMode, open_consent_modal};
use crate::diagnostics::LocalPackImportOutcome;
use crate::ops::{self, ToggleOutcome};

use super::AddonsView;

impl AddonsView {
    pub(super) fn pick_local_archive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t("settings.addons.picker.archive_prompt")),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let update_res = this.update_in(cx, |this, window, cx| {
                this.install_local_path(path, window, cx);
            });
            if let Err(e) = update_res {
                tracing::debug!("addons view dropped before archive install: {e:#}");
            }
        })
        .detach();
    }

    pub(super) fn pick_local_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t("settings.addons.picker.folder_prompt")),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let update_res = this.update_in(cx, |this, window, cx| {
                this.install_local_path(path, window, cx);
            });
            if let Err(e) = update_res {
                tracing::debug!("addons view dropped before folder install: {e:#}");
            }
        })
        .detach();
    }

    /// Route a local file or folder through the same review as Appearance.
    pub fn install_local_path(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let weak = cx.entity().downgrade();
        crate::local_import::start(
            path,
            Some(Rc::new(move |source, w, cx| {
                if let Err(e) = weak.update(cx, |this, cx| this.inspect_extension(source, w, cx)) {
                    tracing::debug!("addons view dropped before extension inspection: {e:#}");
                }
            })),
            Rc::new(move |result, w, cx| match result {
                Ok(LocalPackImportOutcome::Installed(pack)) => {
                    notify_success(
                        t_args(
                            "settings.addons.toast.pack_installed",
                            &[(
                                "name",
                                pack.manifest.localized_name(&irori_ui::i18n::language()),
                            )],
                        ),
                        w,
                        cx,
                    );
                    crate::view::notify_inventory_changed(cx);
                }
                Ok(LocalPackImportOutcome::NeedsFixes {
                    pack_name, report, ..
                }) => {
                    if let Err(err) = report.into_result() {
                        notify_error(
                            t_args(
                                "settings.addons.packs.import_has_errors",
                                &[("name", &pack_name)],
                            ),
                            &err,
                            w,
                            cx,
                        );
                    }
                }
                Err(e) => notify_error(t("settings.addons.toast.install_failed"), &e, w, cx),
            }),
            window,
            cx,
        );
    }

    fn inspect_extension(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let task = irori_ui::run(cx, ops::inspect_extension_source(path, b));
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let update_res = this.update_in(cx, |this, window, cx| match res {
                Ok(candidate) => {
                    let report = candidate.report.clone();
                    let mode = if candidate.is_upgrade {
                        ConsentMode::Upgrade
                    } else {
                        ConsentMode::Install
                    };
                    let on_done = this.reload_callback(cx);
                    let cleanup_cand = candidate.clone();
                    open_consent_modal(
                        report,
                        mode,
                        Rc::new(move |window, cx| {
                            let b = backend(cx);
                            let port = extensions_port(cx);
                            let cand = candidate.clone();
                            let on_done = Rc::clone(&on_done);
                            let install_task = irori_ui::run(
                                cx,
                                ops::approve_and_install_extension(cand, b, port),
                            );
                            window
                                .spawn(cx, async move |cx| {
                                    let res = install_task.await;
                                    let done = cx.update(|window, cx| match res {
                                        Ok(grant) => {
                                            notify_success(
                                                t_args(
                                                    "settings.addons.toast.ext_installed",
                                                    &[("id", &grant.ext_id)],
                                                ),
                                                window,
                                                cx,
                                            );
                                            on_done(window, cx);
                                        }
                                        Err(e) => notify_error(
                                            t("settings.addons.toast.install_failed"),
                                            &e,
                                            window,
                                            cx,
                                        ),
                                    });
                                    if let Err(e) = done {
                                        tracing::debug!("window closed after ext install: {e:#}");
                                    }
                                })
                                .detach();
                        }),
                        Some(Rc::new(move |_, cx| {
                            let cand = cleanup_cand.clone();
                            backend(cx).spawn_blocking_erased(Box::new(move || cand.cleanup()));
                        })),
                        window,
                        cx,
                    );
                }
                Err(e) => {
                    notify_error(t("settings.addons.toast.install_failed"), &e, window, cx);
                }
            });
            if let Err(e) = update_res {
                tracing::debug!("addons view dropped before consent modal: {e:#}");
            }
        })
        .detach();
    }

    pub(super) fn toggle_extension(
        &mut self,
        ext: &InstalledExtensionInfo,
        enable: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy_id.is_some() {
            return;
        }
        let ext_id = ext.manifest.id.clone();
        let name = ext.manifest.name.clone();
        let is_store = ext.manifest.permissions.store_adapter;
        self.busy_id = Some(ext_id.clone());
        cx.notify();

        let b = backend(cx);
        let port = extensions_port(cx);
        let task = irori_ui::run(cx, ops::toggle_extension(ext_id, enable, is_store, b, port));
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let update_res = this.update_in(cx, |this, window, cx| {
                this.busy_id = None;
                match res {
                    Ok(ToggleOutcome::Enabled) => notify_success(
                        t_args("settings.addons.toast.ext_enabled", &[("name", &name)]),
                        window,
                        cx,
                    ),
                    Ok(ToggleOutcome::Disabled) => notify_success(
                        t_args("settings.addons.toast.ext_disabled", &[("name", &name)]),
                        window,
                        cx,
                    ),
                    Ok(ToggleOutcome::DeferredRunningGames(games)) => notify_warning(
                        t_args(
                            "settings.addons.toast.deferred_running",
                            &[("name", &name), ("games", &games.join(", "))],
                        ),
                        window,
                        cx,
                    ),
                    Err(e) => {
                        notify_error(t("settings.addons.toast.toggle_failed"), &e, window, cx);
                    }
                }
                this.refresh_snapshot(window, cx);
            });
            if let Err(e) = update_res {
                tracing::debug!("addons view dropped after toggle: {e:#}");
            }
        })
        .detach();
    }

    pub(super) fn reset_kill_switch(
        &mut self,
        ext: &InstalledExtensionInfo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ext_id = ext.manifest.id.clone();
        let name = ext.manifest.name.clone();
        let is_store = ext.manifest.permissions.store_adapter;
        let b = backend(cx);
        let port = extensions_port(cx);
        let task = irori_ui::run(cx, ops::reset_kill_switch(ext_id, is_store, b, port));
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let update_res = this.update_in(cx, |this, window, cx| {
                match res {
                    Ok(()) => notify_success(
                        t_args(
                            "settings.addons.toast.kill_switch_reset",
                            &[("name", &name)],
                        ),
                        window,
                        cx,
                    ),
                    Err(e) => {
                        notify_error(t("settings.addons.toast.toggle_failed"), &e, window, cx);
                    }
                }
                this.refresh_snapshot(window, cx);
            });
            if let Err(e) = update_res {
                tracing::debug!("addons view dropped after kill-switch reset: {e:#}");
            }
        })
        .detach();
    }

    pub(super) fn review_pending_upgrade(
        &mut self,
        ext: &InstalledExtensionInfo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(report) = ext.pending_upgrade.clone() else {
            return;
        };
        let ext_id = ext.manifest.id.clone();
        let is_store = ext.manifest.permissions.store_adapter;
        let is_enabled = ext.enabled;
        let on_done = self.reload_callback(cx);

        open_consent_modal(
            report,
            ConsentMode::Upgrade,
            Rc::new(move |window, cx| {
                let b = backend(cx);
                let port = extensions_port(cx);
                let id = ext_id.clone();
                let on_done = Rc::clone(&on_done);
                let task = irori_ui::run(
                    cx,
                    ops::resolve_pending_upgrade(id, true, is_store, is_enabled, b, port),
                );
                window
                    .spawn(cx, async move |cx| {
                        let res = task.await;
                        let done = cx.update(|window, cx| match res {
                            Ok(()) => {
                                notify_success(
                                    t("settings.addons.toast.upgrade_applied"),
                                    window,
                                    cx,
                                );
                                on_done(window, cx);
                            }
                            Err(e) => notify_error(
                                t("settings.addons.toast.install_failed"),
                                &e,
                                window,
                                cx,
                            ),
                        });
                        if let Err(e) = done {
                            tracing::debug!("window closed after upgrade approve: {e:#}");
                        }
                    })
                    .detach();
            }),
            None,
            window,
            cx,
        );
    }

    pub(super) fn confirm_uninstall_extension(
        &mut self,
        ext: &InstalledExtensionInfo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ext_id = ext.manifest.id.clone();
        let name = ext.manifest.name.clone();
        let is_store = ext.manifest.permissions.store_adapter;
        let on_done = self.reload_callback(cx);
        open_confirm_modal(
            ConfirmModalSpec::new(
                "addon-uninstall-ext",
                IconName::Trash,
                t_args("settings.addons.uninstall_ext.title", &[("name", &name)]),
                t("settings.addons.uninstall_ext.body"),
                t("settings.addons.action.cancel"),
                t("settings.addons.action.uninstall"),
            )
            .danger(true),
            Rc::new(move |window, cx| {
                let b = backend(cx);
                let id = ext_id.clone();
                let name = name.clone();
                let on_done = Rc::clone(&on_done);
                let task = irori_ui::run(cx, ops::uninstall_extension(id, is_store, b));
                window
                    .spawn(cx, async move |cx| {
                        let res = task.await;
                        let done = cx.update(|window, cx| {
                            match res {
                                Ok(ToggleOutcome::DeferredRunningGames(games)) => notify_warning(
                                    t_args(
                                        "settings.addons.toast.deferred_running",
                                        &[("name", &name), ("games", &games.join(", "))],
                                    ),
                                    window,
                                    cx,
                                ),
                                Ok(_) => notify_success(
                                    t_args(
                                        "settings.addons.toast.ext_uninstalled",
                                        &[("name", &name)],
                                    ),
                                    window,
                                    cx,
                                ),
                                Err(e) => notify_error(
                                    t("settings.addons.toast.uninstall_failed"),
                                    &e,
                                    window,
                                    cx,
                                ),
                            }
                            on_done(window, cx);
                        });
                        if let Err(e) = done {
                            tracing::debug!("window closed after ext uninstall: {e:#}");
                        }
                    })
                    .detach();
            }),
            window,
            cx,
        );
    }

    pub(super) fn apply_pack(
        &mut self,
        pack_id: String,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = backend(cx);
        let mut slots = b.settings.app().ui.pack_slots.clone();
        let Some(pack) = self
            .snapshot
            .packs
            .iter()
            .find(|p| p.manifest.id == pack_id)
        else {
            return;
        };
        irori_packs::composition::PrimarySelection::new(&pack.manifest).apply(&mut slots);
        crate::slots_prefs::apply_pack_slots_live(
            &b,
            irori_ui::hooks::pack_apply_callbacks(cx),
            slots,
            window,
            cx,
        );
        notify_success(
            t_args("settings.addons.toast.pack_applied", &[("name", &name)]),
            window,
            cx,
        );
        self.refresh_snapshot(window, cx);
    }

    pub(super) fn reset_active_pack(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        crate::slots_prefs::apply_pack_slots_live(
            &backend(cx),
            irori_ui::hooks::pack_apply_callbacks(cx),
            Default::default(),
            window,
            cx,
        );
        notify_success(t("settings.addons.toast.pack_reset"), window, cx);
        self.refresh_snapshot(window, cx);
    }

    pub(super) fn confirm_uninstall_pack(
        &mut self,
        pack: &InstalledPack,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pack_id = pack.manifest.id.clone();
        let name = pack.manifest.name.clone();
        let was_active = crate::state::manager_state::PackSlotKind::ALL
            .into_iter()
            .any(|slot| slot.explicit(&backend(cx).settings.app().ui.pack_slots) == Some(&pack_id));
        open_confirm_modal(
            ConfirmModalSpec::new(
                "addon-uninstall-pack",
                IconName::Trash,
                t_args("settings.addons.uninstall_pack.title", &[("name", &name)]),
                t("settings.addons.uninstall_pack.body"),
                t("settings.addons.action.cancel"),
                t("settings.addons.action.uninstall"),
            )
            .danger(true),
            Rc::new(move |window, cx| {
                let b = backend(cx);
                let id = pack_id.clone();
                let name = name.clone();
                let task = irori_ui::run(cx, ops::uninstall_pack(id, b));
                window
                    .spawn(cx, async move |cx| {
                        let res = task.await;
                        let done = cx.update(|window, cx| {
                            match res {
                                Ok(()) => {
                                    if was_active {
                                        let b = backend(cx);
                                        let slots = b.settings.app().ui.pack_slots.clone();
                                        crate::slots_prefs::apply_pack_slots_live(
                                            &b,
                                            irori_ui::hooks::pack_apply_callbacks(cx),
                                            slots,
                                            window,
                                            cx,
                                        );
                                    }
                                    notify_success(
                                        t_args(
                                            "settings.addons.toast.pack_uninstalled",
                                            &[("name", &name)],
                                        ),
                                        window,
                                        cx,
                                    );
                                }
                                Err(e) => notify_error(
                                    t("settings.addons.toast.uninstall_failed"),
                                    &e,
                                    window,
                                    cx,
                                ),
                            }
                            crate::view::notify_inventory_changed(cx);
                        });
                        if let Err(e) = done {
                            tracing::debug!("window closed after pack uninstall: {e:#}");
                        }
                    })
                    .detach();
            }),
            window,
            cx,
        );
    }
}
