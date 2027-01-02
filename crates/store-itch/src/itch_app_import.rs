//! Planning and adopting installed games from the official itch desktop app's
//! `butler.db` into `ItchStore` (`Runner::Itch`).
//!
//! Strictly read-only against itch's files: reads `butler.db` via
//! [`crate::butler_db`] and optional `.itch/receipt.json.gz` receipts via
//! [`crate::receipt`], detects executables without mutating any game folder,
//! and writes only into Irori's own `installed.json`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::Result;
use irori_core::{Event, ExecutableSource, InstallPlatform, Runner};
use irori_core_io::itch_app::ItchAppDirs;
use irori_core_io::store_helpers;

use crate::butler_db::{self, ButlerData, DbCave, DbUpload, Verdict};
use crate::records::{self, InstalledRecord};
use crate::{ItchStore, detect, install, receipt};

/// One runnable game planned for import from the official itch desktop app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItchAppCave {
    pub game_id: u64,
    pub title: String,
    pub install_path: PathBuf,
    pub platform: InstallPlatform,
    pub upload_id: u64,
    pub revision: String,
    pub version: String,
    pub executable: String,
    pub executable_source: ExecutableSource,
    pub executable_ambiguous: bool,
    pub size: u64,
    pub seconds_run: u64,
    pub last_played: Option<String>,
}

/// One cave that could not be imported, with a stable `LutrisSkip` reason id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItchAppSkip {
    pub title: String,
    pub reason: String,
    pub detail: Option<String>,
}

/// Full read-only import plan from one itch desktop app installation.
#[derive(Debug, Clone, Default)]
pub struct ItchAppPlan {
    pub caves: Vec<ItchAppCave>,
    pub skipped: Vec<ItchAppSkip>,
    pub warnings: Vec<String>,
    /// Existing cave directories found on disk (recorded in `OtherLaunchers`).
    pub found_dirs: Vec<PathBuf>,
}

/// One cave adopted or matched inside `ItchStore`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItchAppImported {
    pub app_name: String,
    pub install_path: PathBuf,
    pub seconds_run: u64,
    pub last_played: Option<String>,
}

/// Result of applying [`ItchAppCave`] entries to `ItchStore`.
#[derive(Debug, Clone, Default)]
pub struct ItchAppImportReport {
    pub imported: Vec<ItchAppImported>,
    pub matched: Vec<ItchAppImported>,
}

/// Plan an import from `dirs` synchronously (blocking filesystem + SQLite).
pub fn plan(dirs: &ItchAppDirs) -> Result<ItchAppPlan> {
    let data = butler_db::read(&dirs.db_path)?;
    Ok(build_plan(dirs, &data))
}

/// Plan an import from `dirs` off the async runtime.
pub async fn plan_async(dirs: ItchAppDirs) -> Result<ItchAppPlan> {
    store_helpers::blocking_try(move || plan(&dirs)).await
}

fn host_platform() -> InstallPlatform {
    #[cfg(target_os = "windows")]
    {
        InstallPlatform::Windows
    }
    #[cfg(target_os = "macos")]
    {
        InstallPlatform::Mac
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        InstallPlatform::Linux
    }
}

