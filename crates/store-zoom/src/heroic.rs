//! Carry a Heroic ZOOM setup over: login token, installed games and the
//! cached library listing.
//!
//! Heroic files read (relative to its config dir):
//! `zoom_store/.zoom.token` (raw token), `zoom_store/config.json`
//! (`username`), `zoom_store/installed.json` (`installed: InstalledInfo[]`,
//! possibly with duplicates) and `store_cache/zoom_library.json`
//! (`games: GameInfo[]`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use irori_core::InstallPlatform;
use irori_core_io::json_store;
use serde::Deserialize;
use serde_json::Value;

use crate::api::ZoomGame;
use crate::mapping;
use crate::records::{self, Auth, InstalledRecord, Layout, LibraryCache};

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct HeroicInstalled {
    app_name: String,
    #[serde(rename = "install_path")]
    install_path: String,
    executable: String,
    platform: String,
    is_dosbox: bool,
    dosbox_conf: Option<Vec<String>>,
    #[serde(rename = "install_size")]
    install_size: String,
    version: String,
    language: Option<String>,
    pinned_version: bool,
}

/// Copy the user's Heroic ZOOM login and installs into Irori's store files.
/// Existing Irori installs of the same game are kept.
pub fn import_from_heroic(heroic_config_dir: &Path) -> Result<()> {
    import_into(heroic_config_dir, &Layout::default())
}

pub(crate) fn import_into(heroic: &Path, layout: &Layout) -> Result<()> {
    let store = heroic.join("zoom_store");

    let token = std::fs::read_to_string(store.join(".zoom.token"))
        .map(|t| t.trim().to_string())
        .unwrap_or_default();
    if !token.is_empty() {
        let config: Value = json_store::read(&store.join("config.json"))
            .ok()
            .flatten()
            .unwrap_or(Value::Null);
        let username = config
            .get("username")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        records::save_auth(layout, &Auth { token, username })
            .context("saving the imported ZOOM login")?;
    }

    merge_installs(heroic, layout, None)?;

    let cache_file = heroic.join("store_cache/zoom_library.json");
    if !layout.library_cache().exists() && cache_file.is_file() {
        let v: Value = json_store::read(&cache_file)
            .ok()
            .flatten()
            .unwrap_or(Value::Null);
        let games: Vec<ZoomGame> = v
            .get("games")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(game_from_heroic).collect())
            .unwrap_or_default();
        if !games.is_empty() {
            json_store::write(
                &layout.library_cache(),
                &LibraryCache {
                    fetched_at: 0,
                    games,
                },
            )?;
        }
    }
    Ok(())
}

/// Read Heroic's ZOOM `installed.json`, keeping the latest valid entry per app
/// (Heroic appends a new entry on every reinstall).
fn read_heroic_installed(heroic: &Path) -> BTreeMap<String, HeroicInstalled> {
    let installed: Value = json_store::read(&heroic.join("zoom_store").join("installed.json"))
        .ok()
        .flatten()
        .unwrap_or(Value::Null);
    let entries: Vec<HeroicInstalled> = installed
        .get("installed")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    let mut latest = BTreeMap::new();
    for e in entries {
        if e.app_name.is_empty() || e.install_path.is_empty() {
            continue;
        }
        latest.insert(e.app_name.clone(), e);
    }
    latest
}

