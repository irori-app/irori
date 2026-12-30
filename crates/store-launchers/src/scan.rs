//! Scanning installed launchers/games, file watching, and building library entries.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use irori_core::{
    Event, GameInfo, InstallPlatform, InstalledInfo, Notice, NoticeLevel, Runner, util,
};
use irori_launchers_data::xbox::{self, XboxGame};
use irori_launchers_data::{
    InstalledGame, Launcher, OwnedGame, Registry, ScanReport, SignIn, rockstar,
};

use crate::setup::wine_root;
use crate::xbox_account;
use crate::{LaunchersStore, STEAM_CDN, Setup, State, watch};

impl LaunchersStore {
    /// Read every set-up launcher's local data again.
    pub(crate) async fn rescan(&self) {
        self.rescan_inner(true).await;
    }

    /// Read every set-up launcher's local data again, emitting a library event
    /// only when something actually changed (used by background watchers).
    pub(crate) async fn rescan_if_changed(&self) {
        self.rescan_inner(false).await;
    }

    pub(crate) async fn rescan_inner(&self, always_emit: bool) {
        let setups = self.state.read().setups.clone();
        let report = if !cfg!(windows) && setups.is_empty() {
            Scan::default()
        } else {
            irori_core::task::spawn_blocking(move || Scan::run(&setups))
                .await
                .unwrap_or_default()
        };
        let (changed, has_games, missing_sizes) = {
            let mut s = self.state.write();
            let changed = s.found != report.games
                || s.owned != report.owned
                || s.sign_in != report.sign_in
                || s.warnings != report.warnings
                || s.xbox != report.xbox
                || s.xbox_app != report.xbox_app;
            s.found = report.games;
            s.owned = report.owned;
            s.sign_in = report.sign_in;
            s.warnings = report.warnings;
            s.xbox = report.xbox;
            s.xbox_app = report.xbox_app;
            if changed || (always_emit && (!s.account.is_empty() || !s.games.is_empty())) {
                s.games = library(&s);
            }
            let has_games = !s.games.is_empty();
            let missing_sizes = s
                .xbox
                .iter()
                .map(|g| (g.install_dir.clone(), g.version.clone()))
                .filter(|key| !s.sizes.contains_key(key))
                .collect::<Vec<_>>();
            (changed, has_games, missing_sizes)
        };
        self.watch_launchers();
        if changed || (always_emit && has_games) {
            self.bus.emit(Event::LibraryChanged(Runner::Launchers));
        }
        if !missing_sizes.is_empty() {
            self.measure(missing_sizes);
        }
    }

    /// Rescan once a spawned launcher process exits (event-driven via Tokio's
    /// child wait, no polling).
    pub(crate) fn watch_process_exit(&self, mut child: tokio::process::Child) {
        let handle = self
            .runtime
            .lock()
            .clone()
            .or_else(|| tokio::runtime::Handle::try_current().ok());
        let Some(rt) = handle else {
            return;
        };
        let me = self.me.clone();
        irori_core::task::spawn_erased_on(
            &rt,
            Box::pin(async move {
                let _ = child.wait().await;
                let Some(store) = me.upgrade() else { return };
                store.rescan_if_changed().await;
            }),
        );
    }

