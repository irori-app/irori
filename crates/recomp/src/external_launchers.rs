//! Pure parsers for installed recomp libraries from RecompLauncher
//! (`library.json`) and Quiver Launcher (4.x `installs.json` +
//! `apps-folder.json`, and 3.x `apps.json` / `games.json` + `settings.json`).

mod launch_options;
mod quiver_v3;

pub use launch_options::{ExternalInputCopy, ExternalLaunchOptions};

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::catalog::CatalogSource;
use crate::match_asset::Os;

/// One recomp installation discovered in RecompLauncher or Quiver Launcher.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalInstallEntry {
    pub launcher: CatalogSource,
    /// Launcher-internal id (e.g. RecompLauncher app id or Quiver `catalogId` / `github:owner/repo`).
    pub id: String,
    /// Canonical repository (`owner/repo`) when known.
    pub repo: Option<String>,
    pub name: String,
    pub game: String,
    pub version: String,
    pub os: Os,
    pub folder: PathBuf,
    pub executable: Option<PathBuf>,
    pub preferred_executables: Vec<String>,
    pub asset: String,
    pub sha256: Option<String>,
    /// Files originally installed by the launcher (relative with `/`).
    pub files: Option<Vec<String>>,
    /// Install/update timestamp in Unix seconds.
    pub installed_at: i64,
    /// Wine/Proton prefix managed by the external launcher.
    pub prefix: Option<PathBuf>,
    pub played_secs: u64,
    pub last_played: i64,
    /// `(start_unix_secs, duration_secs)` play sessions.
    pub sessions: Vec<(i64, u64)>,
    /// Player-supplied game files/folders saved by the external launcher
    /// (RecompLauncher `setup_inputs` or Quiver 4.x `copies`), keyed by input id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub inputs: BTreeMap<String, ExternalInputCopy>,
    /// Player-configured launch arguments, env vars, and wrappers
    /// (RecompLauncher `args` or Quiver 4.x `launch.command`).
    #[serde(default, skip_serializing_if = "ExternalLaunchOptions::is_empty")]
    pub launch_options: ExternalLaunchOptions,
}

fn current_os() -> Os {
    if cfg!(windows) {
        Os::Windows
    } else if cfg!(target_os = "macos") {
        Os::Mac
    } else {
        Os::Linux
    }
}

/// Reject relative paths and `..` traversal segments from external launcher JSON.
pub fn is_clean_abs_path(path: &Path) -> bool {
    path.is_absolute() && !path.components().any(|c| c == Component::ParentDir)
}

fn read_json_lenient<T: DeserializeOwned + Default>(path: &Path) -> T {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| {
            let trimmed = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
            serde_json::from_slice(trimmed).ok()
        })
        .unwrap_or_default()
}

pub(super) fn clean_cur_dir(path: &Path) -> PathBuf {
    path.components()
        .filter(|c| !matches!(c, Component::CurDir))
        .collect()
}

fn portable_root(data_dir: &Path) -> Option<PathBuf> {
    if data_dir
        .file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case("data"))
        && let Some(parent) = data_dir
            .parent()
            .filter(|p| p.join("portable.txt").is_file())
    {
        return Some(parent.to_path_buf());
    }
    None
}

fn resolve_quiver_v4_apps_dir(data_dir: &Path, raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Some(clean_cur_dir(&data_dir.join("apps")));
    }
    let path = Path::new(trimmed);
    if path.components().any(|c| c == Component::ParentDir) {
        return None;
    }
    let base = portable_root(data_dir).unwrap_or_else(|| data_dir.to_path_buf());
    let joined = if path.is_absolute() {
        clean_cur_dir(path)
    } else {
        clean_cur_dir(&base.join(path))
    };
    is_clean_abs_path(&joined).then_some(joined)
}

fn first_existing_dir<const N: usize>(candidates: [(PathBuf, PathBuf); N]) -> Option<PathBuf> {
    candidates
        .into_iter()
        .find(|(probe, _)| probe.is_dir())
        .map(|(_, dir)| dir)
}