/// Add Heroic's ZOOM installs that Irori does not know yet, returning how many
/// were added.
///
/// With `seen` (background sync), every install whose folder exists is noted
/// in it, and only installs neither noted before nor already in Irori are
/// added: a game the user took out of Irori is not brought back, and an
/// install whose folder is gone is skipped until it is there.
fn merge_installs(
    heroic: &Path,
    layout: &Layout,
    mut seen: Option<&mut BTreeSet<String>>,
) -> Result<usize> {
    let latest = read_heroic_installed(heroic);
    if latest.is_empty() {
        return Ok(0);
    }
    let before_seen = seen.as_deref().cloned().unwrap_or_default();
    let mut ours = records::load_installed(layout);
    let mut added = 0;
    for (app, e) in latest {
        if let Some(seen) = seen.as_deref_mut() {
            if !Path::new(&e.install_path).is_dir() {
                continue;
            }
            seen.insert(app.clone());
            if before_seen.contains(&app) || ours.contains_key(&app) {
                continue;
            }
        } else if ours.get(&app).is_some_and(|r| r.installed_at > 0) {
            continue;
        }
        ours.insert(app, convert(e));
        added += 1;
    }
    if added > 0 || seen.is_none() {
        records::save_installed(layout, &ours)?;
    }
    Ok(added)
}

/// Add the ZOOM installs Heroic lists that are new since the last sync (see
/// [`merge_installs`]); the login and library are left alone.
pub(crate) fn import_unseen_installs(
    heroic: &Path,
    layout: &Layout,
    seen: &mut BTreeSet<String>,
) -> Result<usize> {
    if !heroic.join("zoom_store").is_dir() {
        return Ok(0);
    }
    merge_installs(heroic, layout, Some(seen))
}

/// Background sync: add the ZOOM games installed with Heroic since the last
/// read, noting them in `seen`. Returns how many were added.
pub fn import_unseen_installs_from_heroic(
    heroic_config_dir: &Path,
    seen: &mut BTreeSet<String>,
) -> Result<usize> {
    import_unseen_installs(heroic_config_dir, &Layout::default(), seen)
        .context("reading the ZOOM Platform installs from Heroic")
}

/// Read and convert unseen Heroic ZOOM installs whose folder exists, without
/// writing Irori's `installed.json` yet so the live store can merge under its
/// own lock.
fn collect_unseen_installs(heroic: &Path, seen: &mut BTreeSet<String>) -> Vec<InstalledRecord> {
    if !heroic.join("zoom_store").is_dir() {
        return Vec::new();
    }
    let latest = read_heroic_installed(heroic);
    if latest.is_empty() {
        return Vec::new();
    }
    let before_seen = seen.clone();
    let mut out = Vec::new();
    for (app, e) in latest {
        if !Path::new(&e.install_path).is_dir() {
            continue;
        }
        seen.insert(app.clone());
        if before_seen.contains(&app) {
            continue;
        }
        out.push(convert(e));
    }
    out
}

impl crate::ZoomStore {
    /// Background sync: add unseen Heroic ZOOM installs while holding the
    /// store's state write lock (serialised with installs/uninstalls), and
    /// refresh the library only if a newly imported game is missing from the
    /// cached catalogue. No-op when ZOOM Platform is turned off in settings.
    pub async fn sync_heroic_installs(
        &self,
        heroic_config_dir: &Path,
        seen: &mut BTreeSet<String>,
    ) -> Result<usize> {
        use irori_core::{Event, Runner, Store as _};

        if !self.enabled() {
            return Ok(0);
        }
        let heroic = heroic_config_dir.to_path_buf();
        let mut local_seen = std::mem::take(seen);
        let (local_seen, candidates) = irori_core::task::spawn_blocking(move || {
            let candidates = collect_unseen_installs(&heroic, &mut local_seen);
            (local_seen, candidates)
        })
        .await?;
        *seen = local_seen;
        if candidates.is_empty() {
            return Ok(0);
        }
        let (added, needs_refresh) = {
            let mut st = self.state.write();
            let mut added = 0;
            for rec in candidates {
                if !st.installed.contains_key(&rec.app_name) {
                    st.installed.insert(rec.app_name.clone(), rec);
                    added += 1;
                }
            }
            if added > 0 {
                self.save_installed(&st)?;
                Self::rebuild_all(&mut st);
            }
            let needs_refresh = added > 0
                && st
                    .installed
                    .keys()
                    .any(|id| !st.library.iter().any(|g| g.id == *id));
            (added, needs_refresh)
        };
        if added > 0 {
            self.bus.emit(Event::LibraryChanged(Runner::Zoom));
            if needs_refresh
                && self.is_logged_in()
                && let Err(e) = self.refresh(false).await
            {
                tracing::warn!("refreshing ZOOM Platform after Heroic sync: {e:#}");
            }
        }
        Ok(added)
    }
}