    /// Follow a launcher opened via [`LaunchersStore::open`], stopping its log
    /// capper on exit, rescanning for new games, and warning if it crashes
    /// immediately on startup.
    pub(crate) fn watch_open_exit(
        &self,
        launcher: Launcher,
        mut child: tokio::process::Child,
        log: PathBuf,
        started: Instant,
        bound: Option<irori_core::task::TaskHandle<()>>,
    ) {
        const QUICK_EXIT_WINDOW: Duration = Duration::from_secs(10);
        let handle = self
            .runtime
            .lock()
            .clone()
            .or_else(|| tokio::runtime::Handle::try_current().ok());
        let Some(rt) = handle else {
            if let Some(b) = bound {
                b.abort();
            }
            return;
        };
        let me = self.me.clone();
        irori_core::task::spawn_erased_on(
            &rt,
            Box::pin(async move {
                let status = child.wait().await;
                if let Some(b) = bound {
                    b.abort();
                }
                let Some(store) = me.upgrade() else { return };
                if let Ok(exit) = status
                    && !exit.success()
                    && started.elapsed() < QUICK_EXIT_WINDOW
                {
                    tracing::warn!(
                        "{} exited with {exit}; output in {}",
                        launcher.display_name(),
                        log.display()
                    );
                    store.bus.notice(
                        Notice::new(
                            NoticeLevel::Warning,
                            format!("{} closed unexpectedly", launcher.display_name()),
                        )
                        .message(format!("Check the log at {}", log.display())),
                    );
                }
                store.rescan_if_changed().await;
            }),
        );
    }

    /// Watch each configured launcher's local state files/folders non-recursively
    /// and rescan once writes settle, re-arming when new folders appear.
    pub(crate) fn watch_launchers(&self) {
        if !self.enabled() {
            *self.watcher.lock() = None;
            return;
        }
        let setups = self.state.read().setups.clone();
        let map = watch::build_watch_map(&setups);
        let mut slot = self.watcher.lock();
        if slot.as_ref().is_some_and(|(m, _)| *m == map) {
            return;
        }
        *slot = None;
        if map.is_empty() {
            return;
        }
        let runtime = self
            .runtime
            .lock()
            .clone()
            .or_else(|| tokio::runtime::Handle::try_current().ok());
        let Some(runtime) = runtime else {
            return;
        };
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<()>();
        let watcher = match watch::start(&map, tx) {
            Ok(w) => w,
            Err(e) => {
                tracing::warn!("watching third-party launchers: {e}");
                return;
            }
        };
        let me = self.me.clone();
        irori_core::task::spawn_erased_on(
            &runtime,
            Box::pin(async move {
                while rx.recv().await.is_some() {
                    loop {
                        match tokio::time::timeout(watch::SETTLE, rx.recv()).await {
                            Ok(Some(())) => continue,
                            Ok(None) => return,
                            Err(_) => break,
                        }
                    }
                    let Some(store) = me.upgrade() else { return };
                    if !store.enabled() {
                        return;
                    }
                    store.rescan_if_changed().await;
                }
            }),
        );
        *slot = Some((map, watcher));
    }

    /// Add up the sizes of Xbox games' folders in the background, since a
    /// large game takes a while, then show them.
    pub(crate) fn measure(&self, folders: Vec<(PathBuf, Option<String>)>) {
        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let me = self.me.clone();
        irori_core::task::spawn_erased_on(
            &rt,
            Box::pin(async move {
                let sizes = irori_core::task::spawn_blocking(move || {
                    folders
                        .into_iter()
                        .map(|(dir, version)| {
                            let size = xbox::game_size(&dir);
                            ((dir, version), size)
                        })
                        .collect::<Vec<_>>()
                })
                .await
                .unwrap_or_default();
                let Some(store) = me.upgrade() else { return };
                {
                    let mut s = store.state.write();
                    s.sizes.extend(sizes);
                    s.games = library(&s);
                }
                store.bus.emit(Event::LibraryChanged(Runner::Launchers));
            }),
        );
    }
}

