//! Windows files opened with Irori from the file manager (a double-clicked
//! `.exe`, `.msi`, `.bat`, `.cmd` or `.reg`) and links of other programs'
//! schemes pointed at Irori: which games can open them, opening one in a
//! game's Wine prefix, and making Irori the program that opens the files.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result, ensure};
use irori_core::{
    CancellationToken, GameId, GameInfo, HostPlatform, InstallPlatform, Paths, Runner,
};
use irori_core_io::json_store;
use irori_runtime::Target;
use irori_settings_schema::{GameSettings, GameSettingsOverrides, OpContext, WineInstallation};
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

    /// Every Wine prefix a Windows file or forwarded URI can open in: the same
    /// on-disk prefixes as [`Backend::wine_prefixes`] (Wine manager → Prefixes),
    /// plus any installed Windows game managed by Irori whose prefix has not
    /// been initialised on disk yet.
    pub(crate) async fn windows_file_prefixes(&self) -> Vec<PrefixEntry> {
        if !HostPlatform::current().needs_wine(InstallPlatform::Windows) {
            return Vec::new();
        }
        let existing = self.wine_prefixes().await;
        let app = self.settings.app();
        let settings = self.settings.clone();
        let installed: Vec<Arc<GameInfo>> = self
            .library()
            .all_games()
            .filter(|g| opens_windows_files(g))
            .cloned()
            .collect();
        irori_core::task::spawn_blocking(move || {
            let mut by_path: BTreeMap<PathBuf, PrefixEntry> = existing
                .into_iter()
                .map(|entry| (entry.path.clone(), entry))
                .collect();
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
            irori_core::util::sort_by_key(&mut list, |e| e.name().to_lowercase());
            list
        })
        .await
        .unwrap_or_default()
    }

    /// Open a Windows file in `prefix`. When an installed Windows game managed
    /// by Irori uses `prefix`, delegates to `Backend::open_windows_file` so
    /// the run uses that game's settings, logs and running-state tracking.
    /// Otherwise runs with the third-party launcher's or former game's Wine
    /// build, falling back to the global default Wine build.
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
                let app = self.settings.app();
                let mut ctx = OpContext::detached();
                ctx.settings = Some(Arc::new((*settings).clone()));
                irori_runtime::run_in_prefix_dir(&app, &settings, prefix, argv, ctx)
                    .await
                    .map(|_| ())
            }
        }
    }

    /// Open a forwarded link (`ddnet:…`) in `prefix`. Delegates to
    /// `Backend::open_windows_uri` when an installed game managed by Irori
    /// uses `prefix`, otherwise runs with the launcher's, former game's, or
    /// default Wine build.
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
                let app = self.settings.app();
                let mut ctx = OpContext::detached();
                ctx.settings = Some(Arc::new((*settings).clone()));
                irori_runtime::open_uri_in_prefix_dir(&app, &settings, prefix, uri, ctx)
                    .await
                    .map(|_| ())
            }
        }
    }

    async fn resolve_prefix_target(&self, prefix: &Path) -> Result<PrefixTarget> {
        let app = self.settings.app();
        let settings = self.settings.clone();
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
                if !opens_windows_files(game) {
                    continue;
                }
                let id = game.id();
                let gs = settings.game(&id);
                if resolve(&irori_runtime::prefix_path(&app, &gs, game)) == target {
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
                && let Some(setup) = file
                    .setups
                    .into_values()
                    .find(|s| !s.prefix.as_os_str().is_empty() && resolve(&s.prefix) == target)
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

            ensure!(
                irori_runtime::is_prefix(&target),
                "{} is not a Wine prefix",
                requested.display()
            );

            let mut former_matches: Vec<(u8, usize, String, GameId)> = Vec::new();
            for game in &games {
                if game.is_installed {
                    continue;
                }
                let platform = game
                    .installed_platform()
                    .unwrap_or(InstallPlatform::Windows);
                if !uses_prefix(game.runner(), platform, game.browser_url.is_some()) {
                    continue;
                }
                let id = game.id();
                let candidate = settings
                    .game_string_override(&id, "winePrefix")
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty())
                    .map(|s| irori_core::paths::expand_home(&s))
                    .unwrap_or_else(|| irori_runtime::default_prefix(&app, game));
                if resolve(&candidate) == target {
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

            let mut gs = app.game.clone();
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
}