fn relative_to(root: &Path, p: &str) -> String {
    let path = PathBuf::from(p);
    path.strip_prefix(root)
        .map(|r| r.to_string_lossy().into_owned())
        .unwrap_or_else(|_| p.to_string())
}

fn convert(e: HeroicInstalled) -> InstalledRecord {
    let root = PathBuf::from(&e.install_path);
    let platform = InstallPlatform::parse(&e.platform).unwrap_or(InstallPlatform::Windows);
    let confs: Vec<String> = e
        .dosbox_conf
        .unwrap_or_default()
        .iter()
        .map(|c| relative_to(&root, c))
        .collect();
    let (executable, dosbox_dir, build_platform) = if e.is_dosbox {
        // Heroic stores `dosbox` (system DOSBox) and copied the configs to
        // the install root; keep the bundled exe as the Wine fallback.
        let bundled = crate::detect::find_dosbox_exe(&root)
            .map(|p| relative_to(&root, &p.to_string_lossy()))
            .unwrap_or_default();
        let dir = confs
            .first()
            .and_then(|c| Path::new(c).parent())
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        (bundled, dir, InstallPlatform::Windows)
    } else {
        (relative_to(&root, &e.executable), String::new(), platform)
    };
    InstalledRecord {
        app_name: e.app_name,
        install_path: e.install_path,
        executable,
        platform,
        build_platform,
        is_dosbox: e.is_dosbox,
        dosbox_conf: confs,
        dosbox_dir,
        install_size_bytes: mapping::parse_size(&e.install_size).unwrap_or(0),
        language: e.language.filter(|l| !l.is_empty()),
        version: if e.version.is_empty() {
            "N/A".into()
        } else {
            e.version
        },
        files: Vec::new(),
        pinned_version: e.pinned_version,
        installed_at: 0,
        ..Default::default()
    }
}