/// Every game the library shows, from what the last scan found and the
/// Xbox account's titles.
pub(crate) fn library(s: &State) -> Vec<Arc<GameInfo>> {
    let mut owned_by_app: HashMap<String, &OwnedGame> = HashMap::with_capacity(s.owned.len());
    for o in &s.owned {
        owned_by_app.entry(o.app_name()).or_insert(o);
    }
    let found_apps: HashSet<String> = s.found.iter().map(InstalledGame::app_name).collect();
    let mut account_by_pfn: HashMap<String, &xbox_account::AccountTitle> =
        HashMap::with_capacity(s.account.len());
    for t in &s.account {
        account_by_pfn
            .entry(t.pfn.to_ascii_lowercase())
            .or_insert(t);
    }
    let xbox_pfns: HashSet<String> = s
        .xbox
        .iter()
        .map(|g| g.family_name.to_ascii_lowercase())
        .collect();

    let launchers = s.found.iter().map(|g| {
        let info = game_info(g);
        match owned_by_app.get(&info.app_name) {
            Some(o) => with_owned_art(info, o),
            None => info,
        }
    });
    let owned_uninstalled = s
        .owned
        .iter()
        .filter(|o| !found_apps.contains(&o.app_name()))
        .map(owned_game_info);
    let xbox = s.xbox.iter().map(|g| {
        let size = s
            .sizes
            .get(&(g.install_dir.clone(), g.version.clone()))
            .copied();
        let info = xbox_game_info(g, size);
        match account_by_pfn.get(&g.family_name.to_ascii_lowercase()) {
            Some(t) => with_account_title(info, t),
            None => info,
        }
    });
    let played = s
        .account
        .iter()
        .filter(|t| !xbox_pfns.contains(&t.pfn.to_ascii_lowercase()))
        .map(account_game_info);
    unique(
        launchers
            .chain(owned_uninstalled)
            .chain(xbox)
            .chain(played)
            .map(Arc::new)
            .collect(),
    )
}

/// The games with one entry per app name, the first kept: two entries
/// with one id would share every per-game state, and the UI keys its
/// elements by it.
fn unique(games: Vec<Arc<GameInfo>>) -> Vec<Arc<GameInfo>> {
    let mut seen = std::collections::HashSet::new();
    let before = games.len();
    let games: Vec<_> = games
        .into_iter()
        .filter(|g| seen.insert(g.app_name.clone()))
        .collect();
    if games.len() != before {
        tracing::warn!(
            "{} launcher games listed twice; showing each once",
            before - games.len()
        );
    }
    games
}

/// An installed Xbox game with what the account knows: the store's cover
/// and hero art over the package's small tiles, and its details where the
/// package has none.
fn with_account_title(info: GameInfo, t: &xbox_account::AccountTitle) -> GameInfo {
    GameInfo {
        art_cover: t.cover.clone().or(info.art_cover),
        art_square: t.square.clone().or(info.art_square),
        art_background: t.background.clone().or(info.art_background),
        art_logo: t.logo.clone().or(info.art_logo),
        developer: info.developer.or_else(|| t.developer.clone()),
        publisher: info.publisher.or_else(|| t.publisher.clone()),
        description: info.description.or_else(|| t.description.clone()),
        store_url: info.store_url.or_else(|| t.store_web_url()),
        release_date: info.release_date.or_else(|| t.release_date.clone()),
        genres: if info.genres.is_empty() {
            t.genres.clone()
        } else {
            info.genres
        },
        ..info
    }
    .finalize()
}

/// A PC game the Xbox account played that isn't installed here: listed,
/// never installed by Irori (the Microsoft Store page installs it).
fn account_game_info(t: &xbox_account::AccountTitle) -> GameInfo {
    GameInfo {
        runner: Some(Runner::Launchers),
        app_name: t.app_name(),
        title: t.name.clone(),
        developer: t.developer.clone(),
        publisher: t.publisher.clone(),
        description: t.description.clone(),
        store_url: t.store_web_url(),
        art_cover: t.cover.clone(),
        art_square: t.square.clone(),
        art_background: t.background.clone(),
        art_logo: t.logo.clone(),
        is_installed: false,
        installable: false,
        third_party_managed_app: Some(xbox::DISPLAY_NAME.to_string()),
        platforms: vec![InstallPlatform::Windows],
        release_date: t.release_date.clone(),
        genres: t.genres.clone(),
        ..Default::default()
    }
    .finalize()
}

/// What a scan of the launchers' data found.
#[derive(Default)]
pub(crate) struct Scan {
    games: Vec<InstalledGame>,
    owned: Vec<OwnedGame>,
    sign_in: BTreeMap<Launcher, SignIn>,
    warnings: Vec<String>,
    xbox: Vec<XboxGame>,
    xbox_app: bool,
}