// --- RecompLauncher (`library.json`) ---

#[derive(Default, Deserialize)]
#[serde(default)]
struct RlLibrary {
    installed: BTreeMap<String, serde_json::Value>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RlInstalled {
    name: String,
    game: String,
    repo: String,
    tag: String,
    version: String,
    path: PathBuf,
    exe: Option<PathBuf>,
    asset: String,
    sha256: String,
    installed_at: i64,
    updated_at: i64,
    played_secs: u64,
    last_played: i64,
    files: Vec<PathBuf>,
    sessions: Vec<(i64, u64)>,
    proton: bool,
    setup_inputs: serde_json::Value,
    args: serde_json::Value,
    env: serde_json::Value,
}

/// Read all valid installed entries from a RecompLauncher data folder.
pub fn parse_recomplauncher_library(data_dir: &Path) -> Vec<ExternalInstallEntry> {
    let lib: RlLibrary = read_json_lenient(&data_dir.join("library.json"));
    let proton_root = data_dir.join("proton");
    let shared_prefix = first_existing_dir([
        (proton_root.join("pfx/drive_c"), proton_root.clone()),
        (proton_root.join("wine/drive_c"), proton_root.join("wine")),
    ]);

    lib.installed
        .into_iter()
        .filter_map(|(id, val)| {
            let game: RlInstalled = serde_json::from_value(val).ok()?;
            if id.trim().is_empty() || !is_clean_abs_path(&game.path) {
                return None;
            }
            let repo = game
                .repo
                .trim()
                .contains('/')
                .then(|| game.repo.trim().to_owned());
            let version = if !game.tag.trim().is_empty() {
                game.tag.trim().to_owned()
            } else {
                game.version.trim().to_owned()
            };
            let executable = game
                .exe
                .filter(|p| !p.as_os_str().is_empty())
                .map(|rel| {
                    if rel.is_absolute() {
                        rel
                    } else {
                        game.path.join(rel)
                    }
                })
                .filter(|p| is_clean_abs_path(p));
            let sha256 = {
                let low = game.sha256.trim().to_ascii_lowercase();
                (low.len() == 64 && low.bytes().all(|b| b.is_ascii_hexdigit())).then_some(low)
            };
            let files: Vec<String> = game
                .files
                .iter()
                .filter(|f| f.components().all(|c| matches!(c, Component::Normal(_))))
                .map(|f| {
                    f.components()
                        .map(|c| c.as_os_str().to_string_lossy())
                        .collect::<Vec<_>>()
                        .join("/")
                })
                .filter(|s| !s.is_empty())
                .collect();

            let inputs = launch_options::parse_rl_setup_inputs(&game.setup_inputs, &game.path);
            let launch_opts = launch_options::parse_rl_launch_options(&game.args, &game.env);

            Some(ExternalInstallEntry {
                launcher: CatalogSource::RecompLauncher,
                id,
                repo,
                name: game.name.trim().to_owned(),
                game: game.game.trim().to_owned(),
                version,
                os: if game.proton {
                    Os::Windows
                } else {
                    current_os()
                },
                folder: game.path,
                executable,
                preferred_executables: Vec::new(),
                asset: game.asset.trim().to_owned(),
                sha256,
                files: (!files.is_empty()).then_some(files),
                installed_at: game.installed_at.max(game.updated_at),
                prefix: game.proton.then(|| shared_prefix.clone()).flatten(),
                played_secs: game.played_secs,
                last_played: game.last_played,
                sessions: game.sessions,
                inputs,
                launch_options: launch_opts,
            })
        })
        .collect()
}

// --- Quiver Launcher (`installs.json` + `apps-folder.json`) ---

#[derive(Default, Deserialize)]
#[serde(default)]
struct QuiverAppsFolder {
    path: String,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct QuiverInstall {
    version: String,
    folder: String,
    dir: Option<String>,
    executables: Vec<String>,
    program: Option<String>,
    launch: QuiverLaunch,
    wine: bool,
    installer: Option<String>,
    setup: bool,
    checksum: String,
    filename: String,
    installed_at: f64,
    updated_at: f64,
    last_played: f64,
    play_time: f64,
    copies: serde_json::Value,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct QuiverLaunch {
    executable: Option<String>,
    prefix: Option<String>,
    command: Option<String>,
    args: serde_json::Value,
}

/// Read all valid installed entries from a Quiver Launcher data folder
/// (supporting both 4.x `installs.json` and 3.x `apps.json` / `games.json`).
pub fn parse_quiver_installs(data_dir: &Path) -> Vec<ExternalInstallEntry> {
    let apps_cfg: QuiverAppsFolder = read_json_lenient(&data_dir.join("apps-folder.json"));
    let mut entries = if let Some(apps_dir) = resolve_quiver_v4_apps_dir(data_dir, &apps_cfg.path) {
        parse_quiver_v4_installs(data_dir, &apps_dir)
    } else {
        Vec::new()
    };

    for v3_entry in quiver_v3::parse_quiver_v3_library(data_dir) {
        let duplicate = entries.iter().any(|existing| {
            if cfg!(windows) {
                existing
                    .folder
                    .to_string_lossy()
                    .eq_ignore_ascii_case(&v3_entry.folder.to_string_lossy())
            } else {
                existing.folder == v3_entry.folder
            }
        });
        if !duplicate {
            entries.push(v3_entry);
        }
    }
    entries
}

fn parse_quiver_v4_installs(data_dir: &Path, apps_dir: &Path) -> Vec<ExternalInstallEntry> {
    let installs: BTreeMap<String, serde_json::Value> =
        read_json_lenient(&data_dir.join("installs.json"));

    installs
        .into_iter()
        .filter_map(|(id, val)| {
            let inst: QuiverInstall = serde_json::from_value(val).ok()?;
            let non_empty = |opt: &Option<String>| {
                opt.as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
            };
            if id.trim().is_empty()
                || inst.installer.is_some()
                || inst.setup
                || (inst.folder.trim().is_empty() && non_empty(&inst.dir).is_none())
            {
                return None;
            }
            let folder = clean_cur_dir(
                &apps_dir
                    .join(non_empty(&inst.dir).unwrap_or_else(|| inst.folder.trim().to_owned())),
            );
            if !is_clean_abs_path(&folder) {
                return None;
            }
            let prefix = if inst.wine {
                match non_empty(&inst.launch.prefix) {
                    Some(p) => {
                        let cand = clean_cur_dir(&folder.join(p));
                        (is_clean_abs_path(&cand) && cand.is_dir()).then_some(cand)
                    }
                    None => {
                        let cand = clean_cur_dir(&data_dir.join("proton").join(inst.folder.trim()));
                        (is_clean_abs_path(&cand) && cand.is_dir()).then_some(cand)
                    }
                }
            } else {
                None
            };
            let executable = non_empty(&inst.program)
                .map(|p| clean_cur_dir(&apps_dir.join(p)))
                .or_else(|| {
                    non_empty(&inst.launch.executable).map(|p| clean_cur_dir(&folder.join(p)))
                })
                .filter(|p| is_clean_abs_path(p));
            let repo = id
                .split_once(':')
                .filter(|(host, _)| *host == "github")
                .map(|(_, r)| r.trim().to_owned())
                .filter(|r| r.contains('/'));
            let sha256 = inst
                .checksum
                .trim()
                .strip_prefix("sha256:")
                .filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()))
                .map(str::to_ascii_lowercase);
            let ms_to_secs = |ms: f64| {
                if ms.is_finite() && ms > 0.0 {
                    (ms / 1000.0) as i64
                } else {
                    0
                }
            };
            let played_secs = if inst.play_time.is_finite() && inst.play_time > 0.0 {
                inst.play_time as u64
            } else {
                0
            };

            let inputs = launch_options::parse_quiver_copies(&inst.copies, &folder);
            let launch_opts = launch_options::parse_quiver_launch_options(
                inst.launch.command.as_deref(),
                &inst.launch.args,
            );

            Some(ExternalInstallEntry {
                launcher: CatalogSource::Quiver,
                id,
                repo,
                name: String::new(),
                game: String::new(),
                version: inst.version.trim().to_owned(),
                os: if inst.wine { Os::Windows } else { current_os() },
                folder,
                executable,
                preferred_executables: inst.executables,
                asset: inst.filename.trim().to_owned(),
                sha256,
                files: None,
                installed_at: ms_to_secs(inst.installed_at.max(inst.updated_at)),
                prefix,
                played_secs,
                last_played: ms_to_secs(inst.last_played),
                sessions: Vec::new(),
                inputs,
                launch_options: launch_opts,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_recomplauncher_and_quiver_libraries_and_rejects_traversal() {
        let dir = tempfile::tempdir().unwrap();
        let rl_dir = dir.path().join("rl");
        let game_dir = dir.path().join("games/soh");
        std::fs::create_dir_all(&rl_dir).unwrap();
        std::fs::create_dir_all(rl_dir.join("proton/pfx/drive_c")).unwrap();
        std::fs::create_dir_all(&game_dir).unwrap();

        let rl_disc = dir.path().join("roms/Silent Hill (USA).cue");
        let rl_json = serde_json::json!({
            "installed": {
                "shipwright": {
                    "name": "Ship of Harkinian",
                    "game": "Ocarina of Time",
                    "repo": "HarbourMasters/Shipwright",
                    "tag": "9.3.1",
                    "path": game_dir,
                    "exe": "soh.exe",
                    "sha256": "ab".repeat(32),
                    "installed_at": 1700000000,
                    "played_secs": 3600,
                    "last_played": 1700005000,
                    "files": ["soh.exe", "../escape.txt"],
                    "sessions": [[1700001000, 1800]],
                    "proton": true,
                    "setup_inputs": { "game": rl_disc },
                    "args": "--fullscreen --fps 60"
                },
                "bad": {
                    "name": "Bad",
                    "path": "/tmp/foo/../bar"
                }
            }
        });
        std::fs::write(rl_dir.join("library.json"), rl_json.to_string()).unwrap();

        let rl = parse_recomplauncher_library(&rl_dir);
        assert_eq!(rl.len(), 1);
        assert_eq!(rl[0].id, "shipwright");
        assert_eq!(rl[0].os, Os::Windows);
        assert_eq!(
            rl[0].prefix.as_deref(),
            Some(rl_dir.join("proton").as_path())
        );
        assert_eq!(rl[0].files.as_deref(), Some(&["soh.exe".to_string()][..]));
        assert_eq!(rl[0].played_secs, 3600);
        assert_eq!(
            rl[0].inputs["game"].path.as_deref(),
            Some(rl_disc.as_path())
        );
        assert_eq!(
            rl[0].launch_options.args.as_deref(),
            Some("--fullscreen --fps 60")
        );

        let q_dir = dir.path().join("quiver");
        let q_apps = dir.path().join("q_apps");
        let q_rom = dir.path().join("roms/banjo.z64");
        std::fs::create_dir_all(&q_dir).unwrap();
        std::fs::create_dir_all(q_apps.join("banjo")).unwrap();
        std::fs::write(
            q_dir.join("apps-folder.json"),
            serde_json::json!({"path": q_apps}).to_string(),
        )
        .unwrap();
        std::fs::write(
            q_dir.join("installs.json"),
            serde_json::json!({
                "q_banjo": {
                    "version": "1.0.0",
                    "folder": "banjo",
                    "executables": ["BanjoRecompiled"],
                    "checksum": format!("sha256:{}", "cd".repeat(32)),
                    "installedAt": 1700000000000.0,
                    "playTime": 1200.0,
                    "copies": {
                        "rom": { "path": q_rom, "placed": true }
                    },
                    "launch": {
                        "command": "MANGOHUD=1 gamemoderun %command% --vsync"
                    }
                },
                "q_setup": {
                    "version": "1.0",
                    "folder": "setup",
                    "setup": true
                }
            })
            .to_string(),
        )
        .unwrap();

        let q = parse_quiver_installs(&q_dir);
        assert_eq!(q.len(), 1);
        assert_eq!(q[0].id, "q_banjo");
        assert_eq!(q[0].folder, q_apps.join("banjo"));
        assert_eq!(q[0].played_secs, 1200);
        assert_eq!(q[0].sha256.as_deref(), Some("cd".repeat(32).as_str()));
        assert_eq!(q[0].inputs["rom"].path.as_deref(), Some(q_rom.as_path()));
        assert!(q[0].inputs["rom"].placed);
        assert_eq!(
            q[0].launch_options.env,
            vec![("MANGOHUD".into(), "1".into())]
        );
        assert!(q[0].launch_options.game_mode);
        assert_eq!(q[0].launch_options.args.as_deref(), Some("--vsync"));
    }

    #[test]
    fn parses_quiver_v4_relative_and_portable_apps_folder() {
        let dir = tempfile::tempdir().unwrap();

        // Plain relative path in apps-folder.json (non-portable).
        let q_rel = dir.path().join("q-rel");
        std::fs::create_dir_all(q_rel.join("my_apps/mario")).unwrap();
        std::fs::write(
            q_rel.join("apps-folder.json"),
            serde_json::json!({"path": "./my_apps"}).to_string(),
        )
        .unwrap();
        std::fs::write(
            q_rel.join("installs.json"),
            serde_json::json!({
                "q_mario": {"version": "1.2", "folder": "mario"}
            })
            .to_string(),
        )
        .unwrap();
        let rel_entries = parse_quiver_installs(&q_rel);
        assert_eq!(rel_entries.len(), 1);
        assert_eq!(rel_entries[0].folder, q_rel.join("my_apps/mario"));

        // Portable copy (`<root>/portable.txt` + `<root>/data/apps-folder.json` with `"./Apps"`).
        let portable_root = dir.path().join("quiver-portable");
        let portable_data = portable_root.join("data");
        std::fs::create_dir_all(&portable_data).unwrap();
        std::fs::create_dir_all(portable_root.join("Apps/zelda")).unwrap();
        std::fs::write(portable_root.join("portable.txt"), "").unwrap();
        std::fs::write(
            portable_data.join("apps-folder.json"),
            serde_json::json!({"path": "./Apps"}).to_string(),
        )
        .unwrap();
        std::fs::write(
            portable_data.join("installs.json"),
            serde_json::json!({
                "q_zelda": {"version": "2.0", "folder": "zelda"}
            })
            .to_string(),
        )
        .unwrap();
        let port_entries = parse_quiver_installs(&portable_data);
        assert_eq!(port_entries.len(), 1);
        assert_eq!(port_entries[0].folder, portable_root.join("Apps/zelda"));

        // Traversal in apps-folder.json must be rejected.
        let q_bad = dir.path().join("q-bad");
        std::fs::create_dir_all(&q_bad).unwrap();
        std::fs::write(
            q_bad.join("apps-folder.json"),
            serde_json::json!({"path": "../../etc"}).to_string(),
        )
        .unwrap();
        std::fs::write(
            q_bad.join("installs.json"),
            serde_json::json!({
                "q_escape": {"version": "1.0", "folder": "x"}
            })
            .to_string(),
        )
        .unwrap();
        assert!(parse_quiver_installs(&q_bad).is_empty());
    }

    #[test]
    fn parses_quiver_v3_default_location_with_bom_settings_and_fallbacks() {
        let dir = tempfile::tempdir().unwrap();
        let q3_dir = dir.path().join("QuiverLauncher");
        let custom_apps = dir.path().join("CustomQuiverApps");
        let default_apps = q3_dir.join("Apps");
        let explicit_dir = dir.path().join("ExplicitInstall");

        // 1. Default-location install (`installPath: null`) resolved via BOM settings.json `AppsPath`.
        let conker_dir = custom_apps.join("ConkerRecomp");
        std::fs::create_dir_all(&conker_dir).unwrap();
        std::fs::write(conker_dir.join("ConkerRecomp.elf"), b"\x7fELFconker").unwrap();
        std::fs::write(conker_dir.join("version.txt"), "v1.4.0\n").unwrap();
        std::fs::write(
            conker_dir.join("selected_executable.txt"),
            "ConkerRecomp.elf\n",
        )
        .unwrap();

        // 2. Old default-folder install left behind in `<data_dir>/Apps/<folderName>`.
        let banjo_dir = default_apps.join("BanjoRecomp");
        std::fs::create_dir_all(&banjo_dir).unwrap();
        std::fs::write(banjo_dir.join("BanjoRecompiled"), b"\x7fELFbanjo").unwrap();
        std::fs::write(banjo_dir.join("version.txt"), "unknown").unwrap();

        // 3. Explicit installPath overrides AppsPath.
        std::fs::create_dir_all(&explicit_dir).unwrap();
        std::fs::write(explicit_dir.join("game.bin"), b"payload").unwrap();

        // 4. Incomplete and bookkeeping-only folders must be skipped.
        let incomplete = custom_apps.join("HalfInstalled");
        std::fs::create_dir_all(&incomplete).unwrap();
        std::fs::write(incomplete.join("game.elf"), b"x").unwrap();
        std::fs::write(incomplete.join("install-incomplete.txt"), "").unwrap();

        let empty_meta = custom_apps.join("OnlyMetadata");
        std::fs::create_dir_all(&empty_meta).unwrap();
        std::fs::write(empty_meta.join("version.txt"), "1.0").unwrap();
        std::fs::write(empty_meta.join("Place app files here.txt"), "").unwrap();

        // settings.json starts with a UTF-8 BOM (as Quiver 3.x writes on C#/.NET).
        let settings_json = format!("\u{FEFF}{}", serde_json::json!({ "AppsPath": custom_apps }));
        std::fs::write(q3_dir.join("settings.json"), settings_json).unwrap();

        let apps_json = serde_json::json!({
            "apps": [
                {
                    "name": "Conker Recompiled",
                    "repository": "team/conker-recomp",
                    "catalogEntryId": "q_conker",
                    "folderName": "ConkerRecomp",
                    "installPath": null
                },
                {
                    "Name": "Banjo Recompiled",
                    "Repository": "BanjoRecomp/BanjoRecomp",
                    "FolderName": "BanjoRecomp",
                    "InstallPath": null
                },
                {
                    "name": "Explicit Game",
                    "repository": "team/explicit",
                    "folderName": "IgnoredFolder",
                    "installPath": explicit_dir
                },
                {
                    "name": "Half Installed",
                    "repository": "team/half",
                    "folderName": "HalfInstalled",
                    "installPath": null
                },
                {
                    "name": "Only Metadata",
                    "repository": "team/meta",
                    "folderName": "OnlyMetadata",
                    "installPath": null
                },
                {
                    "name": "Traversal Attempt",
                    "repository": "team/bad",
                    "folderName": "../escape",
                    "installPath": null
                }
            ]
        });
        std::fs::write(q3_dir.join("apps.json"), format!("\u{FEFF}{apps_json}")).unwrap();

        let found = parse_quiver_installs(&q3_dir);
        assert_eq!(found.len(), 3);

        let conker = found.iter().find(|e| e.id == "q_conker").unwrap();
        assert_eq!(conker.folder, conker_dir);
        assert_eq!(conker.version, "v1.4.0");
        assert_eq!(
            conker.executable.as_deref(),
            Some(conker_dir.join("ConkerRecomp.elf").as_path())
        );
        assert_eq!(conker.repo.as_deref(), Some("team/conker-recomp"));

        let banjo = found
            .iter()
            .find(|e| e.id == "github:BanjoRecomp/BanjoRecomp")
            .unwrap();
        assert_eq!(banjo.folder, banjo_dir);
        assert!(banjo.version.is_empty(), "`unknown` version.txt is ignored");

        let explicit = found.iter().find(|e| e.name == "Explicit Game").unwrap();
        assert_eq!(explicit.folder, explicit_dir);
    }
}
