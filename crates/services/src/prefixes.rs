//! The Wine prefixes on this computer and the installed games using each,
//! for the Wine manager's Prefixes tab.
//!
//! A prefix is listed when it sits in the prefix folder, is the game
//! defaults' prefix, a third-party launcher's, or the prefix an installed
//! game runs in. Only installed games count as using one: a game that was
//! uninstalled says only that the prefix was its own, so the user can tell a
//! prefix worth keeping from one that is left over. Games that run natively,
//! in a browser, or through Steam (whose Proton prefixes are Steam's) use
//! none. Listing reads folder names only; sizes stay with Settings → Storage.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use irori_core::settings::{AppSettings, GameSettingsOverrides};
use irori_core::{GameId, HostPlatform, InstallPlatform, Paths, Runner};

use crate::Backend;
use crate::storage::{paths_in_json, resolve};

/// One prefix and who uses it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrefixEntry {
    pub path: PathBuf,
    /// Installed games that run in it, by title.
    pub games: Vec<(GameId, String)>,
    /// Games no longer installed whose prefix it was, by title.
    pub former: Vec<String>,
    /// The game defaults' prefix (`winePrefix`).
    pub is_default: bool,
    /// A third-party launcher was set up in it.
    pub is_launcher: bool,
}

/// An installed Wine game currently inheriting the global default prefix whose
/// active prefix on disk would change if `app.game.wine_prefix` changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AffectedDefaultPrefixGame {
    pub id: GameId,
    pub title: String,
    pub current_prefix: PathBuf,
}

impl PrefixEntry {
    /// The folder name.
    pub fn name(&self) -> String {
        self.path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.path.display().to_string())
    }

    /// Nothing installed uses it.
    pub fn unused(&self) -> bool {
        self.games.is_empty() && !self.is_default && !self.is_launcher
    }
}

/// What the list is built from; paths as settings and stores name them.
#[derive(Debug, Default)]
struct Sources {
    /// Prefixes found in the prefix folder.
    found: Vec<PathBuf>,
    /// Installed games: their prefix and their folder (a launcher's game
    /// lives inside its launcher's prefix).
    installed: Vec<(GameId, String, PathBuf, Option<PathBuf>)>,
    /// Games not installed, by their default prefix.
    former: Vec<(String, PathBuf)>,
    default: Option<PathBuf>,
    launchers: Vec<PathBuf>,
}

/// The folder containing `drive_c` inside a Wine/Proton prefix: `<prefix>`
/// itself for Wine/CrossOver/umu, or `<prefix>/pfx` for direct Proton. `None`
/// until the prefix has been created.
pub fn wine_prefix_root(prefix: &Path) -> Option<PathBuf> {
    let has_drive = |dir: &Path| dir.join("drive_c").is_dir();
    if has_drive(prefix) {
        Some(prefix.to_path_buf())
    } else {
        let pfx = prefix.join("pfx");
        has_drive(&pfx).then_some(pfx)
    }
}

/// The folder Irori makes prefixes in: `defaultWinePrefixDir`, else
/// `Prefixes` in the install folder.
fn prefix_root(app: &AppSettings) -> PathBuf {
    if app.default_wine_prefix_dir.is_empty() {
        irori_core::paths::expand_home(&app.default_install_path).join("Prefixes")
    } else {
        irori_core::paths::expand_home(&app.default_wine_prefix_dir)
    }
}