impl Scan {
    /// Read the launchers' data. Blocking.
    fn run(setups: &BTreeMap<Launcher, Setup>) -> Scan {
        let mut report = ScanReport::default();
        let mut sign_in = BTreeMap::new();
        let mut xbox = xbox::XboxScan::default();
        if cfg!(windows) {
            xbox = xbox::scan_windows();
            report.warnings.append(&mut xbox.warnings);
            let registry = windows_registry();
            let documents: Vec<PathBuf> = std::env::var_os("USERPROFILE")
                .map(|home| PathBuf::from(home).join("Documents"))
                .into_iter()
                .collect();
            for launcher in Launcher::ALL {
                report.merge(launcher.scan_drive(Path::new("C:\\"), &registry));
                sign_in.insert(launcher, launcher.sign_in(&documents));
            }
        } else {
            for (launcher, setup) in setups {
                let root = wine_root(&setup.prefix);
                report.merge(launcher.scan_prefix(&root));
                let documents =
                    irori_launchers_data::user_documents(&irori_launchers_data::drive_c(&root));
                sign_in.insert(*launcher, launcher.sign_in(&documents));
            }
        }
        Scan {
            games: report.games,
            owned: report.owned,
            sign_in,
            warnings: report.warnings,
            xbox: xbox.games,
            xbox_app: xbox.xbox_app,
        }
    }
}

/// The machine-wide registry keys launchers write, exported with `reg`
/// (Windows only; empty elsewhere or when `reg` fails).
fn windows_registry() -> Registry {
    #[cfg(windows)]
    {
        let out = std::env::temp_dir().join("irori-launchers.reg");
        let mut text = String::new();
        for key in [
            r"HKLM\SOFTWARE\WOW6432Node\Ubisoft",
            r"HKLM\SOFTWARE\WOW6432Node\Rockstar Games",
            r"HKLM\SOFTWARE\Rockstar Games",
            r"HKLM\SOFTWARE\WOW6432Node\EA Games",
            r"HKLM\SOFTWARE\EA Games",
            r"HKLM\SOFTWARE\TapTap",
            r"HKLM\SOFTWARE\WOW6432Node\TapTap",
        ] {
            // A short system tool on the blocking scan thread, not a game or
            // a long-running tool, so `irori_core_io::process` isn't needed.
            let mut reg = std::process::Command::new("reg");
            let ok = irori_core::cmd_spec::hide_console(&mut reg)
                .args(["export", key])
                .arg(&out)
                .arg("/y")
                .status()
                .is_ok_and(|s| s.success());
            if ok && let Ok(bytes) = std::fs::read(&out) {
                text.push_str(&decode_reg(&bytes));
                text.push('\n');
            }
        }
        let _ = std::fs::remove_file(&out);
        Registry::parse(&text)
    }
    #[cfg(not(windows))]
    {
        Registry::default()
    }
}

/// `reg export` writes UTF-16 with a byte-order mark.
#[cfg(windows)]
fn decode_reg(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xff, 0xfe]) {
        let (pairs, _) = bytes[2..].as_chunks::<2>();
        let units: Vec<u16> = pairs.iter().map(|c| u16::from_le_bytes(*c)).collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    }
}

/// Add artwork read from the launcher's local configuration cache (e.g.
/// Ubisoft Connect) when the installed entry has none of its own.
fn with_owned_art(info: GameInfo, owned: &OwnedGame) -> GameInfo {
    GameInfo {
        art_cover: info.art_cover.or_else(|| owned.art.cover.clone()),
        art_background: info.art_background.or_else(|| owned.art.background.clone()),
        art_logo: info.art_logo.or_else(|| owned.art.logo.clone()),
        art_icon: info.art_icon.or_else(|| owned.art.icon.clone()),
        ..info
    }
    .finalize()
}

