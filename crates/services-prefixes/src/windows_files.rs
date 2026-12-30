//! Windows files opened with Irori from the file manager (a double-clicked
//! `.exe`, `.msi`, `.bat`, `.cmd` or `.reg`) and links of other programs'
//! schemes pointed at Irori: which games can open them, opening one in a
//! game's Wine prefix, and making Irori the program that opens the files.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result, ensure};
use irori_core::{
    CancellationToken, Event, GameId, GameInfo, HostPlatform, InstallPlatform, Paths, Runner,
};
use irori_core_io::json_store;
use irori_runtime::Target;
use irori_settings_schema::{
    AppSettings, GameSettings, GameSettingsOverrides, OpContext, WineInstallation,
};
use serde::Deserialize;

use irori_services::prefixes::{PrefixEntry, resolve, uses_prefix};

use crate::Svc;

/// Whether a Windows file can open in this game's Wine prefix: an installed
/// Windows build that Irori runs through Wine itself. Steam's games live in
/// Steam's own Proton prefixes and a third-party launcher's in the
/// launcher's, so neither is offered. Reads no files, so screens may ask
/// while they draw.
fn opens_windows_files(game: &GameInfo) -> bool {
    opens_windows_files_on(HostPlatform::current(), game)
}

fn opens_windows_files_on(host: HostPlatform, game: &GameInfo) -> bool {
    let runner = game.runner();
    game.is_installed
        && !game.is_dlc
        && game.browser_url.is_none()
        && runner.manages_installs()
        && runner != Runner::Emulation
        && game.installed_platform() == Some(InstallPlatform::Windows)
        && host.needs_wine(InstallPlatform::Windows)
}

fn uses_prefix_on(
    host: HostPlatform,
    runner: Runner,
    platform: InstallPlatform,
    browser: bool,
) -> bool {
    if host == HostPlatform::current() {
        return uses_prefix(runner, platform, browser);
    }
    runner != Runner::Steam && runner != Runner::Emulation && !browser && host.needs_wine(platform)
}

/// The general-purpose Default Wine Prefix offered when opening Windows files
/// or forwarded URIs: the configured shared global default prefix
/// (`winePrefix`), else `<prefixes_root>/Default`.
fn default_windows_file_prefix(app: &AppSettings) -> PathBuf {
    irori_runtime::shared_default_prefix(app)
        .unwrap_or_else(|| irori_runtime::suggested_shared_prefix(app))
}

fn resolve_existing_ancestor(path: &Path) -> PathBuf {
    for ancestor in path.ancestors() {
        if ancestor.as_os_str().is_empty() {
            break;
        }
        if std::fs::canonicalize(ancestor).is_ok() {
            let base = resolve(ancestor);
            return match path.strip_prefix(ancestor) {
                Ok(rel) if !rel.as_os_str().is_empty() => base.join(rel),
                _ => base,
            };
        }
    }
    resolve(path)
}

fn same_prefix_path(a: &Path, b: &Path) -> bool {
    a == b || resolve_existing_ancestor(a) == resolve_existing_ancestor(b)
}

/// Whether Irori can make itself the program that opens Windows files.
/// macOS offers Irori through the app bundle (Finder's "Open With"), and
/// Windows runs the files itself.
pub fn can_open_windows_files_by_default() -> bool {
    cfg!(target_os = "linux") && !irori_core::paths::is_portable()
}

impl Svc {
    /// Open a Windows file in the game's Wine prefix, from the file's own
    /// folder: run a program, installer or batch file, or import a registry
    /// file. Returns once it has started.
    pub(crate) async fn open_windows_file(&self, id: &GameId, file: &Path) -> Result<()> {
        let argv = irori_runtime::windows_file::command(file)
            .context("Irori opens only .exe, .msi, .bat, .cmd and .reg files")?;
        ensure!(
            tokio::fs::metadata(file).await.is_ok_and(|m| m.is_file()),
            "{} was not found",
            file.display()
        );
        let game = self.game(id).context("unknown game")?;
        ensure!(
            opens_windows_files(&game),
            "{} doesn't run through Wine",
            game.title
        );
        self.run_in_prefix(id, argv).await.map(|_| ())
    }

