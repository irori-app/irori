//! External desktop game launchers (Heroic, Lutris, Faugus Launcher, Bottles,
//! Playnite): background detection of their local data folders, custom folder
//! overrides, one-click import, and 15-minute background auto-sync toggles.

use std::collections::HashMap;
use std::path::Path;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::{App, SharedString, Task};
use irori_extras::launchers_detect::{self, ExternalLauncherKind, LauncherProbe};
use irori_settings_schema::{AppSettings, LauncherPaths};
use irori_ui::components::StoreLogo;
use irori_ui::i18n::t;

/// An external desktop game launcher Irori can import games from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum ExternalLauncher {
    Heroic,
    #[cfg_attr(
        not(target_os = "linux"),
        allow(dead_code, reason = "used only on Linux")
    )]
    Lutris,
    #[cfg_attr(
        not(target_os = "linux"),
        allow(dead_code, reason = "used only on Linux")
    )]
    Faugus,
    #[cfg_attr(
        not(target_os = "linux"),
        allow(dead_code, reason = "used only on Linux")
    )]
    Bottles,
    #[cfg_attr(not(windows), allow(dead_code, reason = "used only on Windows"))]
    Playnite,
    Itch,
    Scummvm,
}

/// Result of probing one external launcher on disk (computed off the UI thread).
pub(crate) type ImporterProbe = LauncherProbe;

impl ExternalLauncher {
    /// External launchers relevant to the current operating system.
    pub(crate) fn platform_all() -> &'static [ExternalLauncher] {
        #[cfg(target_os = "linux")]
        {
            &[
                ExternalLauncher::Heroic,
                ExternalLauncher::Lutris,
                ExternalLauncher::Faugus,
                ExternalLauncher::Bottles,
                ExternalLauncher::Itch,
                ExternalLauncher::Scummvm,
            ]
        }
        #[cfg(target_os = "windows")]
        {
            &[
                ExternalLauncher::Heroic,
                ExternalLauncher::Playnite,
                ExternalLauncher::Itch,
                ExternalLauncher::Scummvm,
            ]
        }
        #[cfg(not(any(target_os = "linux", target_os = "windows")))]
        {
            &[
                ExternalLauncher::Heroic,
                ExternalLauncher::Itch,
                ExternalLauncher::Scummvm,
            ]
        }
    }

    pub(crate) fn kind(self) -> ExternalLauncherKind {
        match self {
            ExternalLauncher::Heroic => ExternalLauncherKind::Heroic,
            ExternalLauncher::Lutris => ExternalLauncherKind::Lutris,
            ExternalLauncher::Faugus => ExternalLauncherKind::Faugus,
            ExternalLauncher::Bottles => ExternalLauncherKind::Bottles,
            ExternalLauncher::Playnite => ExternalLauncherKind::Playnite,
            ExternalLauncher::Itch => ExternalLauncherKind::Itch,
            ExternalLauncher::Scummvm => ExternalLauncherKind::Scummvm,
        }
    }

    pub(crate) fn id(self) -> &'static str {
        self.kind().id()
    }

    pub(crate) fn display_name(self) -> &'static str {
        self.kind().display_name()
    }

    pub(crate) fn short_name(self) -> &'static str {
        self.kind().short_name()
    }

    pub(crate) fn blurb(self) -> SharedString {
        match self {
            ExternalLauncher::Heroic => t("manage.importers.blurb.heroic"),
            ExternalLauncher::Lutris => t("manage.importers.blurb.lutris"),
            ExternalLauncher::Faugus => t("manage.importers.blurb.faugus"),
            ExternalLauncher::Bottles => t("manage.importers.blurb.bottles"),
            ExternalLauncher::Playnite => t("manage.importers.blurb.playnite"),
            ExternalLauncher::Itch => t("manage.importers.blurb.itch"),
            ExternalLauncher::Scummvm => t("manage.importers.blurb.scummvm"),
        }
    }

    pub(crate) fn icon(self) -> Icon {
        StoreLogo::of_importer(self.id())
            .map(StoreLogo::icon)
            .unwrap_or_else(|| Icon::new(IconName::FolderDown))
    }

    pub(crate) fn supports_auto_sync(self) -> bool {
        matches!(
            self,
            ExternalLauncher::Heroic
                | ExternalLauncher::Lutris
                | ExternalLauncher::Faugus
                | ExternalLauncher::Bottles
        )
    }

    pub(crate) fn auto_sync_enabled(self, app: &AppSettings) -> bool {
        match self {
            ExternalLauncher::Heroic => app.launcher_imports.heroic,
            ExternalLauncher::Lutris => app.launcher_imports.lutris,
            ExternalLauncher::Faugus => app.launcher_imports.faugus,
            ExternalLauncher::Bottles => app.launcher_imports.bottles,
            ExternalLauncher::Playnite | ExternalLauncher::Itch | ExternalLauncher::Scummvm => {
                false
            }
        }
    }

    pub(crate) fn set_auto_sync(self, app: &mut AppSettings, on: bool) {
        match self {
            ExternalLauncher::Heroic => app.launcher_imports.heroic = on,
            ExternalLauncher::Lutris => app.launcher_imports.lutris = on,
            ExternalLauncher::Faugus => app.launcher_imports.faugus = on,
            ExternalLauncher::Bottles => app.launcher_imports.bottles = on,
            ExternalLauncher::Playnite | ExternalLauncher::Itch | ExternalLauncher::Scummvm => {}
        }
    }

    /// Blocking filesystem probe for this launcher. Call off the UI thread.
    pub(crate) fn probe(self, paths: &LauncherPaths) -> ImporterProbe {
        launchers_detect::probe_launcher(self.kind(), paths)
    }

    /// Validate a user-selected custom folder for this launcher. Call off the
    /// UI thread.
    pub(crate) fn validate_custom_folder(self, path: &Path) -> Option<std::path::PathBuf> {
        launchers_detect::validate_custom_path(self.kind(), path)
    }

    /// Run a one-click import for this launcher, returning how many new games
    /// were imported.
    pub(crate) fn run_import(self, cx: &mut App) -> Task<anyhow::Result<usize>> {
        match self {
            ExternalLauncher::Heroic => {
                let task = irori_ui::hooks::import_from_heroic(cx);
                cx.spawn(async move |_| {
                    let summary = task.await?;
                    Ok(summary.stores.len())
                })
            }
            ExternalLauncher::Lutris => {
                let task = irori_ui::hooks::import_from_lutris(cx);
                cx.spawn(async move |_| Ok(task.await?.imported))
            }
            ExternalLauncher::Faugus => {
                let task = irori_ui::hooks::import_from_faugus(cx);
                cx.spawn(async move |_| Ok(task.await?.imported))
            }
            ExternalLauncher::Bottles => {
                let task = irori_ui::hooks::import_from_bottles(cx);
                cx.spawn(async move |_| Ok(task.await?.imported))
            }
            ExternalLauncher::Playnite => {
                let task = irori_ui::hooks::import_from_playnite(cx);
                cx.spawn(async move |_| Ok(task.await?.imported))
            }
            ExternalLauncher::Itch => {
                let task = irori_ui::hooks::import_from_itch(cx);
                cx.spawn(async move |_| Ok(task.await?.imported))
            }
            ExternalLauncher::Scummvm => cx.spawn(async move |_| Ok(0)),
        }
    }
}