/// Group the sources into entries, each path once, by name. `exists` says
/// whether a path is a prefix (tests answer without a disk).
fn entries(sources: Sources, exists: impl Fn(&Path) -> bool) -> Vec<PrefixEntry> {
    let mut by_path: BTreeMap<PathBuf, PrefixEntry> = BTreeMap::new();
    fn entry<'a>(map: &'a mut BTreeMap<PathBuf, PrefixEntry>, path: &Path) -> &'a mut PrefixEntry {
        map.entry(path.to_path_buf())
            .or_insert_with(|| PrefixEntry {
                path: path.to_path_buf(),
                games: Vec::new(),
                former: Vec::new(),
                is_default: false,
                is_launcher: false,
            })
    }
    for path in sources.found.iter().filter(|p| exists(p)) {
        entry(&mut by_path, path);
    }
    if let Some(default) = sources.default.as_deref().filter(|p| exists(p)) {
        entry(&mut by_path, default).is_default = true;
    }
    for launcher in sources.launchers.iter().filter(|p| exists(p)) {
        entry(&mut by_path, launcher).is_launcher = true;
    }
    for (id, title, prefix, folder) in &sources.installed {
        if exists(prefix) {
            entry(&mut by_path, prefix);
        }
        // Its own prefix, and any prefix its folder lies in.
        for e in by_path.values_mut() {
            let inside = folder.as_deref().is_some_and(|f| f.starts_with(&e.path));
            if (&e.path == prefix || inside) && !e.games.iter().any(|(g, _)| g == id) {
                e.games.push((id.clone(), title.clone()));
            }
        }
    }
    for (title, prefix) in &sources.former {
        if let Some(e) = by_path.get_mut(prefix)
            && !e.games.iter().any(|(_, t)| t == title)
        {
            e.former.push(title.clone());
        }
    }
    let mut list: Vec<PrefixEntry> = by_path.into_values().collect();
    for e in &mut list {
        irori_core::util::sort_by_key(&mut e.games, |(_, t)| t.to_lowercase());
        irori_core::util::sort_by_key(&mut e.former, |t| t.to_lowercase());
    }
    irori_core::util::sort_by_key(&mut list, |e| e.name().to_lowercase());
    list
}

/// Whether a game of this platform and runner runs in a prefix Irori makes.
pub(crate) fn uses_prefix(runner: Runner, platform: InstallPlatform, browser: bool) -> bool {
    runner != Runner::Steam
        && runner != Runner::Emulation
        && !browser
        && HostPlatform::current().needs_wine(platform)
}