fn build_plan(dirs: &ItchAppDirs, data: &ButlerData) -> ItchAppPlan {
    let mut out = ItchAppPlan::default();
    let mut by_game: BTreeMap<u64, Vec<ItchAppCave>> = BTreeMap::new();

    for cave in &data.caves {
        if cave.game_id == 0 {
            continue;
        }
        let game = data.games.get(&cave.game_id);
        let title = game
            .map(|g| g.title.trim())
            .filter(|t| !t.is_empty())
            .map(str::to_string)
            .or_else(|| {
                let f = cave.install_folder_name.trim();
                (!f.is_empty()).then(|| f.to_string())
            })
            .unwrap_or_else(|| format!("itch.io #{}", cave.game_id));

        let Some(install_dir) = resolve_cave_dir(dirs, data, cave, &mut out.warnings) else {
            out.skipped.push(ItchAppSkip {
                title,
                reason: "noInstallFolder".into(),
                detail: None,
            });
            continue;
        };
        if !install_dir.is_dir() {
            out.skipped.push(ItchAppSkip {
                title,
                reason: "folderMissing".into(),
                detail: Some(install_dir.display().to_string()),
            });
            continue;
        }
        out.found_dirs.push(install_dir.clone());

        if let Some(g) = game
            && !is_playable_classification(&g.classification)
        {
            out.skipped.push(ItchAppSkip {
                title,
                reason: "notPlayable".into(),
                detail: None,
            });
            continue;
        }
        if cave.verdict.as_ref().is_some_and(is_html_only_verdict) {
            out.skipped.push(ItchAppSkip {
                title,
                reason: "notPlayable".into(),
                detail: None,
            });
            continue;
        }

        let upload = data.uploads.get(&cave.upload_id);
        let Some((platform, executable, executable_source, executable_ambiguous)) =
            resolve_platform_and_exe(&install_dir, &title, cave.verdict.as_ref(), upload)
        else {
            out.skipped.push(ItchAppSkip {
                title,
                reason: "missingEntryPoint".into(),
                detail: None,
            });
            continue;
        };

        let on_disk_receipt = receipt::read(&install_dir).filter(|r| r.game_id == cave.game_id);
        let (upload_id, revision, version) =
            resolve_versioning(cave, upload, data, on_disk_receipt.as_ref());
        let size = if cave.installed_size > 0 {
            cave.installed_size
        } else {
            install::folder_size(&install_dir)
        };

        by_game.entry(cave.game_id).or_default().push(ItchAppCave {
            game_id: cave.game_id,
            title,
            install_path: install_dir,
            platform,
            upload_id,
            revision,
            version,
            executable,
            executable_source,
            executable_ambiguous,
            size,
            seconds_run: cave.seconds_run,
            last_played: cave.last_touched_at.clone(),
        });
    }

    let preferred = host_platform();
    for (_, mut candidates) in by_game {
        if candidates.len() > 1 {
            candidates.sort_by(|a, b| {
                let host_cmp = (b.platform == preferred).cmp(&(a.platform == preferred));
                host_cmp
                    .then_with(|| b.last_played.cmp(&a.last_played))
                    .then_with(|| b.seconds_run.cmp(&a.seconds_run))
            });
            let kept = candidates.remove(0);
            out.warnings.push(format!(
                "{}: found {} itch app installations; kept {} ({})",
                kept.title,
                candidates.len() + 1,
                kept.platform.label(),
                kept.install_path.display()
            ));
            out.caves.push(kept);
        } else if let Some(one) = candidates.pop() {
            out.caves.push(one);
        }
    }

    out
}

fn resolve_cave_dir(
    dirs: &ItchAppDirs,
    data: &ButlerData,
    cave: &DbCave,
    warnings: &mut Vec<String>,
) -> Option<PathBuf> {
    if let Some(custom) = cave.custom_install_folder.as_deref() {
        let p = PathBuf::from(custom);
        if p.is_absolute() {
            return Some(p);
        }
    }
    if !butler_db::is_safe_rel_folder(&cave.install_folder_name) {
        if !cave.install_folder_name.is_empty() {
            warnings.push(format!(
                "Skipped itch cave {} with unsafe folder name {:?}",
                cave.id, cave.install_folder_name
            ));
        }
        return None;
    }
    let root = data
        .install_locations
        .get(&cave.install_location_id)
        .cloned()
        .or_else(|| {
            (cave.install_location_id.is_empty() || cave.install_location_id == "default")
                .then(|| dirs.default_apps_dir())
        })?;
    Some(root.join(cave.install_folder_name.trim()))
}

fn is_playable_classification(classification: &str) -> bool {
    matches!(
        classification.trim().to_ascii_lowercase().as_str(),
        "" | "game" | "tool"
    )
}

fn is_html_only_verdict(verdict: &Verdict) -> bool {
    if verdict.strategy.eq_ignore_ascii_case("html") {
        return true;
    }
    !verdict.candidates.is_empty()
        && verdict
            .candidates
            .iter()
            .all(|c| c.flavor.eq_ignore_ascii_case("html"))
}

fn platform_of_flavor(flavor: &str) -> Option<InstallPlatform> {
    match flavor.trim().to_ascii_lowercase().as_str() {
        "native-windows" | "windows" | "exe" => Some(InstallPlatform::Windows),
        "native-linux" | "linux" => Some(InstallPlatform::Linux),
        "native-macos" | "app-macos" | "macos" | "osx" => Some(InstallPlatform::Mac),
        _ => None,
    }
}