/// Probe all external launchers plus discovered ScummVM config files off the UI
/// thread, probing ScummVM on disk only once.
pub(crate) fn probe_all_with_scummvm(
    paths: &LauncherPaths,
) -> (
    HashMap<ExternalLauncher, ImporterProbe>,
    Vec<irori_extras::scummvm_import::ScummvmConfigLocation>,
) {
    let scummvm_custom = paths.scummvm_path();
    let scummvm_configs = irori_extras::scummvm_import::discover_with(scummvm_custom.as_deref());
    let scummvm_probe = ImporterProbe {
        detected: !scummvm_configs.is_empty(),
        path: scummvm_configs
            .first()
            .and_then(|c| c.path.parent().map(std::path::Path::to_path_buf))
            .or(scummvm_custom.clone()),
        is_custom: scummvm_custom.is_some(),
    };
    let probes = ExternalLauncher::platform_all()
        .iter()
        .map(|&l| {
            let probe = if l == ExternalLauncher::Scummvm {
                scummvm_probe.clone()
            } else {
                l.probe(paths)
            };
            (l, probe)
        })
        .collect();
    (probes, scummvm_configs)
}

impl super::AccountsView {
    /// Trigger a one-click import from an external launcher.
    pub(super) fn run_importer(
        &mut self,
        launcher: ExternalLauncher,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        use irori_ui::i18n::t_args;

        use crate::common::{notify_error, notify_success};

        if !self.importing.insert(launcher) {
            return;
        }
        cx.notify();
        if launcher == ExternalLauncher::Scummvm {
            let v = cx.entity().downgrade();
            irori_ui::hooks::start_scummvm_import_with_toast(
                Box::new(move |cx| {
                    if let Err(e) = v.update(cx, |t, cx| {
                        t.importing.remove(&ExternalLauncher::Scummvm);
                        cx.notify();
                    }) {
                        tracing::debug!(
                            "AccountsView dropped before ScummVM import finished: {e:#}"
                        );
                    }
                }),
                window,
                cx,
            );
            return;
        }
        let task = launcher.run_import(cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            if let Err(e) = this.update_in(cx, |this, window, cx| {
                this.importing.remove(&launcher);
                match result {
                    Ok(count) if count > 0 => {
                        let message = if count == 1 {
                            t_args(
                                "manage.importers.imported_one",
                                &[("launcher", launcher.short_name())],
                            )
                        } else {
                            t_args(
                                "manage.importers.imported_summary",
                                &[
                                    ("count", &count.to_string()),
                                    ("launcher", launcher.short_name()),
                                ],
                            )
                        };
                        notify_success(message, window, cx);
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
            }) {
                tracing::debug!("AccountsView dropped before importer finished: {e:#}");
            }
        })
        .detach();
    }

    /// Toggle 15-minute background auto-sync for an external launcher.
    pub(super) fn toggle_importer_auto_sync(
        &mut self,
        launcher: ExternalLauncher,
        on: bool,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        crate::common::backend_op(cx, move |b| {
            b.settings.update_app(|s| launcher.set_auto_sync(s, on));
        });
    }
}
