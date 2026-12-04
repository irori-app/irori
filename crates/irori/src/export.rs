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

/// Whether `game` belongs in the export given `options` and hidden-lock state.
fn include_game(
    game: &GameInfo,
    options: CollectOptions,
    concealed: impl Fn(&GameId) -> bool,
) -> bool {
    let id = game.id();
    listed(id.runner, options.include_clients)
        && !game.is_dlc
        && game.is_installed
        && game.install.is_some()
        && game.browser_url.is_none()
        && !concealed(&id)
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
fn local_art_path(source: &str, paths: &Paths) -> Option<PathBuf> {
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
/// -> `art_wide`). `icon` checks Irori's generated shortcut PNGs
/// (`<data>/icons/<runner>-<app>.png`, then `*-exe.png`), then `art_icon`,
/// `program_icon`, `art_square`, and finally falls back to the resolved cover.
pub fn resolve_local_media(game: &GameInfo, paths: &Paths) -> LocalMedia {
    let cover = [
        game.art_cover.as_deref(),
        game.art_square.as_deref(),
        game.art_wide.as_deref(),
    ]
    .into_iter()
    .flatten()
    .find_map(|src| local_art_path(src, paths));

    let icon = [
        irori_extras::shortcuts::icon::icon_path_in(paths, game),
        irori_extras::shortcuts::icon::exe_icon_path_in(paths, game),
    ]
    .into_iter()
    .find(|p| p.is_file())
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

/// The command that starts Irori from outside: inside its Flatpak the
/// program's own path means nothing to the host, so `flatpak run`.
fn launcher() -> Vec<String> {
    if irori_core::host::is_flatpak() {
        let app = std::env::var("FLATPAK_ID").unwrap_or_else(|_| "app.irori.Irori".into());
        return vec!["flatpak".into(), "run".into(), app];
    }
    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("irori"));
    vec![exe.display().to_string()]
}

/// Every installed game in the export, with its Wine build resolved as a
/// launch would (without downloading one) and existing local art paths.
pub async fn collect(backend: &Backend, options: CollectOptions) -> Export {
    let app = backend.settings.app();
    let irori = launcher();
    let host = HostPlatform::current();
    let library = backend.library();
    // Hidden games behind the PIN stay hidden from other tools too.
    let candidates: Vec<Arc<GameInfo>> = library
        .all_games()
        .filter(|game| include_game(game, options, |id| backend.concealed(id)))
        .cloned()
        .collect();
    let paths = Paths::get().clone();
    let media_list = tokio::task::spawn_blocking({
        let games = candidates.clone();
        move || {
            games
                .iter()
                .map(|game| resolve_local_media(game, &paths))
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
    games.sort_by_key(|a| a.title.to_lowercase());
    Export {
        version: VERSION,
        games,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_core::InstalledInfo;
    use irori_core::settings::EnvVar;

    fn game(runner: Runner, exe: &str) -> GameInfo {
        GameInfo {
            app_name: "Quail".into(),
            runner: Some(runner),
            title: "Quail Quest".into(),
            is_installed: true,
            install: Some(InstalledInfo {
                install_path: "/games/Quail".into(),
                executable: exe.into(),
                platform: InstallPlatform::Windows,
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    fn proton() -> WineInstallation {
        WineInstallation {
            bin: "/steam/compatibilitytools.d/GE-Proton10-1/proton".into(),
            name: "GE-Proton10-1".into(),
            kind: WineKind::Proton,
            ..Default::default()
        }
    }

    fn touch(path: &Path) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, b"img").unwrap();
    }

    #[test]
    fn a_proton_game_names_its_prefix_build_and_variables() {
        let settings = GameSettings {
            launcher_args: "-dx11".into(),
            environment_options: vec![
                EnvVar {
                    key: "DXVK_ASYNC".into(),
                    value: "1".into(),
                },
                EnvVar {
                    key: " ".into(),
                    value: "ignored".into(),
                },
            ],
            ..Default::default()
        };
        let entry = entry(
            &game(Runner::Legendary, "Binaries/Quail.exe"),
            &settings,
            Some("/prefixes/Quail Quest".into()),
            Some(&proton()),
            true,
            &["/usr/bin/irori".to_owned()],
            LocalMedia::default(),
        )
        .expect("listed");
        assert_eq!(entry.id, "legendary/Quail");
        assert_eq!(entry.platform, "windows");
        assert_eq!(
            entry.executable.as_deref(),
            Some(Path::new("/games/Quail/Binaries/Quail.exe"))
        );
        assert_eq!(
            entry.launch_command,
            ["/usr/bin/irori", "--launch", "legendary/Quail"]
        );
        let wine = entry.wine.as_ref().expect("runs under Wine");
        assert_eq!(wine.kind, "proton");
        assert!(wine.umu);
        assert_eq!(
            wine.build_path.as_deref(),
            Some(Path::new("/steam/compatibilitytools.d/GE-Proton10-1"))
        );
        assert_eq!(wine.environment, [("DXVK_ASYNC".into(), "1".into())]);
        let json = serde_json::to_value(Export {
            version: VERSION,
            games: vec![entry],
        })
        .unwrap();
        assert_eq!(json["version"], 1);
        let first = json["games"][0].as_object().unwrap();
        assert!(!first.contains_key("icon"));
        assert!(!first.contains_key("cover"));
    }

    #[test]
    fn a_wine_build_root_is_the_parent_of_bin() {
        let wine = WineInstallation {
            bin: "/wine/wine-ge-8/bin/wine".into(),
            kind: WineKind::Wine,
            ..Default::default()
        };
        assert_eq!(build_path(&wine), Some(PathBuf::from("/wine/wine-ge-8")));
    }

    #[test]
    fn native_games_have_no_wine_and_absolute_programs_stay() {
        let entry = entry(
            &game(Runner::Gog, "/opt/quail/start.sh"),
            &GameSettings::default(),
            None,
            None,
            false,
            &["irori".to_owned()],
            LocalMedia::default(),
        )
        .expect("listed");
        assert!(entry.wine.is_none());
        assert_eq!(
            entry.executable.as_deref(),
            Some(Path::new("/opt/quail/start.sh"))
        );
    }

    #[test]
    fn uninstalled_and_browser_games_are_left_out() {
        let mut g = game(Runner::Sideload, "x.exe");
        g.is_installed = false;
        assert!(
            entry(
                &g,
                &GameSettings::default(),
                None,
                None,
                false,
                &[],
                LocalMedia::default()
            )
            .is_none()
        );
        let mut g = game(Runner::Sideload, "");
        g.browser_url = Some("https://example.com".into());
        assert!(
            entry(
                &g,
                &GameSettings::default(),
                None,
                None,
                false,
                &[],
                LocalMedia::default()
            )
            .is_none()
        );
    }

    #[test]
    fn client_run_games_are_opt_in_and_emulation_stays_excluded() {
        for runner in [
            Runner::Legendary,
            Runner::Gog,
            Runner::Nile,
            Runner::Zoom,
            Runner::Itch,
            Runner::Xbox,
            Runner::Sideload,
            Runner::Recomp,
        ] {
            assert!(listed(runner, false), "{runner:?} default");
            assert!(listed(runner, true), "{runner:?} include_clients");
        }
        assert!(!listed(Runner::Steam, false));
        assert!(!listed(Runner::Launchers, false));
        assert!(listed(Runner::Steam, true));
        assert!(listed(Runner::Launchers, true));
        assert!(!listed(Runner::Emulation, false));
        assert!(!listed(Runner::Emulation, true));
    }

    #[test]
    fn include_game_filters_clients_dlc_and_concealed_games() {
        let epic = game(Runner::Legendary, "Quail.exe");
        let steam = game(Runner::Steam, "");
        let launcher = game(Runner::Launchers, "Game.exe");
        let emu = game(Runner::Emulation, "game.rom");
        let mut dlc = game(Runner::Steam, "");
        dlc.is_dlc = true;
        let mut hidden_steam = game(Runner::Steam, "");
        hidden_steam.app_name = "secret".into();

        let default = CollectOptions::default();
        let with_clients = CollectOptions {
            include_clients: true,
        };
        let concealed = |id: &GameId| id.app_name.as_ref() == "secret";

        assert!(include_game(&epic, default, concealed));
        assert!(!include_game(&steam, default, concealed));
        assert!(!include_game(&launcher, default, concealed));
        assert!(!include_game(&emu, default, concealed));

        assert!(include_game(&epic, with_clients, concealed));
        assert!(include_game(&steam, with_clients, concealed));
        assert!(include_game(&launcher, with_clients, concealed));
        assert!(!include_game(&emu, with_clients, concealed));
        assert!(!include_game(&dlc, with_clients, concealed));
        assert!(!include_game(&hidden_steam, with_clients, concealed));
    }

    #[test]
    fn client_run_games_never_resolve_or_export_wine() {
        assert!(needs_wine_export(
            Runner::Legendary,
            HostPlatform::Linux,
            InstallPlatform::Windows
        ));
        assert!(!needs_wine_export(
            Runner::Steam,
            HostPlatform::Linux,
            InstallPlatform::Windows
        ));
        assert!(!needs_wine_export(
            Runner::Launchers,
            HostPlatform::Linux,
            InstallPlatform::Windows
        ));

        for runner in [Runner::Steam, Runner::Launchers] {
            let g = game(runner, "Game.exe");
            let exported = entry(
                &g,
                &GameSettings::default(),
                Some("/prefixes/unused".into()),
                Some(&proton()),
                true,
                &["/usr/bin/irori".to_owned()],
                LocalMedia::default(),
            )
            .expect("client game exported");
            assert!(
                exported.wine.is_none(),
                "{runner:?} must always export wine: None"
            );
            assert_eq!(exported.runner, runner.id());
            assert_eq!(exported.id, format!("{}/Quail", runner.id()));
            assert_eq!(
                exported.launch_command,
                ["/usr/bin/irori", "--launch", &exported.id]
            );
        }
    }

    #[test]
    fn local_media_follows_icon_priority_and_cover_fallback_without_network() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::under(tmp.path());
        let art_dir = tmp.path().join("art");

        let cover_file = art_dir.join("cover.jpg");
        let square_file = art_dir.join("square.jpg");
        let wide_file = art_dir.join("wide.jpg");
        let program_icon_file = art_dir.join("program.png");
        let art_icon_url = "https://example.com/icon.png";
        let cached_art_icon = paths.art_original(art_icon_url);
        let uncached_url = "https://example.com/not-downloaded.jpg";

        let mut g = game(Runner::Steam, "");
        g.app_name = "1970580".into();
        let shortcut_icon = irori_extras::shortcuts::icon::icon_path_in(&paths, &g);
        let shortcut_exe_icon = irori_extras::shortcuts::icon::exe_icon_path_in(&paths, &g);

        // Uncached remote URLs resolve to None (zero network).
        g.art_icon = Some(uncached_url.into());
        g.art_cover = Some(uncached_url.into());
        assert_eq!(resolve_local_media(&g, &paths), LocalMedia::default());

        // Fallback 6: wide art resolves for both cover and icon when earlier art is missing.
        touch(&wide_file);
        g.art_wide = Some(format!("file://{}", wide_file.display()));
        assert_eq!(
            resolve_local_media(&g, &paths),
            LocalMedia {
                icon: Some(wide_file.clone()),
                cover: Some(wide_file.clone()),
            }
        );

        // Cover prefers art_cover over art_square/art_wide; icon falls back to cover when no higher icon exists.
        touch(&cover_file);
        g.art_cover = Some(format!("file://{}", cover_file.display()));
        assert_eq!(
            resolve_local_media(&g, &paths),
            LocalMedia {
                icon: Some(cover_file.clone()),
                cover: Some(cover_file.clone()),
            }
        );

        // Fallback 5: art_square beats portrait art_cover for icon while cover keeps art_cover.
        touch(&square_file);
        g.art_square = Some(format!("file://{}", square_file.display()));
        assert_eq!(
            resolve_local_media(&g, &paths),
            LocalMedia {
                icon: Some(square_file.clone()),
                cover: Some(cover_file.clone()),
            }
        );

        // Priority 4: program_icon beats art_square.
        touch(&program_icon_file);
        g.program_icon = Some(format!("file://{}", program_icon_file.display()));
        assert_eq!(
            resolve_local_media(&g, &paths),
            LocalMedia {
                icon: Some(program_icon_file.clone()),
                cover: Some(cover_file.clone()),
            }
        );

        // Priority 3: cached art_icon in Paths::art_original beats program_icon.
        touch(&cached_art_icon);
        g.art_icon = Some(art_icon_url.into());
        assert_eq!(
            resolve_local_media(&g, &paths),
            LocalMedia {
                icon: Some(cached_art_icon.clone()),
                cover: Some(cover_file.clone()),
            }
        );

        // Priority 2: <data>/icons/<runner>-<app>-exe.png beats art_icon.
        touch(&shortcut_exe_icon);
        assert_eq!(
            resolve_local_media(&g, &paths),
            LocalMedia {
                icon: Some(shortcut_exe_icon.clone()),
                cover: Some(cover_file.clone()),
            }
        );

        // Priority 1: <data>/icons/<runner>-<app>.png beats *-exe.png.
        touch(&shortcut_icon);
        assert_eq!(
            resolve_local_media(&g, &paths),
            LocalMedia {
                icon: Some(shortcut_icon.clone()),
                cover: Some(cover_file.clone()),
            }
        );

        // Serialized JSON carries icon and cover when present.
        let exported = entry(
            &g,
            &GameSettings::default(),
            None,
            None,
            false,
            &["/usr/bin/irori".to_owned()],
            resolve_local_media(&g, &paths),
        )
        .expect("exported");
        let json = serde_json::to_value(&exported).unwrap();
        assert_eq!(json["icon"], shortcut_icon.to_string_lossy().as_ref());
        assert_eq!(json["cover"], cover_file.to_string_lossy().as_ref());
    }

    #[test]
    fn local_art_path_handles_file_urls_and_rejects_invalid_sources() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::under(tmp.path());
        let spaced = tmp.path().join("my games/icon 100%.png");
        touch(&spaced);

        // Raw file:// URL produced by `format!("file://{}", path.display())`.
        assert_eq!(
            local_art_path(&format!("file://{}", spaced.display()), &paths),
            Some(spaced.clone())
        );
        // Properly percent-encoded file:// URL.
        if let Ok(encoded) = url::Url::from_file_path(&spaced) {
            assert_eq!(
                local_art_path(encoded.as_str(), &paths),
                Some(spaced.clone())
            );
        }
        // Plain absolute path.
        assert_eq!(
            local_art_path(&spaced.to_string_lossy(), &paths),
            Some(spaced)
        );
        // Rejects data URIs, directories, relative paths, missing files, remote hosts, and UNC shares.
        assert_eq!(local_art_path("data:image/png;base64,AAAA", &paths), None);
        assert_eq!(local_art_path(&tmp.path().to_string_lossy(), &paths), None);
        assert_eq!(local_art_path("relative/icon.png", &paths), None);
        assert_eq!(
            local_art_path("file:///definitely/missing/icon.png", &paths),
            None
        );
        assert_eq!(local_art_path("file://server/share/icon.png", &paths), None);
        assert_eq!(
            local_art_path("file:////server/share/icon.png", &paths),
            None
        );
        assert_eq!(local_art_path("//server/share/icon.png", &paths), None);
        assert_eq!(local_art_path("\\\\server\\share\\icon.png", &paths), None);
        assert_eq!(local_art_path("   ", &paths), None);
    }
}