/// An owned but uninstalled game read from a third-party launcher's local
/// cache (such as Ubisoft Connect's `configurations`).
pub(crate) fn owned_game_info(o: &OwnedGame) -> GameInfo {
    GameInfo {
        runner: Some(Runner::Launchers),
        app_name: o.app_name(),
        title: o.title.clone(),
        publisher: Some(o.launcher.display_name().to_string()),
        art_cover: o.art.cover.clone(),
        art_background: o.art.background.clone(),
        art_logo: o.art.logo.clone(),
        art_icon: o.art.icon.clone(),
        is_installed: false,
        installable: o.install.is_some(),
        third_party_managed_app: Some(o.launcher.display_name().to_string()),
        is_ea_managed: o.launcher == Launcher::EaApp,
        is_ubisoft_managed: o.launcher == Launcher::Ubisoft,
        platforms: vec![InstallPlatform::Windows],
        ..Default::default()
    }
    .finalize()
}

/// What the library shows for a launcher's game.
pub(crate) fn game_info(g: &InstalledGame) -> GameInfo {
    let known = (g.launcher == Launcher::Rockstar)
        .then(|| rockstar::title_by_id(&g.id))
        .flatten();
    let art = |file: &str| known.map(|t| format!("{STEAM_CDN}/{}/{file}", t.steam_app_id));
    GameInfo {
        runner: Some(Runner::Launchers),
        app_name: g.app_name(),
        title: g.title.clone(),
        publisher: Some(g.launcher.display_name().to_string()),
        developer: known.map(|_| "Rockstar Games".to_string()),
        art_cover: art("library_600x900_2x.jpg"),
        art_square: art("header.jpg"),
        art_background: art("library_hero.jpg"),
        art_logo: art("logo.png"),
        is_installed: true,
        install: Some(InstalledInfo {
            install_path: g.install_dir.display().to_string(),
            executable: g.executable.clone().unwrap_or_default(),
            platform: InstallPlatform::Windows,
            ..Default::default()
        }),
        installable: false,
        third_party_managed_app: Some(g.launcher.display_name().to_string()),
        is_ea_managed: g.launcher == Launcher::EaApp,
        is_ubisoft_managed: g.launcher == Launcher::Ubisoft,
        platforms: vec![InstallPlatform::Windows],
        folder_name: g
            .install_dir
            .to_string_lossy()
            .rsplit(['\\', '/'])
            .find(|s| !s.is_empty())
            .map(str::to_string),
        ..Default::default()
    }
    .finalize()
}

/// What the library shows for an Xbox game. Its art is the package's own
/// images; a cover from SteamGridDB can replace it as for any game.
pub(crate) fn xbox_game_info(g: &XboxGame, size: Option<u64>) -> GameInfo {
    let file = |p: &Option<PathBuf>| p.as_ref().map(|p| format!("file://{}", p.display()));
    GameInfo {
        runner: Some(Runner::Launchers),
        app_name: g.app_name(),
        title: g.title.clone(),
        publisher: g.publisher.clone(),
        description: g.description.clone(),
        store_url: g.store_web_url(),
        art_square: file(&g.art.square),
        art_background: file(&g.art.wide),
        art_icon: file(&g.art.icon),
        is_installed: true,
        install: Some(InstalledInfo {
            install_path: g.install_dir.display().to_string(),
            executable: g.executable.clone().unwrap_or_default(),
            install_size: size.map(util::format_bytes).unwrap_or_default(),
            install_size_bytes: size.unwrap_or_default(),
            version: g.version.clone().unwrap_or_default(),
            platform: InstallPlatform::Windows,
            ..Default::default()
        }),
        installable: false,
        third_party_managed_app: Some(xbox::DISPLAY_NAME.to_string()),
        platforms: vec![InstallPlatform::Windows],
        version: g.version.clone(),
        folder_name: xbox::game_folder(&g.install_dir)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned()),
        ..Default::default()
    }
    .finalize()
}