fn game_from_heroic(v: &Value) -> Option<ZoomGame> {
    let s = |k: &str| {
        v.get(k)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    let id = s("app_name");
    if id.is_empty() {
        return None;
    }
    let mut os = vec!["windows".to_string()];
    if v.get("is_linux_native").and_then(Value::as_bool) == Some(true) {
        os.push("linux".into());
    }
    if v.get("is_mac_native").and_then(Value::as_bool) == Some(true) {
        os.push("osx".into());
    }
    let split = |k: &str| {
        s(k).split(", ")
            .filter(|x| !x.is_empty())
            .map(str::to_string)
            .collect::<Vec<_>>()
    };
    Some(ZoomGame {
        id,
        slug: s("folder_name"),
        name: s("title"),
        poster_url: s("art_cover"),
        description: v
            .pointer("/extra/about/description")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        store_url: s("store_url"),
        operating_systems: os,
        developers: split("developer"),
        publishers: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_heroic_zoom_state() {
        let d = tempfile::tempdir().unwrap();
        let heroic = d.path().join("heroic");
        let game_dir = d.path().join("Games/some-game");
        std::fs::create_dir_all(game_dir.join("DOSBOX")).unwrap();
        std::fs::write(game_dir.join("DOSBOX/DOSBox.exe"), b"MZ").unwrap();
        std::fs::create_dir_all(heroic.join("zoom_store")).unwrap();
        std::fs::create_dir_all(heroic.join("store_cache")).unwrap();
        std::fs::write(heroic.join("zoom_store/.zoom.token"), "tok-REDACTED\n").unwrap();
        std::fs::write(
            heroic.join("zoom_store/config.json"),
            "{\n\t\"isLoggedIn\": true,\n\t\"username\": \"player\"\n}",
        )
        .unwrap();
        let gd = game_dir.to_string_lossy();
        let installed = serde_json::json!({"installed": [
            {"platform":"windows","executable":"Old.exe","install_path":gd,"install_size":"1 GiB",
             "is_dlc":false,"version":"1.0","appName":"7","installedDLCs":[]},
            {"platform":"linux","executable":"dosbox","install_path":gd,"isDosbox":true,
             "dosboxConf":[format!("{gd}/game.conf"), format!("{gd}/game_single.conf")],
             "install_size":"1.5 GiB","is_dlc":false,"version":"1.0","appName":"7","pinnedVersion":true},
            {"platform":"linux","executable":"/opt/x/start.sh","install_path":"/opt/x",
             "install_size":"10 MiB","is_dlc":false,"version":"1.0","appName":"8"}
        ]});
        std::fs::write(
            heroic.join("zoom_store/installed.json"),
            serde_json::to_string_pretty(&installed).unwrap(),
        )
        .unwrap();
        std::fs::write(
            heroic.join("store_cache/zoom_library.json"),
            serde_json::json!({"games":[{"runner":"zoom","app_name":"7","title":"Some Game",
                "folder_name":"some-game","art_cover":"https://p","store_url":"https://s",
                "is_linux_native":true,"developer":"A, B","extra":{"about":{"description":"D"}}}],
                "__timestamp":{"games":"Thu Oct 22 2026"}})
            .to_string(),
        )
        .unwrap();

        let layout = Layout {
            config_dir: d.path().join("irori/config"),
            cache_dir: d.path().join("irori/cache"),
        };
        import_into(&heroic, &layout).unwrap();

        let auth = records::load_auth(&layout).unwrap();
        assert_eq!(auth.token, "tok-REDACTED");
        assert_eq!(auth.username, "player");

        let inst = records::load_installed(&layout);
        let g7 = &inst["7"];
        assert!(g7.is_dosbox && g7.pinned_version);
        assert_eq!(g7.dosbox_conf, vec!["game.conf", "game_single.conf"]);
        assert_eq!(g7.dosbox_dir, "");
        assert_eq!(Path::new(&g7.executable), Path::new("DOSBOX/DOSBox.exe"));
        assert_eq!(g7.platform, InstallPlatform::Linux);
        assert_eq!(g7.build_platform, InstallPlatform::Windows);
        assert_eq!(g7.install_size_bytes, 1536 * 1024 * 1024);
        let g8 = &inst["8"];
        assert_eq!(g8.executable, "start.sh");
        assert_eq!(g8.platform, InstallPlatform::Linux);

        let lib: LibraryCache = json_store::read(&layout.library_cache()).unwrap().unwrap();
        assert_eq!(lib.games[0].name, "Some Game");
        assert_eq!(lib.games[0].slug, "some-game");
        assert_eq!(lib.games[0].developers, vec!["A", "B"]);
        assert!(
            lib.games[0]
                .operating_systems
                .contains(&"linux".to_string())
        );
    }

    #[test]
    fn missing_heroic_data_is_fine() {
        let d = tempfile::tempdir().unwrap();
        let layout = Layout {
            config_dir: d.path().join("c"),
            cache_dir: d.path().join("k"),
        };
        import_into(&d.path().join("nope"), &layout).unwrap();
        assert!(records::load_auth(&layout).is_none());
    }

    #[test]
    fn syncs_only_new_installs_whose_folder_exists() {
        let d = tempfile::tempdir().unwrap();
        let heroic = d.path().join("heroic");
        let store = heroic.join("zoom_store");
        std::fs::create_dir_all(&store).unwrap();
        let games = d.path().join("games");
        for dir in ["A", "B"] {
            std::fs::create_dir_all(games.join(dir)).unwrap();
        }
        let write_installed = |apps: &[(&str, &str)]| {
            let list: Vec<Value> = apps
                .iter()
                .map(|(app, dir)| {
                    serde_json::json!({
                        "platform": "linux",
                        "executable": games.join(dir).join("start.sh").to_string_lossy(),
                        "install_path": games.join(dir).to_string_lossy(),
                        "install_size": "10 MiB",
                        "is_dlc": false,
                        "version": "1.0",
                        "appName": app
                    })
                })
                .collect();
            let file = serde_json::json!({ "installed": list });
            std::fs::write(store.join("installed.json"), file.to_string()).unwrap();
        };
        write_installed(&[("1", "A"), ("9", "Gone")]);
        let layout = Layout {
            config_dir: d.path().join("irori/config"),
            cache_dir: d.path().join("irori/cache"),
        };
        let mut seen = BTreeSet::new();

        assert_eq!(
            import_unseen_installs(&heroic, &layout, &mut seen).unwrap(),
            1
        );
        assert!(records::load_installed(&layout).contains_key("1"));
        assert_eq!(seen, BTreeSet::from(["1".to_string()]));

        // Removed from Irori: not brought back. New Heroic install: added.
        records::save_installed(&layout, &BTreeMap::new()).unwrap();
        write_installed(&[("1", "A"), ("2", "B")]);
        assert_eq!(
            import_unseen_installs(&heroic, &layout, &mut seen).unwrap(),
            1
        );
        let inst = records::load_installed(&layout);
        assert!(!inst.contains_key("1"));
        assert!(inst.contains_key("2"));
        assert_eq!(
            import_unseen_installs(&heroic, &layout, &mut seen).unwrap(),
            0
        );
    }

    #[tokio::test]
    async fn zoom_store_sync_respects_enabled_and_updates_memory() {
        use irori_core::{Event, EventBus, Runner, Store as _};
        use irori_settings_schema::AppSettings;
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};

        let d = tempfile::tempdir().unwrap();
        let heroic = d.path().join("heroic");
        std::fs::create_dir_all(heroic.join("zoom_store")).unwrap();
        let game_dir = d.path().join("games/G1");
        std::fs::create_dir_all(&game_dir).unwrap();
        std::fs::write(
            heroic.join("zoom_store/installed.json"),
            serde_json::json!({
                "installed": [{
                    "platform": "linux",
                    "executable": game_dir.join("run.sh").to_string_lossy(),
                    "install_path": game_dir.to_string_lossy(),
                    "install_size": "5 MiB",
                    "version": "1.0",
                    "appName": "7"
                }]
            })
            .to_string(),
        )
        .unwrap();

        let enabled = Arc::new(AtomicBool::new(false));
        let flag = enabled.clone();
        let settings: irori_settings_schema::SettingsFn = Arc::new(move || {
            Arc::new(AppSettings {
                zoom_platform: flag.load(Ordering::Relaxed),
                ..Default::default()
            })
        });
        let bus = EventBus::new();
        let mut rx = bus.subscribe();
        let store = crate::ZoomStore::with_options(
            bus,
            settings,
            crate::ZoomOptions {
                layout: Layout {
                    config_dir: d.path().join("irori/config"),
                    cache_dir: d.path().join("irori/cache"),
                },
                ..Default::default()
            },
        );
        let mut seen = BTreeSet::new();

        // Opt-in store off: does nothing and leaves `seen` untouched.
        assert_eq!(
            store
                .sync_heroic_installs(&heroic, &mut seen)
                .await
                .unwrap(),
            0
        );
        assert!(seen.is_empty());

        // Turn on ZOOM Platform: sync adds the install and updates in-memory view.
        enabled.store(true, Ordering::Relaxed);
        assert_eq!(
            store
                .sync_heroic_installs(&heroic, &mut seen)
                .await
                .unwrap(),
            1
        );
        assert!(store.game("7").is_some_and(|g| g.is_installed));
        assert!(matches!(
            rx.try_recv(),
            Ok(Event::LibraryChanged(Runner::Zoom))
        ));
        assert!(rx.try_recv().is_err(), "emits LibraryChanged once");
    }
}