    /// Open a link of another program's scheme (`ddnet:…`) in the game's Wine
    /// prefix, where the Windows program that registered the scheme takes
    /// it. Links Irori opens itself, web pages and files are refused
    /// ([`irori_runtime::windows_uri::is_forwarded_uri`]). Returns once it
    /// has started.
    async fn open_windows_uri(&self, id: &GameId, uri: &str) -> Result<()> {
        ensure!(
            irori_runtime::windows_uri::is_forwarded_uri(uri),
            "Irori doesn't open this kind of link in a Wine prefix"
        );
        let game = self.game(id).context("unknown game")?;
        ensure!(
            opens_windows_files(&game),
            "{} doesn't run through Wine",
            game.title
        );
        let app = self.settings.app();
        let settings = self.settings.game(id);
        let target = Target {
            id,
            game: &game,
            platform: InstallPlatform::Windows,
        };
        let ctx = self.op_context(id, CancellationToken::new());
        use irori_services::games::TrackedToolHost as _;
        let p = irori_runtime::prepare_uri_in_prefix(&app, &settings, target, uri, ctx).await?;
        self.spawn_tracked_tool(id, p.command, Some((p.wine, p.prefix)), None)?;
        Ok(())
    }

    /// Every Wine prefix a Windows file or forwarded URI can open in: the
    /// Default Wine Prefix (always offered first, even before it has been
    /// created on disk or any Windows game is installed), the on-disk prefixes
    /// from [`Backend::wine_prefixes`] (Wine manager → Prefixes), plus any
    /// installed Windows game managed by Irori whose prefix has not been
    /// initialised on disk yet.
    pub(crate) async fn windows_file_prefixes(&self) -> Vec<PrefixEntry> {
        self.windows_file_prefixes_on(HostPlatform::current()).await
    }

    async fn windows_file_prefixes_on(&self, host: HostPlatform) -> Vec<PrefixEntry> {
        if !host.needs_wine(InstallPlatform::Windows) {
            return Vec::new();
        }
        let existing = self.wine_prefixes().await;
        let app = self.settings.app();
        let settings = self.settings.clone();
        let installed: Vec<Arc<GameInfo>> = self
            .library()
            .all_games()
            .filter(|g| opens_windows_files_on(host, g))
            .cloned()
            .collect();
        irori_core::task::spawn_blocking(move || {
            let mut by_path: BTreeMap<PathBuf, PrefixEntry> = existing
                .into_iter()
                .map(|entry| (entry.path.clone(), entry))
                .collect();
            let default_prefix = resolve(&default_windows_file_prefix(&app));
            by_path
                .entry(default_prefix.clone())
                .or_insert_with(|| PrefixEntry {
                    path: default_prefix,
                    games: Vec::new(),
                    former: Vec::new(),
                    is_default: true,
                    is_launcher: false,
                })
                .is_default = true;
            for game in &installed {
                let id = game.id();
                let gs = settings.game(&id);
                let prefix = resolve(&irori_runtime::prefix_path(&app, &gs, game));
                let entry = by_path
                    .entry(prefix.clone())
                    .or_insert_with(|| PrefixEntry {
                        path: prefix,
                        games: Vec::new(),
                        former: Vec::new(),
                        is_default: false,
                        is_launcher: false,
                    });
                if !entry
                    .games
                    .iter()
                    .any(|(existing_id, _)| existing_id == &id)
                {
                    entry.games.push((id, game.title.clone()));
                }
            }
            let mut list: Vec<PrefixEntry> = by_path.into_values().collect();
            for e in &mut list {
                irori_core::util::sort_by_key(&mut e.games, |(_, t)| t.to_lowercase());
                irori_core::util::sort_by_key(&mut e.former, |t| t.to_lowercase());
            }
            irori_core::util::sort_by_key(&mut list, |e| (!e.is_default, e.name().to_lowercase()));
            list
        })
        .await
        .unwrap_or_default()
    }

