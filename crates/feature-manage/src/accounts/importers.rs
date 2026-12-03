//! External desktop game launchers (Heroic, Lutris, Faugus Launcher, Bottles,
//! Playnite): background detection of their local data folders, one-click
//! import, and 15-minute background auto-sync toggles.

use std::collections::HashMap;
use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::{App, SharedString, Task};
use irori_core::AppSettings;
use irori_ui::components::StoreLogo;
use irori_ui::i18n::t;

/// An external desktop game launcher Irori can import games from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum ExternalLauncher {
    Heroic,
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    Lutris,
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    Faugus,
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    Bottles,
    #[cfg_attr(not(windows), allow(dead_code))]
    Playnite,
}

/// Result of probing one external launcher on disk (computed off the UI thread).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ImporterProbe {
    pub detected: bool,
    pub path: Option<PathBuf>,
}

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

    pub(crate) fn id(self) -> &'static str {
        match self {
            ExternalLauncher::Heroic => "heroic",
            ExternalLauncher::Lutris => "lutris",
            ExternalLauncher::Faugus => "faugus",
            ExternalLauncher::Bottles => "bottles",
            ExternalLauncher::Playnite => "playnite",
        }
    }

    pub(crate) fn display_name(self) -> &'static str {
        match self {
            ExternalLauncher::Heroic => "Heroic Games Launcher",
            ExternalLauncher::Lutris => "Lutris",
            ExternalLauncher::Faugus => "Faugus Launcher",
            ExternalLauncher::Bottles => "Bottles",
            ExternalLauncher::Playnite => "Playnite",
        }
    }

    pub(crate) fn short_name(self) -> &'static str {
        match self {
            ExternalLauncher::Heroic => "Heroic",
            ExternalLauncher::Lutris => "Lutris",
            ExternalLauncher::Faugus => "Faugus",
            ExternalLauncher::Bottles => "Bottles",
            ExternalLauncher::Playnite => "Playnite",
        }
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
    pub(crate) fn probe(self) -> ImporterProbe {
        match self {
            ExternalLauncher::Heroic => {
                let path = irori_core::paths::heroic_config_dir();
                ImporterProbe {
                    detected: path.is_some(),
                    path,
                }
            }
            ExternalLauncher::Lutris => probe_lutris(),
            ExternalLauncher::Faugus => probe_faugus(),
            ExternalLauncher::Bottles => probe_bottles(),
            ExternalLauncher::Playnite => probe_playnite(),
        }
    }

    /// Run a one-click import for this launcher, returning how many new games
    /// were imported (or `None` when the importer reports store-level summary).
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
pub(crate) fn probe_all() -> HashMap<ExternalLauncher, ImporterProbe> {
    ExternalLauncher::platform_all()
        .iter()
        .map(|&l| (l, l.probe()))
        .collect()
}

fn probe_lutris() -> ImporterProbe {
    let home = irori_runtime::locations::home();
    let mut candidates = Vec::new();
    if let Some(xdg) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        candidates.push(PathBuf::from(xdg).join("lutris/pga.db"));
    }
    candidates.push(home.join(".local/share/lutris/pga.db"));
    candidates.push(home.join(".var/app/net.lutris.Lutris/data/lutris/pga.db"));
    let found = candidates
        .into_iter()
        .find(|p| p.is_file())
        .and_then(|p| p.parent().map(PathBuf::from));
    ImporterProbe {
        detected: found.is_some(),
        path: found,
    }
}

fn probe_faugus() -> ImporterProbe {
    let home = irori_runtime::locations::home();
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join(".config"));
    let candidates = [
        config.join("faugus-launcher/games.json"),
        home.join(".var/app/io.github.Faugus.faugus-launcher/config/faugus-launcher/games.json"),
    ];
    let found = candidates
        .into_iter()
        .find(|p| p.is_file())
        .and_then(|p| p.parent().map(PathBuf::from));
    ImporterProbe {
        detected: found.is_some(),
        path: found,
    }
}

fn probe_bottles() -> ImporterProbe {
    let home = irori_runtime::locations::home();
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join(".local/share"));
    let candidates = [
        data.join("bottles/bottles"),
        data.join("bottles/data.yml"),
        home.join(".var/app/com.usebottles.bottles/data/bottles/bottles"),
    ];
    let found = candidates.into_iter().find(|p| p.exists()).map(|p| {
        if p.is_file() {
            p.parent().map(PathBuf::from).unwrap_or(p)
        } else {
            p
        }
    });
    ImporterProbe {
        detected: found.is_some(),
        path: found,
    }
}

fn probe_playnite() -> ImporterProbe {
    let path = irori_extras::playnite::PlayniteDirs::discover().map(|d| d.library_dir);
    ImporterProbe {
        detected: path.is_some(),
        path,
    }
}
