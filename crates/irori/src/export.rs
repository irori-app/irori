//! `irori list --json`: the installed library as JSON for other programs.
//!
//! Tools that work on a game's files or Wine prefix (SCSKiller compiles
//! shader caches ahead of time, for example) need to know where Irori keeps
//! each game and how it runs it, without reading every store's own files.
//! This is that contract, and it is versioned: fields are only ever added
//! within a version, so readers ignore what they don't know.
//!
//! Only games Irori installs and runs itself are listed by default. Steam's
//! games and third-party launchers' games run through their own clients, and
//! the ROM library runs through emulators, so none of them has a prefix of
//! Irori's. With `--include-clients`, installed Steam and third-party launcher
//! games are included too (with `wine: null`), for desktop launchers, search
//! providers and widgets.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use irori_core::settings::{GameSettings, WineInstallation, WineKind};
use irori_core::{GameId, GameInfo, HostPlatform, InstallPlatform, OpContext, Paths, Runner};
use irori_services::Backend;
use serde::Serialize;

/// The format's version. Bump it only for a change an older reader would
/// misread (a field removed or its meaning changed).
pub const VERSION: u32 = 1;

/// Options controlling which games [`collect`] exports.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CollectOptions {
    /// Also include installed games that run through their own clients
    /// (`Runner::Steam` and `Runner::Launchers`).
    pub include_clients: bool,
}