    /// Open a Windows file in `prefix`. When an installed Windows game managed
    /// by Irori uses `prefix`, delegates to `Backend::open_windows_file` so
    /// the run uses that game's settings, logs and running-state tracking.
    /// Otherwise runs with the third-party launcher's or former game's Wine
    /// build, falling back to the global default Wine build (creating the
    /// prefix automatically if it has not been initialised on disk yet).
    pub(crate) async fn open_windows_file_in_prefix(
        &self,
        prefix: &Path,
        file: &Path,
    ) -> Result<()> {
        let argv = irori_runtime::windows_file::command(file)
            .context("Irori opens only .exe, .msi, .bat, .cmd and .reg files")?;
        ensure!(
            tokio::fs::metadata(file).await.is_ok_and(|m| m.is_file()),
            "{} was not found",
            file.display()
        );
        ensure!(
            HostPlatform::current().needs_wine(InstallPlatform::Windows),
            "Windows opens these files natively"
        );
        match self.resolve_prefix_target(prefix).await? {
            PrefixTarget::InstalledGame(id) => self.open_windows_file(&id, file).await,
            PrefixTarget::Standalone { prefix, settings } => {
                let existed = irori_runtime::is_prefix(&prefix);
                let lock = self.prefix_lock(&prefix);
                let _prefix_guard = lock.lock_owned().await;
                let app = self.settings.app();
                let mut ctx = OpContext::detached();
                ctx.settings = Some(Arc::new((*settings).clone()));
                irori_runtime::run_in_prefix_dir(&app, &settings, prefix.clone(), argv, ctx)
                    .await?;
                if !existed && irori_runtime::is_prefix(&prefix) {
                    self.bus.emit(Event::PrefixesChanged);
                }
                Ok(())
            }
        }
    }

    /// Open a forwarded link (`ddnet:…`) in `prefix`. Delegates to
    /// `Backend::open_windows_uri` when an installed game managed by Irori
    /// uses `prefix`, otherwise runs with the launcher's, former game's, or
    /// default Wine build (creating the prefix automatically if needed).
    pub(crate) async fn open_windows_uri_in_prefix(&self, prefix: &Path, uri: &str) -> Result<()> {
        ensure!(
            irori_runtime::windows_uri::is_forwarded_uri(uri),
            "Irori doesn't open this kind of link in a Wine prefix"
        );
        ensure!(
            HostPlatform::current().needs_wine(InstallPlatform::Windows),
            "Windows opens these links natively"
        );
        match self.resolve_prefix_target(prefix).await? {
            PrefixTarget::InstalledGame(id) => self.open_windows_uri(&id, uri).await,
            PrefixTarget::Standalone { prefix, settings } => {
                let existed = irori_runtime::is_prefix(&prefix);
                let lock = self.prefix_lock(&prefix);
                let _prefix_guard = lock.lock_owned().await;
                let app = self.settings.app();
                let mut ctx = OpContext::detached();
                ctx.settings = Some(Arc::new((*settings).clone()));
                irori_runtime::open_uri_in_prefix_dir(&app, &settings, prefix.clone(), uri, ctx)
                    .await?;
                if !existed && irori_runtime::is_prefix(&prefix) {
                    self.bus.emit(Event::PrefixesChanged);
                }
                Ok(())
            }
        }
    }

    async fn resolve_prefix_target(&self, prefix: &Path) -> Result<PrefixTarget> {
        self.resolve_prefix_target_on(HostPlatform::current(), prefix)
            .await
    }

    async fn resolve_prefix_target_on(
        &self,
        host: HostPlatform,
        prefix: &Path,
    ) -> Result<PrefixTarget> {
        let app = self.settings.app();
        let settings = self.settings.clone();
        let registry = self.registry();
        let games: Vec<Arc<GameInfo>> = self
            .library()
            .all_games()
            .filter(|g| !g.is_dlc)
            .cloned()
            .collect();
        let recent = self.userdata.snapshot().recent.clone();
        let requested = prefix.to_path_buf();
        let launchers_state = Paths::get()
            .store_config_dir(&Runner::Launchers)
            .join("launchers.json");
        irori_core::task::spawn_blocking(move || {
            let target = resolve(&requested);
            let recent_rank = |id: &GameId| {
                let key = id.key();
                recent.iter().position(|k| *k == key).unwrap_or(usize::MAX)
            };

            let mut installed_matches: Vec<(usize, String, GameId)> = Vec::new();
            for game in &games {
                if !opens_windows_files_on(host, game) {
                    continue;
                }
                let id = game.id();
                let gs = settings.game(&id);
                let game_prefix = resolve(&irori_runtime::prefix_path(&app, &gs, game));
                if same_prefix_path(&game_prefix, &target) {
                    installed_matches.push((recent_rank(&id), game.sort_title.clone(), id));
                }
            }
            if let Some((_, _, id)) = installed_matches
                .into_iter()
                .min_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)))
            {
                return Ok(PrefixTarget::InstalledGame(id));
            }

