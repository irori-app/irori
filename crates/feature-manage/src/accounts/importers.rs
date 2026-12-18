//! External desktop game launchers (Heroic, Lutris, Faugus Launcher, Bottles,
//! Playnite): background detection of their local data folders, custom folder
//! overrides, one-click import, and 15-minute background auto-sync toggles.

use std::collections::HashMap;
use std::path::Path;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::{App, SharedString, Task};
use irori_core::{AppSettings, LauncherPaths};
use irori_extras::launchers_detect::{self, ExternalLauncherKind, LauncherProbe};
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
            ]
        }
        #[cfg(target_os = "windows")]
        {
            &[ExternalLauncher::Heroic, ExternalLauncher::Playnite]
        }
        #[cfg(not(any(target_os = "linux", target_os = "windows")))]
        {
            &[ExternalLauncher::Heroic]
        }
    }

    pub(crate) fn kind(self) -> ExternalLauncherKind {
        match self {
            ExternalLauncher::Heroic => ExternalLauncherKind::Heroic,
            ExternalLauncher::Lutris => ExternalLauncherKind::Lutris,
            ExternalLauncher::Faugus => ExternalLauncherKind::Faugus,
            ExternalLauncher::Bottles => ExternalLauncherKind::Bottles,
            ExternalLauncher::Playnite => ExternalLauncherKind::Playnite,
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
            ExternalLauncher::Playnite => false,
        }
    }

    pub(crate) fn set_auto_sync(self, app: &mut AppSettings, on: bool) {
        match self {
            ExternalLauncher::Heroic => app.launcher_imports.heroic = on,
            ExternalLauncher::Lutris => app.launcher_imports.lutris = on,
            ExternalLauncher::Faugus => app.launcher_imports.faugus = on,
            ExternalLauncher::Bottles => app.launcher_imports.bottles = on,
            ExternalLauncher::Playnite => {}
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
        }
    }
}

/// Probe every platform-relevant external launcher off the UI thread.
pub(crate) fn probe_all(paths: &LauncherPaths) -> HashMap<ExternalLauncher, ImporterProbe> {
    ExternalLauncher::platform_all()
        .iter()
        .map(|&l| (l, l.probe(paths)))
        .collect()
}