fn platform_of_upload(upload: &DbUpload) -> Option<InstallPlatform> {
    let host = host_platform();
    let order = match host {
        InstallPlatform::Linux => [
            (upload.p_linux, InstallPlatform::Linux),
            (upload.p_windows, InstallPlatform::Windows),
            (upload.p_osx, InstallPlatform::Mac),
        ],
        InstallPlatform::Mac => [
            (upload.p_osx, InstallPlatform::Mac),
            (upload.p_windows, InstallPlatform::Windows),
            (upload.p_linux, InstallPlatform::Linux),
        ],
        _ => [
            (upload.p_windows, InstallPlatform::Windows),
            (upload.p_linux, InstallPlatform::Linux),
            (upload.p_osx, InstallPlatform::Mac),
        ],
    };
    order.into_iter().find_map(|(has, p)| has.then_some(p))
}

fn resolve_platform_and_exe(
    install_dir: &Path,
    title: &str,
    verdict: Option<&Verdict>,
    upload: Option<&DbUpload>,
) -> Option<(InstallPlatform, String, ExecutableSource, bool)> {
    // 1. Try butler's configured verdict candidates first (validated within install_dir).
    let install_root = install_dir.to_string_lossy();
    if let Some(v) = verdict {
        for cand in &v.candidates {
            if cand.flavor.eq_ignore_ascii_case("html") || cand.path.trim().is_empty() {
                continue;
            }
            if let Some(resolved) = store_helpers::resolve_in_install(&install_root, &cand.path)
                && resolved.exists()
            {
                let rel = resolved
                    .strip_prefix(install_dir)
                    .map(|p| p.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_else(|_| cand.path.clone());
                let platform = platform_of_flavor(&cand.flavor)
                    .or_else(|| upload.and_then(platform_of_upload))
                    .unwrap_or_else(|| platform_from_exe_path(&resolved));
                return Some((platform, rel, ExecutableSource::Manifest, false));
            }
        }
    }

    // 2. Fall back to shared weighted detector (.itch.toml + ELF/PE/.app heuristics).
    let mut try_platforms = Vec::new();
    if let Some(p) = upload.and_then(platform_of_upload) {
        try_platforms.push(p);
    }
    let host = host_platform();
    if !try_platforms.contains(&host) {
        try_platforms.push(host);
    }
    if !try_platforms.contains(&InstallPlatform::Windows) {
        try_platforms.push(InstallPlatform::Windows);
    }
    for platform in try_platforms {
        let detected = detect::detect_executable(install_dir, platform, title);
        if let Some(best) = &detected.best {
            return Some((
                platform,
                best.rel_string(),
                best.source,
                detected.is_ambiguous(),
            ));
        }
    }
    None
}

fn platform_from_exe_path(path: &Path) -> InstallPlatform {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    match ext.as_deref() {
        Some("exe" | "bat" | "cmd") => InstallPlatform::Windows,
        Some("app") => InstallPlatform::Mac,
        _ => host_platform(),
    }
}

fn resolve_versioning(
    cave: &DbCave,
    upload: Option<&DbUpload>,
    data: &ButlerData,
    on_disk: Option<&receipt::Receipt>,
) -> (u64, String, String) {
    if let Some(r) = on_disk {
        return (r.upload_id, r.revision.clone(), r.version.clone());
    }
    let upload_id = cave.upload_id;
    let build_id = if cave.build_id > 0 {
        cave.build_id
    } else {
        upload.map_or(0, |u| u.build_id)
    };
    let build = data.builds.get(&build_id);
    let revision = if build_id > 0 {
        format!("build:{build_id}")
    } else if upload_id > 0 {
        let updated = upload.map_or("", |u| u.updated_at.as_str());
        if updated.is_empty() {
            String::new()
        } else {
            format!("upload:{upload_id}:{updated}")
        }
    } else {
        String::new()
    };
    let version = build
        .map(|b| {
            if !b.user_version.trim().is_empty() {
                b.user_version.trim().to_string()
            } else if b.version > 0 {
                b.version.to_string()
            } else {
                String::new()
            }
        })
        .unwrap_or_default();
    (upload_id, revision, version)
}

impl ItchStore {
    /// Adopt planned itch desktop app caves into `installed.json` under
    /// `files_lock`, preserving existing entries and user-chosen executables.
    pub async fn import_from_itch_app(&self, caves: &[ItchAppCave]) -> Result<ItchAppImportReport> {
        let _guard = self.files_lock.lock().await;
        let mut installed = self.state.read().installed.clone();
        let mut report = ItchAppImportReport::default();

        for cave in caves {
            let app = cave.game_id.to_string();
            let item = ItchAppImported {
                app_name: app.clone(),
                install_path: cave.install_path.clone(),
                seconds_run: cave.seconds_run,
                last_played: cave.last_played.clone(),
            };
            if installed.contains_key(&app) {
                report.matched.push(item);
                continue;
            }
            let record = InstalledRecord {
                title: cave.title.clone(),
                install_path: cave.install_path.to_string_lossy().into_owned(),
                platform: cave.platform,
                upload_id: cave.upload_id,
                revision: cave.revision.clone(),
                version: cave.version.clone(),
                executable: cave.executable.clone(),
                executable_source: cave.executable_source,
                executable_ambiguous: cave.executable_ambiguous,
                executable_user_chosen: false,
                size: cave.size,
                pinned_version: false,
            };
            installed.insert(app, record);
            report.imported.push(item);
        }

        if !report.imported.is_empty() {
            let layout = self.layout.clone();
            let snapshot = installed.clone();
            Self::blocking(move || records::save_installed(&layout, &snapshot)).await??;
            {
                let mut state = self.state.write();
                state.installed = installed;
                state.recompose();
            }
            self.bus.emit(Event::LibraryChanged(Runner::Itch));
        }

        Ok(report)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "unit test helper or assertion")]
mod tests {
    use std::io::Write as _;
    use std::sync::Arc;

    use irori_core::{EventBus, LaunchEnvironment, RemoveArgs, Store as _};
    use irori_itch_api::{Game, OwnedKey, Platforms};
    use irori_settings_schema::{AppSettings, GameSettings, LaunchRequest, OpContext};
    use rusqlite::Connection;

    use super::*;
    use crate::records::{Layout, LibraryCache};

    fn touch(path: &Path, bytes: &[u8]) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    fn write_receipt(game_dir: &Path, json: &[u8]) {
        let p = game_dir.join(receipt::PATH);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        let file = std::fs::File::create(&p).unwrap();
        let mut gz = flate2::write::GzEncoder::new(file, flate2::Compression::default());
        gz.write_all(json).unwrap();
        gz.finish().unwrap();
    }

    fn setup_butler_fixture(root: &Path) -> (ItchAppDirs, Connection) {
        let config_dir = root.join("itch-config");
        let db_path = config_dir.join("db/butler.db");
        std::fs::create_dir_all(db_path.parent().unwrap()).unwrap();
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE install_locations (id TEXT PRIMARY KEY, path TEXT);
             CREATE TABLE games (id INTEGER PRIMARY KEY, title TEXT, classification TEXT);
             CREATE TABLE uploads (id INTEGER PRIMARY KEY, build_id INTEGER, updated_at TEXT, p_windows INTEGER, p_linux INTEGER, p_osx INTEGER);
             CREATE TABLE builds (id INTEGER PRIMARY KEY, version INTEGER, user_version TEXT);
             CREATE TABLE caves (
                id TEXT PRIMARY KEY, game_id INTEGER, upload_id INTEGER, build_id INTEGER,
                install_location_id TEXT, install_folder_name TEXT, custom_install_folder TEXT,
                installed_size INTEGER, seconds_run INTEGER, last_touched_at TEXT, verdict TEXT
             );",
        )
        .unwrap();
        let apps = root.join("itch-apps");
        std::fs::create_dir_all(&apps).unwrap();
        conn.execute(
            "INSERT INTO install_locations (id, path) VALUES ('loc1', ?1)",
            [apps.to_string_lossy().as_ref()],
        )
        .unwrap();
        (
            ItchAppDirs {
                config_dir,
                db_path,
            },
            conn,
        )
    }

    #[tokio::test]
    async fn adopts_owned_and_orphan_caves_enriches_receipts_and_stays_idempotent() {
        let tmp = tempfile::tempdir().unwrap();
        let (dirs, conn) = setup_butler_fixture(tmp.path());
        let apps = tmp.path().join("itch-apps");

        // 1. Owned game with verdict candidate + matching receipt.
        let owned_dir = apps.join("owned-game");
        touch(&owned_dir.join("bin/play.sh"), b"#!/bin/sh\necho hi\n");
        write_receipt(
            &owned_dir,
            br#"{"game":{"id":10},"upload":{"id":50,"buildId":90},"build":{"id":90,"version":5,"userVersion":"2.0.1"}}"#,
        );
        conn.execute("INSERT INTO games VALUES (10, 'Owned Indie', 'game')", [])
            .unwrap();
        conn.execute(
            "INSERT INTO uploads VALUES (50, 88, '2024-01-01T00:00:00Z', 0, 1, 0)",
            [],
        )
        .unwrap();
        let (host_flavor, other_flavor) = if cfg!(target_os = "windows") {
            ("native-windows", "native-linux")
        } else if cfg!(target_os = "macos") {
            ("native-osx", "native-windows")
        } else {
            ("native-linux", "native-windows")
        };
        conn.execute(
            "INSERT INTO caves VALUES ('c1', 10, 50, 88, 'loc1', 'owned-game', NULL, 2048, 7200, '2025-05-01T12:00:00Z', ?1)",
            [format!(r#"{{"strategy":"native","candidates":[{{"path":"bin/play.sh","flavor":"{host_flavor}"}}]}}"#)],
        )
        .unwrap();

        // 2. Orphan game (not in LibraryCache) with escaping verdict candidate (must fall back to detect) + mismatched receipt (must ignore).
        let orphan_dir = apps.join("orphan-game");
        touch(&orphan_dir.join("Orphan.x86_64"), b"\x7fELF\x02\x01\x01\0");
        write_receipt(
            &orphan_dir,
            br#"{"game":{"id":9999},"upload":{"id":99,"buildId":99}}"#,
        );
        conn.execute("INSERT INTO games VALUES (20, 'Orphan Gem', 'game')", [])
            .unwrap();
        conn.execute(
            "INSERT INTO uploads VALUES (60, 0, '2025-01-02T03:04:05Z', 0, 1, 0)",
            [],
        )
        .unwrap();
        conn.execute(
            r#"INSERT INTO caves VALUES ('c2', 20, 60, 0, 'loc1', 'orphan-game', NULL, 0, 1800, '2025-04-01T08:00:00Z', '{"candidates":[{"path":"../../etc/passwd","flavor":"native-linux"}]}')"#,
            [],
        )
        .unwrap();

        // 3. Skipped caves: missing folder, soundtrack (notPlayable), and empty folder (missingEntryPoint).
        conn.execute("INSERT INTO games VALUES (30, 'Ghost Game', 'game')", [])
            .unwrap();
        conn.execute(
            "INSERT INTO caves (id, game_id, install_location_id, install_folder_name) VALUES ('c3', 30, 'loc1', 'missing-dir')",
            [],
        )
        .unwrap();

        let ost_dir = apps.join("ost");
        touch(&ost_dir.join("track01.mp3"), b"ID3");
        conn.execute(
            "INSERT INTO games VALUES (40, 'Cool OST', 'soundtrack')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO caves (id, game_id, install_location_id, install_folder_name) VALUES ('c4', 40, 'loc1', 'ost')",
            [],
        )
        .unwrap();

        let empty_dir = apps.join("empty-game");
        std::fs::create_dir_all(&empty_dir).unwrap();
        touch(&empty_dir.join("readme.txt"), b"hello");
        conn.execute("INSERT INTO games VALUES (50, 'No Exe', 'game')", [])
            .unwrap();
        conn.execute(
            "INSERT INTO caves (id, game_id, install_location_id, install_folder_name) VALUES ('c5', 50, 'loc1', 'empty-game')",
            [],
        )
        .unwrap();

        // 4. Duplicate cave for game 10 (non-host build) must be deduplicated in favour of host platform.
        let dup_dir = apps.join("owned-game-alt");
        touch(&dup_dir.join("game.exe"), b"MZ");
        conn.execute(
            "INSERT INTO caves VALUES ('c6', 10, 51, 0, 'loc1', 'owned-game-alt', NULL, 1024, 60, '2025-01-01T00:00:00Z', ?1)",
            [format!(r#"{{"candidates":[{{"path":"game.exe","flavor":"{other_flavor}"}}]}}"#)],
        )
        .unwrap();
        drop(conn);

        let import_plan = plan(&dirs).unwrap();
        assert_eq!(import_plan.caves.len(), 2);
        assert_eq!(import_plan.skipped.len(), 3);
        assert_eq!(import_plan.warnings.len(), 1);
        let reasons: Vec<&str> = import_plan
            .skipped
            .iter()
            .map(|s| s.reason.as_str())
            .collect();
        assert!(reasons.contains(&"folderMissing"));
        assert!(reasons.contains(&"notPlayable"));
        assert!(reasons.contains(&"missingEntryPoint"));

        let layout = Layout {
            config: tmp.path().join("store-cfg"),
            cache: tmp.path().join("store-cache"),
        };
        // Seed LibraryCache with owned game 10 (with cover/url metadata).
        records::save_library(
            &layout,
            &LibraryCache {
                keys: vec![OwnedKey {
                    id: 1,
                    game_id: 10,
                    game: Some(Game {
                        id: 10,
                        title: "Owned Indie".into(),
                        url: "https://indie.itch.io/owned".into(),
                        cover_url: "https://img.itch.zone/owned.png".into(),
                        classification: "game".into(),
                        platforms: Platforms {
                            windows: true,
                            linux: true,
                            osx: false,
                        },
                        ..Default::default()
                    }),
                    ..Default::default()
                }],
            },
        )
        .unwrap();

        let store = ItchStore::with_layout(
            EventBus::new(),
            Arc::new(|| Arc::new(AppSettings::default())),
            layout,
            "http://127.0.0.1:1",
        );
        store.init().await.unwrap();

        let report = store
            .import_from_itch_app(&import_plan.caves)
            .await
            .unwrap();
        assert_eq!(report.imported.len(), 2);
        assert!(report.matched.is_empty());

        // Owned game keeps store metadata + receipt build revision/version.
        let owned = store.game("10").unwrap();
        assert!(owned.is_installed);
        assert_eq!(
            owned.store_url.as_deref(),
            Some("https://indie.itch.io/owned")
        );
        assert_eq!(owned.install.as_ref().unwrap().version, "2.0.1");

        // Orphan game is playable and removable without deleting itch's files.
        let orphan = store.game("20").unwrap();
        assert!(orphan.is_installed);
        assert_eq!(orphan.title, "Orphan Gem");
        assert_eq!(orphan.install.as_ref().unwrap().executable, "Orphan.x86_64");
        let req = LaunchRequest {
            settings: GameSettings::default(),
            environment: LaunchEnvironment {
                without_wine: false,
                env: Default::default(),
                env_remove: Vec::new(),
                wrappers: Vec::new(),
                wine: None,
            },
            option: None,
            extra_args: Vec::new(),
            offline: true,
            skip_version_check: true,
            log_file: tmp.path().join("launch.log"),
        };
        let launch = store
            .launch("20", &req, OpContext::detached())
            .await
            .unwrap();
        assert!(
            launch.command.program.ends_with("Orphan.x86_64"),
            "{:?}",
            launch.command.program
        );

        // Customize executable + pin version on game 10, then re-import: must preserve user edits.
        store
            .set_executable("10", Some("bin/play.sh".into()))
            .await
            .unwrap();
        store.set_version_pinned("10", true).await.unwrap();
        let again = store
            .import_from_itch_app(&import_plan.caves)
            .await
            .unwrap();
        assert!(again.imported.is_empty());
        assert_eq!(again.matched.len(), 2);
        let owned_after = store.game("10").unwrap();
        assert!(owned_after.install.as_ref().unwrap().executable_user_chosen);
        assert!(owned_after.install.as_ref().unwrap().pinned_version);

        // Uninstall with delete_files = false removes Irori's record and keeps itch's files intact.
        store
            .uninstall(
                "20",
                RemoveArgs {
                    delete_files: false,
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert!(store.game("20").is_none());
        assert!(orphan_dir.join("Orphan.x86_64").is_file());
    }
}