/// Existing local artwork paths already on disk for an exported game.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LocalMedia {
    pub icon: Option<PathBuf>,
    pub cover: Option<PathBuf>,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Export {
    pub version: u32,
    pub games: Vec<ExportedGame>,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ExportedGame {
    /// `<runner>/<app>`, as `irori --launch` takes it.
    pub id: String,
    pub runner: &'static str,
    pub app_name: String,
    pub title: String,
    /// `windows`, `linux` or `osx` (Heroic's spelling): the installed build.
    pub platform: String,
    pub install_path: PathBuf,
    /// The game's program, absolute; `None` when the store names none.
    pub executable: Option<PathBuf>,
    /// The arguments the user added (`launcherArgs`), as typed.
    pub arguments: String,
    /// Starts the game the way Irori's Play button does. Its processes carry
    /// `IRORI_GAME_ID=<id>`.
    pub launch_command: Vec<String>,
    /// How the game runs under Wine; `None` when it runs natively or through
    /// its own client.
    pub wine: Option<ExportedWine>,
    /// Existing local icon file on disk, omitted when Irori has none locally.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<PathBuf>,
    /// Existing local cover art file on disk, omitted when Irori has none locally.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cover: Option<PathBuf>,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ExportedWine {
    /// The prefix as Irori passes it (`WINEPREFIX`, or `STEAM_COMPAT_DATA_PATH`
    /// for Proton, whose `drive_c` is then under `pfx/`).
    pub prefix: PathBuf,
    /// `wine`, `proton`, `crossover` or `toolkit`.
    pub kind: &'static str,
    pub name: String,
    /// The build's folder: the folder holding the `proton` script, or the
    /// Wine build's root (the parent of `bin/`).
    pub build_path: Option<PathBuf>,
    /// The program Irori runs: `bin/wine` or the `proton` script.
    pub bin: PathBuf,
    /// Whether Proton runs through umu-run.
    pub umu: bool,
    /// The variables the user set for the game (`enviromentOptions`), in order.
    pub environment: Vec<(String, String)>,
}

/// Whether `runner`'s games belong in the export (see the module docs).
///
/// With `include_clients`, client-run stores (`Runner::Steam` and
/// `Runner::Launchers`) are included alongside managed installs, while
/// emulated ROMs (`Runner::Emulation`) stay excluded.
pub fn listed(runner: Runner, include_clients: bool) -> bool {
    runner != Runner::Emulation && (include_clients || runner.manages_installs())
}

/// Whether `game` belongs in the export given `options` and hidden state.
fn include_game(
    game: &GameInfo,
    options: CollectOptions,
    hidden: impl Fn(&GameId) -> bool,
) -> bool {
    let id = game.id();
    listed(id.runner, options.include_clients)
        && !game.is_dlc
        && game.is_installed
        && game.install.is_some()
        && game.browser_url.is_none()
        && !hidden(&id)
}

/// Whether `collect` should resolve a Wine build and prefix for `runner` on
/// `host`. Client-run stores (`!runner.manages_installs()`) never resolve Wine
/// even when their installed platform is Windows (such as `Runner::Launchers`).
fn needs_wine_export(runner: Runner, host: HostPlatform, platform: InstallPlatform) -> bool {
    runner.manages_installs() && host.needs_wine(platform)
}

/// Whether `raw` looks like a Windows UNC / network share path (`\\host\...`
/// or `//host/...`), which must never be probed because Windows performs an
/// outbound SMB/NTLM lookup.
fn is_unc_path(raw: &str) -> bool {
    raw.starts_with("//") || raw.starts_with("\\\\")
}

/// Resolve an art reference (`file://` URL, absolute/home path, or cached
/// `http(s)://` URL under `Paths::art_original`) to an existing local file on
/// disk without making any network requests.
pub(crate) fn local_art_path(source: &str, paths: &Paths) -> Option<PathBuf> {
    let source = source.trim();
    if source.is_empty() || source.starts_with("data:") {
        return None;
    }
    if source.starts_with("http://") || source.starts_with("https://") {
        let cached = paths.art_original(source);
        return cached.is_file().then_some(cached);
    }
    if let Some(rest) = source.strip_prefix("file://") {
        if let Ok(parsed) = url::Url::parse(source)
            && parsed.scheme() == "file"
        {
            if parsed
                .host_str()
                .is_some_and(|h| !h.is_empty() && !h.eq_ignore_ascii_case("localhost"))
            {
                return None;
            }
            if let Ok(path) = parsed.to_file_path()
                && !is_unc_path(&path.to_string_lossy())
                && path.is_file()
            {
                return Some(path);
            }
        }
        // Stores and program_icons format `file://{}` directly from OS paths,
        // which may contain Windows drive letters or literal `%` characters.
        if is_unc_path(rest) {
            return None;
        }
        let raw = PathBuf::from(rest);
        return (raw.is_absolute() && raw.is_file()).then_some(raw);
    }
    if is_unc_path(source) {
        return None;
    }
    let path = irori_core::paths::expand_home(source);
    if is_unc_path(&path.to_string_lossy()) {
        return None;
    }
    (path.is_absolute() && path.is_file()).then_some(path)
}

/// Resolve existing local `icon` and `cover` files for `game` under `paths`.
///
/// Strictly read-only and offline: never downloads or generates files.
/// `cover` follows [`GameInfo::cover_art`] order (`art_cover` -> `art_square`
/// -> `art_wide`). `icon` prefers explicit user overrides (`custom_art_icon`),
/// then Irori's generated shortcut PNGs (`icon_path_in` / `exe_icon_path_in`),
/// then dedicated local icons (GOG bundled icon, Steam Linux hicolor icon,
/// store `art_icon`, `program_icon`), then `art_square`, and finally falls back
/// to the resolved cover.
#[cfg(test)]
pub fn resolve_local_media(game: &GameInfo, paths: &Paths) -> LocalMedia {
    resolve_local_media_in(game, paths, None, false)
}

/// Resolve existing local `icon` and `cover` files for `game` under `paths`,
/// with explicit host `hicolor_root` (e.g. `~/.local/share`) and `from_exe`
/// preference so `irori list --json` resolves a deterministic icon even when
/// no desktop shortcut exists.
///
/// Strictly read-only and offline: never downloads or generates files.
/// `cover` follows [`GameInfo::cover_art`] order (`art_cover` -> `art_square`
/// -> `art_wide`). `icon` prefers explicit user overrides (`custom_art_icon`),
/// then Irori's generated shortcut PNGs (`icon_path_in` / `exe_icon_path_in`),
/// then dedicated local icons (GOG bundled icon, Steam Linux hicolor icon,
/// store `art_icon`, `program_icon`), then `art_square`, and finally falls back
/// to the resolved cover.
pub fn resolve_local_media_in(
    game: &GameInfo,
    paths: &Paths,
    hicolor_root: Option<&Path>,
    from_exe: bool,
) -> LocalMedia {
    let cover = [
        game.art_cover.as_deref(),
        game.art_square.as_deref(),
        game.art_wide.as_deref(),
    ]
    .into_iter()
    .flatten()
    .find_map(|src| local_art_path(src, paths));

    let custom_icon = game
        .custom_art_icon
        .then_some(game.art_icon.as_deref())
        .flatten()
        .and_then(|src| local_art_path(src, paths));

    let shortcut_icons = if from_exe {
        [
            irori_extras::shortcuts::icon::exe_icon_path_in(paths, game),
            irori_extras::shortcuts::icon::icon_path_in(paths, game),
        ]
    } else {
        [
            irori_extras::shortcuts::icon::icon_path_in(paths, game),
            irori_extras::shortcuts::icon::exe_icon_path_in(paths, game),
        ]
    };

    let steam_hicolor = || {
        (game.runner() == Runner::Steam)
            .then_some(hicolor_root)
            .flatten()
            .and_then(|root| {
                irori_extras::shortcuts::icon::steam_hicolor_icon_in(root, &game.app_name)
            })
    };

    let icon = custom_icon
        .or_else(|| shortcut_icons.into_iter().find(|p| p.is_file()))
        .or_else(|| irori_extras::shortcuts::icon::gog_local_icon(game))
        .or_else(steam_hicolor)
        .or_else(|| {
            [
                game.art_icon.as_deref(),
                game.program_icon.as_deref(),
                game.art_square.as_deref(),
            ]
            .into_iter()
            .flatten()
            .find_map(|src| local_art_path(src, paths))
        })
        .or_else(|| cover.clone());

    LocalMedia { icon, cover }
}

#[cfg(target_os = "linux")]
fn host_hicolor_root() -> Option<PathBuf> {
    irori_core::host::host_applications_dir()
        .parent()
        .map(Path::to_path_buf)
}

#[cfg(not(target_os = "linux"))]
fn host_hicolor_root() -> Option<PathBuf> {
    None
}

/// One installed game's entry. `wine` is the build Irori would run it with,
/// `None` when it runs natively, through its own client, or no build is
/// available; `irori` is the command that starts Irori.
pub fn entry(
    game: &GameInfo,
    settings: &GameSettings,
    prefix: Option<PathBuf>,
    wine: Option<&WineInstallation>,
    umu: bool,
    irori: &[String],
    media: LocalMedia,
) -> Option<ExportedGame> {
    let install = game.install.as_ref().filter(|_| game.is_installed)?;
    if game.browser_url.is_some() {
        return None;
    }
    let install_path = PathBuf::from(&install.install_path);
    let executable = (!install.executable.trim().is_empty()).then(|| {
        let exe = Path::new(install.executable.trim());
        if exe.is_absolute() {
            exe.to_path_buf()
        } else {
            install_path.join(exe)
        }
    });
    let id = game.id();
    let key = format!("{}/{}", id.runner.id(), id.app_name);
    let wine = if id.runner.manages_installs() {
        match (prefix, wine) {
            (Some(prefix), Some(wine)) => Some(ExportedWine {
                prefix,
                kind: kind_name(wine.kind),
                name: wine.name.clone(),
                build_path: build_path(wine),
                bin: PathBuf::from(&wine.bin),
                umu: umu && wine.is_proton(),
                environment: settings
                    .environment_options
                    .iter()
                    .filter(|v| !v.key.trim().is_empty())
                    .map(|v| (v.key.trim().to_owned(), v.value.clone()))
                    .collect(),
            }),
            _ => None,
        }
    } else {
        None
    };
    Some(ExportedGame {
        id: key.clone(),
        runner: id.runner.id(),
        app_name: id.app_name.to_string(),
        title: game.title.clone(),
        platform: install.platform.as_str().to_owned(),
        install_path,
        executable,
        arguments: settings.launcher_args.clone(),
        launch_command: irori
            .iter()
            .cloned()
            .chain(["--launch".to_owned(), key])
            .collect(),
        wine,
        icon: media.icon,
        cover: media.cover,
    })
}

fn kind_name(kind: WineKind) -> &'static str {
    match kind {
        WineKind::Wine => "wine",
        WineKind::Proton => "proton",
        WineKind::Crossover => "crossover",
        WineKind::Toolkit => "toolkit",
    }
}