            if let Ok(Some(file)) = json_store::read::<LaunchersFile>(&launchers_state)
                && let Some(setup) = file.setups.into_values().find(|s| {
                    !s.prefix.as_os_str().is_empty()
                        && same_prefix_path(&resolve(&s.prefix), &target)
                })
            {
                let mut gs = GameSettingsOverrides(setup.settings).apply(&app.game);
                if setup.wine.is_set() {
                    gs.wine_version = setup.wine;
                }
                gs.wine_prefix = target.to_string_lossy().into_owned();
                return Ok(PrefixTarget::Standalone {
                    prefix: target,
                    settings: Box::new(gs),
                });
            }

            let default_target = resolve(&default_windows_file_prefix(&app));
            let is_default = same_prefix_path(&target, &default_target);
            let managed_rec = registry.find_by_path(&target);
            let exists_on_disk = irori_runtime::is_prefix(&target);
            ensure!(
                is_default || managed_rec.is_some() || exists_on_disk,
                "{} is not a Wine prefix",
                requested.display()
            );

            if exists_on_disk {
                let mut former_matches: Vec<(u8, usize, String, GameId)> = Vec::new();
                for game in &games {
                    if game.is_installed {
                        continue;
                    }
                    let platform = game
                        .installed_platform()
                        .unwrap_or(InstallPlatform::Windows);
                    if !uses_prefix_on(host, game.runner(), platform, game.browser_url.is_some()) {
                        continue;
                    }
                    let id = game.id();
                    let candidate = settings
                        .game_string_override(&id, "winePrefix")
                        .map(|s| s.trim().to_owned())
                        .filter(|s| !s.is_empty())
                        .map(|s| irori_core::paths::expand_home(&s))
                        .unwrap_or_else(|| irori_runtime::default_prefix(&app, game));
                    if same_prefix_path(&resolve(&candidate), &target) {
                        let runner_rank = u8::from(game.runner() != Runner::Sideload);
                        former_matches.push((
                            runner_rank,
                            recent_rank(&id),
                            game.sort_title.clone(),
                            id,
                        ));
                    }
                }
                if let Some((_, _, _, id)) = former_matches.into_iter().min_by(|a, b| {
                    a.0.cmp(&b.0)
                        .then_with(|| a.1.cmp(&b.1))
                        .then_with(|| a.2.cmp(&b.2))
                }) {
                    let mut gs = settings.game(&id);
                    gs.wine_prefix = target.to_string_lossy().into_owned();
                    return Ok(PrefixTarget::Standalone {
                        prefix: target,
                        settings: Box::new(gs),
                    });
                }
            }

            let mut gs = managed_rec
                .map(|r| r.settings.apply(&app.game))
                .unwrap_or_else(|| app.game.clone());
            gs.wine_prefix = target.to_string_lossy().into_owned();
            Ok(PrefixTarget::Standalone {
                prefix: target,
                settings: Box::new(gs),
            })
        })
        .await
        .context("resolving Wine prefix stopped")?
    }

    /// Make Irori the program that opens Windows programs, installers, batch
    /// and registry files for this user, so a double click in the file
    /// manager opens them here. See [`can_open_windows_files_by_default`].
    pub(crate) async fn open_windows_files_by_default(&self) -> Result<()> {
        let launcher = irori_extras::shortcuts::LauncherCommand::detect();
        irori_extras::shortcuts::desktop::register_windows_files(&launcher).await
    }
}