/// Extract the pinned Wine/Proton binary path from a game's overrides when
/// `wineVersion` is explicitly overridden with a non-empty `bin`.
fn pinned_wine_bin(overrides: &GameSettingsOverrides) -> Option<String> {
    overrides
        .0
        .get("wineVersion")
        .and_then(|v| v.get("bin"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
}

/// Group installed games by their pinned Wine/Proton binary path, sorted
/// alphabetically within each bucket.
fn group_pinned_games(
    items: impl IntoIterator<Item = (String, GameId, String)>,
) -> HashMap<String, Vec<(GameId, String)>> {
    let mut by_bin: HashMap<String, Vec<(GameId, String)>> = HashMap::new();
    for (bin, id, title) in items {
        let bucket = by_bin.entry(bin).or_default();
        if !bucket.iter().any(|(existing, _)| existing == &id) {
            bucket.push((id, title));
        }
    }
    for games in by_bin.values_mut() {
        irori_core::util::sort_by_key(games, |(_, title)| title.to_lowercase());
    }
    by_bin
}

impl Backend {
    /// Installed Wine / Proton compatibility tools visible to this host.
    pub async fn wine_installations(&self) -> Vec<irori_core::settings::WineInstallation> {
        let app = self.settings.app();
        irori_runtime::wine_installations(&app).await
    }

    /// Installed non-DLC games explicitly pinned to a specific Wine or Proton
    /// binary via per-game `wineVersion` overrides, keyed by `bin` path.
    pub async fn wine_pinned_games(&self) -> HashMap<String, Vec<(GameId, String)>> {
        let settings = self.settings.clone();
        let games: Vec<(GameId, String)> = self
            .library()
            .all_games()
            .filter(|g| !g.is_dlc && g.is_installed)
            .filter(|game| {
                let platform = game
                    .installed_platform()
                    .unwrap_or(InstallPlatform::Windows);
                uses_prefix(game.runner(), platform, game.browser_url.is_some())
            })
            .map(|g| (g.id(), g.title.clone()))
            .collect();
        irori_core::task::spawn_blocking(move || {
            let pinned = games.into_iter().filter_map(|(id, title)| {
                let bin = pinned_wine_bin(&settings.overrides(&id))?;
                Some((bin, id, title))
            });
            group_pinned_games(pinned)
        })
        .await
        .unwrap_or_default()
    }

    /// The Wine and Proton builds on this computer; none in tests, which
    /// never look at the user's folders.
    pub async fn wine_builds(&self) -> Vec<irori_runtime::DiscoveredWine> {
        if self.isolated {
            return Vec::new();
        }
        irori_runtime::discovery::discover(&self.settings.app()).await
    }

    /// Every Wine prefix on this computer with the installed games that use
    /// it, by name. Reads folders, so it runs on a blocking thread.
    pub async fn wine_prefixes(&self) -> Vec<PrefixEntry> {
        let app = self.settings.app();
        let settings = self.settings.clone();
        let games: Vec<_> = self
            .library()
            .all_games()
            .filter(|g| !g.is_dlc)
            .filter(|game| {
                let platform = game
                    .installed_platform()
                    .unwrap_or(InstallPlatform::Windows);
                uses_prefix(game.runner(), platform, game.browser_url.is_some())
            })
            .cloned()
            .collect();
        let root = prefix_root(&app);
        let default = app.game.wine_prefix.trim();
        let default_prefix = (!default.is_empty()).then(|| irori_core::paths::expand_home(default));
        let launchers_state = Paths::get()
            .store_config_dir(&Runner::Launchers)
            .join("launchers.json");
        irori_core::task::spawn_blocking(move || {
            let mut sources = Sources {
                default: default_prefix,
                ..Sources::default()
            };
            if let Ok(Some(state)) =
                irori_core::json_store::read::<serde_json::Value>(&launchers_state)
            {
                paths_in_json(&state, &mut sources.launchers);
            }
            sources.found = std::fs::read_dir(&root)
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect();
            for game in &games {
                let id = game.id();
                if game.is_installed {
                    let gs = settings.game(&id);
                    let prefix = irori_runtime::prefix_path(&app, &gs, game);
                    sources
                        .installed
                        .push((id, game.title.clone(), prefix, game.install_path()));
                } else if let Some(custom) = settings
                    .game_string_override(&id, "winePrefix")
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty())
                {
                    let prefix = irori_core::paths::expand_home(&custom);
                    sources.found.push(prefix.clone());
                    sources.former.push((game.title.clone(), prefix));
                } else {
                    sources.former.push((
                        game.title.clone(),
                        irori_runtime::default_prefix(&app, game),
                    ));
                }
            }
            // One spelling of each path, links followed, so a game naming its
            // prefix through a link still finds it.
            let canon = |p: &mut PathBuf| *p = resolve(p);
            sources.found.iter_mut().for_each(canon);
            sources.launchers.iter_mut().for_each(canon);
            sources.default.iter_mut().for_each(canon);
            for (_, _, prefix, folder) in &mut sources.installed {
                canon(prefix);
                folder.iter_mut().for_each(canon);
            }
            for (_, prefix) in &mut sources.former {
                canon(prefix);
            }
            entries(sources, irori_runtime::is_prefix)
        })
        .await
        .unwrap_or_default()
    }

    /// Installed non-DLC Windows games that currently inherit the global default
    /// prefix, whose resolved prefix already exists on disk, and whose prefix
    /// would change if `app.game.wine_prefix` changed to `next_shared_prefix`.
    /// Runs disk checks off the UI thread.
    pub async fn games_affected_by_default_prefix_change(
        &self,
        next_shared_prefix: Option<&str>,
    ) -> Vec<AffectedDefaultPrefixGame> {
        let app = self.settings.app();
        let next_raw = next_shared_prefix
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_default();
        if app.game.wine_prefix.trim() == next_raw {
            return Vec::new();
        }
        let mut next_app = (*app).clone();
        next_app.game.wine_prefix = next_raw;
        let settings = self.settings.clone();
        let games: Vec<_> = self
            .library()
            .all_games()
            .filter(|g| !g.is_dlc && g.is_installed)
            .filter(|game| {
                let platform = game
                    .installed_platform()
                    .unwrap_or(InstallPlatform::Windows);
                uses_prefix(game.runner(), platform, game.browser_url.is_some())
            })
            .cloned()
            .collect();
        irori_core::task::spawn_blocking(move || {
            let mut affected = Vec::new();
            for game in &games {
                let id = game.id();
                let overrides = settings.overrides(&id);
                if overrides.is_overridden("winePrefix") {
                    continue;
                }
                let current_gs = settings.game(&id);
                let current = irori_runtime::prefix_path(&app, &current_gs, game);
                let mut next_gs = current_gs.clone();
                next_gs.wine_prefix = next_app.game.wine_prefix.clone();
                let next = irori_runtime::prefix_path(&next_app, &next_gs, game);
                if resolve(&current) != resolve(&next) && irori_runtime::is_prefix(&current) {
                    affected.push(AffectedDefaultPrefixGame {
                        id,
                        title: game.title.clone(),
                        current_prefix: current,
                    });
                }
            }
            affected.sort_by(|a, b| {
                a.title
                    .to_lowercase()
                    .cmp(&b.title.to_lowercase())
                    .then_with(|| a.id.cmp(&b.id))
            });
            affected
        })
        .await
        .unwrap_or_default()
    }

    /// Update the global default Wine prefix (`None` = per-game prefixes,
    /// `Some(path)` = shared prefix). Any games in `keep_existing` have their
    /// current prefix path saved as a per-game `winePrefix` override first so
    /// their local saves and configs stay intact.
    pub fn switch_default_wine_prefix(
        &self,
        next_shared_prefix: Option<String>,
        keep_existing: &[AffectedDefaultPrefixGame],
    ) {
        for game in keep_existing {
            self.settings.set_game_value(
                &game.id,
                "winePrefix",
                Some(serde_json::Value::String(
                    game.current_prefix.to_string_lossy().into_owned(),
                )),
            );
        }
        let next = next_shared_prefix
            .map(|p| p.trim().to_owned())
            .filter(|p| !p.is_empty())
            .unwrap_or_default();
        self.settings.update_app(|s| s.game.wine_prefix = next);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(app: &str) -> GameId {
        GameId::new(Runner::Gog, app)
    }

    fn p(s: &str) -> PathBuf {
        PathBuf::from(s)
    }

    fn sources() -> Sources {
        Sources {
            found: vec![
                p("/p/Hades"),
                p("/p/Old"),
                p("/p/Battle.net"),
                p("/p/notes"),
            ],
            installed: vec![
                (
                    id("hades"),
                    "Hades".into(),
                    p("/p/Hades"),
                    Some(p("/g/Hades")),
                ),
                (
                    id("hades2"),
                    "Hades II".into(),
                    p("/p/Hades"),
                    Some(p("/g/Hades II")),
                ),
                (
                    GameId::new(Runner::Launchers, "battlenet:wow"),
                    "World of Warcraft".into(),
                    p("/p/Battle.net"),
                    Some(p("/p/Battle.net/drive_c/Program Files/WoW")),
                ),
                (id("own"), "Own".into(), p("/elsewhere/own"), None),
            ],
            former: vec![
                ("Old Game".into(), p("/p/Old")),
                ("Hades".into(), p("/p/Hades")),
            ],
            default: Some(p("/p/Default")),
            launchers: vec![p("/p/Battle.net"), p("/t/wine/bin/wine")],
        }
    }

    fn exists(path: &Path) -> bool {
        // Folders that aren't prefixes (notes) and Wine programs aren't listed.
        !path.ends_with("notes") && !path.starts_with("/t")
    }

    #[test]
    fn lists_each_prefix_once_with_the_installed_games_using_it() {
        let list = entries(sources(), exists);
        let names: Vec<String> = list.iter().map(PrefixEntry::name).collect();
        assert_eq!(names, ["Battle.net", "Default", "Hades", "Old", "own"]);
        let hades = &list[2];
        let titles: Vec<&str> = hades.games.iter().map(|(_, t)| t.as_str()).collect();
        assert_eq!(titles, ["Hades", "Hades II"]);
        // Installed now, so not a former user.
        assert!(hades.former.is_empty());
        assert!(!hades.unused());
    }

    #[test]
    fn a_prefix_only_uninstalled_games_used_is_unused() {
        let list = entries(sources(), exists);
        let old = list.iter().find(|e| e.name() == "Old").unwrap();
        assert!(old.games.is_empty());
        assert_eq!(old.former, ["Old Game"]);
        assert!(old.unused());
    }

    #[test]
    fn launchers_and_the_default_are_marked_and_count_as_used() {
        let list = entries(sources(), exists);
        let battle = list.iter().find(|e| e.name() == "Battle.net").unwrap();
        assert!(battle.is_launcher && !battle.unused());
        assert_eq!(battle.games.len(), 1, "its game lives inside it");
        let default = list.iter().find(|e| e.name() == "Default").unwrap();
        assert!(default.is_default && default.games.is_empty() && !default.unused());
    }

    #[test]
    fn games_outside_wine_use_no_prefix() {
        assert!(!uses_prefix(Runner::Steam, InstallPlatform::Windows, false));
        assert!(!uses_prefix(Runner::Gog, InstallPlatform::Windows, true));
        assert!(!uses_prefix(
            Runner::Gog,
            HostPlatform::current().native(),
            false
        ));
        assert_eq!(
            uses_prefix(Runner::Gog, InstallPlatform::Windows, false),
            !cfg!(windows)
        );
    }

    #[test]
    fn pinned_games_extract_overrides_and_sort_alphabetically() {
        let empty = GameSettingsOverrides::default();
        assert_eq!(pinned_wine_bin(&empty), None);

        let blank: GameSettingsOverrides =
            serde_json::from_str(r#"{"wineVersion":{"bin":"   ","name":"Default"}}"#).unwrap();
        assert_eq!(pinned_wine_bin(&blank), None);

        let pinned: GameSettingsOverrides = serde_json::from_str(
            r#"{"wineVersion":{"bin":"/tools/GE-Proton-latest/proton","name":"GE-Proton-latest"}}"#,
        )
        .unwrap();
        assert_eq!(
            pinned_wine_bin(&pinned).as_deref(),
            Some("/tools/GE-Proton-latest/proton")
        );

        let grouped = group_pinned_games([
            (
                "/tools/GE-Proton-latest/proton".into(),
                id("elden"),
                "Elden Ring".into(),
            ),
            (
                "/tools/GE-Proton-latest/proton".into(),
                id("cp77"),
                "Cyberpunk 2077".into(),
            ),
            (
                "/tools/GE-Proton-latest/proton".into(),
                id("cp77"),
                "Cyberpunk 2077".into(),
            ),
            ("/usr/bin/wine".into(), id("hades"), "Hades II".into()),
        ]);
        let ge = grouped.get("/tools/GE-Proton-latest/proton").unwrap();
        let titles: Vec<&str> = ge.iter().map(|(_, t)| t.as_str()).collect();
        assert_eq!(titles, ["Cyberpunk 2077", "Elden Ring"]);
        assert_eq!(grouped.get("/usr/bin/wine").unwrap().len(), 1);
    }
}