/// The folder a build lives in: the `proton` script's folder for Proton,
/// the parent of `bin/` for Wine.
fn build_path(wine: &WineInstallation) -> Option<PathBuf> {
    let bin = Path::new(&wine.bin);
    let parent = bin.parent()?;
    if wine.is_proton() {
        return Some(parent.to_path_buf());
    }
    match parent.file_name() {
        Some(name) if name == "bin" => parent.parent().map(Path::to_path_buf),
        _ => Some(parent.to_path_buf()),
    }
}

/// The command that starts Irori from outside (Flatpak, AppImage,
/// `IRORI_LAUNCHER`, `irori` on NixOS or `PATH`, else the current executable).
fn launcher() -> Vec<String> {
    irori_core::host::ExternalCommand::detect_or_default().to_argv()
}

/// Every installed game in the export, with its Wine build resolved as a
/// launch would (without downloading one) and existing local art paths.
pub async fn collect(backend: &Backend, options: CollectOptions) -> Export {
    let app = backend.settings.app();
    let irori = launcher();
    let host = HostPlatform::current();
    let library = backend.library();
    let user = backend.userdata.snapshot();
    // Hidden games stay out of external tools whether or not a PIN is set.
    let candidates: Vec<Arc<GameInfo>> = library
        .all_games()
        .filter(|game| include_game(game, options, |id| user.hidden.contains(&id.key())))
        .cloned()
        .collect();
    let paths = Paths::get().clone();
    let from_exe = app.shortcut_icon_from_exe;
    // Extract missing Windows `.exe` icons offline so `irori list --json`
    // exposes a consistent icon whether or not a desktop shortcut exists.
    if from_exe {
        for game in &candidates {
            if !game.custom_art_icon
                && irori_extras::shortcuts::icon::windows_program(game).is_some()
            {
                let _ = irori_extras::shortcuts::icon::ensure_exe_icon_in(&paths, game).await;
            }
        }
    }
    let hicolor = host_hicolor_root();
    let media_list = irori_core::task::spawn_blocking({
        let games = candidates.clone();
        move || {
            games
                .iter()
                .map(|game| resolve_local_media_in(game, &paths, hicolor.as_deref(), from_exe))
                .collect::<Vec<_>>()
        }
    })
    .await
    .unwrap_or_else(|e| {
        tracing::warn!("local media resolution task failed: {e}");
        vec![LocalMedia::default(); candidates.len()]
    });
    let mut games = Vec::with_capacity(candidates.len());
    for (game, media) in candidates.into_iter().zip(media_list) {
        let id = game.id();
        let settings = backend.settings.game(&id);
        let platform = game
            .installed_platform()
            .unwrap_or(InstallPlatform::Windows);
        let (prefix, wine, umu) = if needs_wine_export(id.runner, host, platform) {
            match irori_runtime::resolve_wine(&app, &settings, &OpContext::detached(), false).await
            {
                Ok(wine) => {
                    let effective = GameSettings {
                        wine_version: wine.clone(),
                        ..settings.clone()
                    };
                    let prefix = irori_runtime::prefix_path(&app, &effective, &game);
                    let umu = irori_runtime::runtimes::is_umu_supported(&effective, false);
                    (Some(prefix), Some(wine), umu)
                }
                Err(e) => {
                    tracing::warn!("{}: no Wine build for the export: {e:#}", game.title);
                    (None, None, false)
                }
            }
        } else {
            (None, None, false)
        };
        if let Some(entry) = entry(&game, &settings, prefix, wine.as_ref(), umu, &irori, media) {
            games.push(entry);
        }
    }
    irori_core::util::sort_by_key(&mut games, |a| a.title.to_lowercase());
    Export {
        version: VERSION,
        games,
    }
}

#[cfg(test)]
mod tests;