enum PrefixTarget {
    InstalledGame(GameId),
    Standalone {
        prefix: PathBuf,
        settings: Box<GameSettings>,
    },
}

#[derive(Deserialize, Default)]
struct LaunchersFile {
    #[serde(default)]
    setups: BTreeMap<String, LauncherSetup>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LauncherSetup {
    prefix: PathBuf,
    #[serde(default)]
    wine: WineInstallation,
    #[serde(default)]
    settings: serde_json::Map<String, serde_json::Value>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_core::{InstalledInfo, Runner};

    fn game(runner: Runner, platform: Option<InstallPlatform>) -> GameInfo {
        GameInfo {
            app_name: "app".into(),
            runner: Some(runner),
            title: "Game".into(),
            is_installed: platform.is_some(),
            install: platform.map(|platform| InstalledInfo {
                platform,
                install_path: "/games/game".into(),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    #[test]
    fn windows_builds_run_by_irori_open_windows_files() {
        let opens = |g: &GameInfo| opens_windows_files_on(HostPlatform::Linux, g);
        let windows = Some(InstallPlatform::Windows);
        for runner in [
            Runner::Legendary,
            Runner::Gog,
            Runner::Nile,
            Runner::Sideload,
        ] {
            assert!(opens(&game(runner.clone(), windows)), "{runner:?}");
        }
        assert!(opens_windows_files_on(
            HostPlatform::Mac,
            &game(Runner::Gog, windows)
        ));
        // Not installed, native, DLC, a web page, or in someone else's prefix.
        assert!(!opens(&game(Runner::Gog, None)));
        assert!(!opens(&game(Runner::Gog, Some(InstallPlatform::Linux))));
        assert!(!opens(&GameInfo {
            is_dlc: true,
            ..game(Runner::Gog, windows)
        }));
        assert!(!opens(&GameInfo {
            browser_url: Some("https://example.com".into()),
            ..game(Runner::Sideload, windows)
        }));
        assert!(!opens(&game(Runner::Steam, windows)));
        assert!(!opens(&game(Runner::Launchers, windows)));
        assert!(!opens(&game(Runner::Emulation, windows)));
        // Windows runs them itself.
        assert!(!opens_windows_files_on(
            HostPlatform::Windows,
            &game(Runner::Gog, windows)
        ));
    }

    static SETTINGS_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn empty_library_with_missing_default_prefix_still_offers_default_first() {
        let _guard = SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::test_support::init_test_paths();
        let tmp = tempfile::tempdir().unwrap();
        let prefix_root = tmp.path().join("Prefixes");
        let expected_default = prefix_root.join("Default");
        assert!(
            !expected_default.exists(),
            "default prefix folder has not been created on disk yet"
        );

        let b = irori_services::Backend::start_for_tests(|_, _| Vec::new()).unwrap();
        struct ResetSettings(irori_services::Backend);
        impl Drop for ResetSettings {
            fn drop(&mut self) {
                self.0.settings.update_app(|app| {
                    app.game.wine_prefix.clear();
                });
            }
        }
        let _reset = ResetSettings(b.clone());
        b.settings.update_app(|app| {
            app.default_wine_prefix_dir = prefix_root.display().to_string();
            app.game.wine_prefix.clear();
        });

        let svc = Svc(b.clone());
        let rt = b.runtime();

        // Windows host does not offer Wine prefixes.
        let win_list = rt.block_on(svc.windows_file_prefixes_on(HostPlatform::Windows));
        assert!(win_list.is_empty());

        // Linux / macOS hosts always offer the Default Wine Prefix even with an
        // empty library and no prefix directory on disk yet.
        for host in [HostPlatform::Linux, HostPlatform::Mac] {
            let list = rt.block_on(svc.windows_file_prefixes_on(host));
            assert_eq!(list.len(), 1, "{host:?}: {list:?}");
            assert!(list[0].is_default);
            assert_eq!(list[0].name(), "Default");
            assert_eq!(list[0].path, expected_default);
            assert!(list[0].games.is_empty());
        }

        // Resolving that non-existent default prefix succeeds as Standalone,
        // while an arbitrary non-existent folder is still rejected.
        let target = rt
            .block_on(svc.resolve_prefix_target_on(HostPlatform::Linux, &expected_default))
            .expect("uncreated default prefix resolves cleanly");
        match target {
            PrefixTarget::Standalone { prefix, settings } => {
                assert_eq!(prefix, expected_default);
                assert_eq!(settings.wine_prefix, expected_default.to_string_lossy());
            }
            PrefixTarget::InstalledGame(id) => {
                panic!("expected Standalone for empty library, got InstalledGame({id:?})")
            }
        }

        let bogus = tmp.path().join("NotAPrefix");
        let err = match rt.block_on(svc.resolve_prefix_target_on(HostPlatform::Linux, &bogus)) {
            Ok(_) => panic!("arbitrary uncreated folder must be rejected"),
            Err(err) => err,
        };
        assert!(
            err.to_string().contains("is not a Wine prefix"),
            "unexpected error: {err:#}"
        );

        // When a custom global shared prefix (`app.game.wine_prefix`) is configured
        // and not created on disk yet, it becomes the `is_default` entry instead.
        let custom_shared = tmp.path().join("SharedCustom");
        b.settings.update_app(|app| {
            app.game.wine_prefix = custom_shared.display().to_string();
        });
        let custom_list = rt.block_on(svc.windows_file_prefixes_on(HostPlatform::Linux));
        assert_eq!(custom_list.len(), 1);
        assert!(custom_list[0].is_default);
        assert_eq!(custom_list[0].path, custom_shared);
    }

    #[test]
    fn default_prefix_sorts_first_ahead_of_alphabetically_earlier_games() {
        use crate::test_support::{StubStore, win_game};

        let _guard = SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::test_support::init_test_paths();
        let tmp = tempfile::tempdir().unwrap();
        let prefix_root = tmp.path().join("Prefixes");

        let alan_wake = win_game(Runner::Gog, "alan-wake", "Alan Wake");
        let alan_id = alan_wake.id();
        let hades = win_game(Runner::Legendary, "hades", "Hades");
        let store_gog: irori_settings_schema::DynStore =
            Arc::new(StubStore::new(Runner::Gog, vec![alan_wake]));
        let store_epic: irori_settings_schema::DynStore =
            Arc::new(StubStore::new(Runner::Legendary, vec![hades]));

        let b = irori_services::Backend::start_for_tests(move |_, _| vec![store_gog, store_epic])
            .unwrap();
        b.settings.update_app(|app| {
            app.default_wine_prefix_dir = prefix_root.display().to_string();
            app.game.wine_prefix.clear();
        });

        let svc = Svc(b.clone());
        let rt = b.runtime();
        assert!(rt.block_on(b.wait_until_stores_ready(std::time::Duration::from_secs(5))));

        let list = rt.block_on(svc.windows_file_prefixes_on(HostPlatform::Linux));
        let names: Vec<String> = list.iter().map(PrefixEntry::name).collect();
        assert_eq!(names, ["Default", "Alan Wake", "Hades"]);
        assert!(list[0].is_default);
        assert!(!list[1].is_default);
        assert!(!list[2].is_default);

        // If an installed game explicitly uses the default prefix path, opening a
        // file there delegates to that installed game (`PrefixTarget::InstalledGame`).
        let default_pfx = prefix_root.join("Default");
        b.settings.set_game_value(
            &alan_id,
            "winePrefix",
            Some(serde_json::Value::String(default_pfx.display().to_string())),
        );
        let merged = rt.block_on(svc.windows_file_prefixes_on(HostPlatform::Linux));
        assert_eq!(merged[0].path, default_pfx);
        assert!(merged[0].is_default);
        assert_eq!(merged[0].games.len(), 1);
        assert_eq!(merged[0].games[0].0, alan_id);
        match rt
            .block_on(svc.resolve_prefix_target_on(HostPlatform::Linux, &default_pfx))
            .unwrap()
        {
            PrefixTarget::InstalledGame(id) => assert_eq!(id, alan_id),
            PrefixTarget::Standalone { .. } => {
                panic!("expected InstalledGame when Alan Wake uses the default prefix")
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn opening_exe_in_missing_default_prefix_creates_prefix_and_runs_cleanly() {
        use crate::PrefixServiceExt as _;
        use std::os::unix::fs::PermissionsExt as _;

        crate::test_support::init_test_paths();
        let tmp = tempfile::tempdir().unwrap();
        let prefix_root = tmp.path().join("Prefixes");
        let default_pfx = prefix_root.join("Default");
        assert!(!default_pfx.exists());

        let run_log = tmp.path().join("default-runs.log");
        let fake_wine = tmp.path().join("fake-wine");
        let script = format!(
            "#!/bin/sh\n\
             case \"$*\" in\n\
               *wineboot*)\n\
                 mkdir -p \"$WINEPREFIX/dosdevices\" \"$WINEPREFIX/drive_c\"\n\
                 : > \"$WINEPREFIX/system.reg\"\n\
                 : > \"$WINEPREFIX/user.reg\"\n\
                 : > \"$WINEPREFIX/userdef.reg\"\n\
                 echo \"boot:$WINEPREFIX\" >> \"{log}\"\n\
                 exit 0\n\
                 ;;\n\
             esac\n\
             echo \"run:$WINEPREFIX:$*\" >> \"{log}\"\n\
             exit 0\n",
            log = run_log.display()
        );
        std::fs::write(&fake_wine, script).unwrap();
        std::fs::set_permissions(&fake_wine, std::fs::Permissions::from_mode(0o755)).unwrap();

        let fake_wineserver = tmp.path().join("fake-wineserver");
        std::fs::write(&fake_wineserver, "#!/bin/sh\nexit 0\n").unwrap();
        std::fs::set_permissions(&fake_wineserver, std::fs::Permissions::from_mode(0o755)).unwrap();

        let _guard = SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let b = irori_services::Backend::start_for_tests(|_, _| Vec::new()).unwrap();
        b.settings.update_app(|app| {
            app.default_wine_prefix_dir = prefix_root.display().to_string();
            app.game.wine_prefix.clear();
            app.game.disable_umu = true;
            app.game.wine_version = WineInstallation {
                bin: fake_wine.display().to_string(),
                wineserver: Some(fake_wineserver.display().to_string()),
                name: "Fake Wine".into(),
                kind: irori_core::WineKind::Wine,
                ..Default::default()
            };
        });

        let rt = b.runtime();
        let list = rt.block_on(b.windows_file_prefixes());
        assert_eq!(list.len(), 1);
        assert!(list[0].is_default);
        assert_eq!(list[0].path, default_pfx);

        let exe = tmp.path().join("StandaloneSetup.exe");
        std::fs::write(&exe, b"MZ").unwrap();

        rt.block_on(b.open_windows_file_in_prefix(&default_pfx, &exe))
            .expect("opening .exe auto-creates default prefix and launches");

        assert!(
            irori_runtime::is_prefix(&default_pfx),
            "default prefix was initialised on disk"
        );

        rt.block_on(b.open_windows_uri_in_prefix(&default_pfx, "ddnet:[::1]:8303"))
            .expect("opening forwarded URI runs in newly created default prefix");

        let log_text = rt.block_on(async {
            let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
            loop {
                if let Ok(text) = std::fs::read_to_string(&run_log)
                    && text.lines().count() >= 3
                {
                    return text;
                }
                if tokio::time::Instant::now() >= deadline {
                    return std::fs::read_to_string(&run_log).unwrap_or_default();
                }
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        });
        assert!(
            log_text.contains(&format!("boot:{}", default_pfx.display())),
            "wineboot initialised default prefix:\n{log_text}"
        );
        assert!(
            log_text.contains("StandaloneSetup.exe"),
            ".exe ran inside default prefix:\n{log_text}"
        );
        assert!(
            log_text.contains("ddnet:[::1]:8303"),
            "forwarded URI ran inside default prefix:\n{log_text}"
        );

        // Even after `Default` exists on disk while `app.game.wine_prefix` is empty,
        // `windows_file_prefixes` continues to mark it `is_default: true` at the top.
        let after_list = rt.block_on(b.windows_file_prefixes());
        assert_eq!(after_list.len(), 1);
        assert!(after_list[0].is_default);
    }
}
