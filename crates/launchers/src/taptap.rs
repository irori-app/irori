//! TapTap PC (CN): installed games from `%APPDATA%\TapTap\taptap.db` (BoltDB)
//! with fallback scanning of `TapTap\PC Games` and registry metadata.
//!
//! TapTap PC stores game install records in a BoltDB database (`taptap.db`)
//! under the `game` bucket, where each key is the decimal app id and each value
//! is a protobuf record containing the game id, version, UTF-8 title, install
//! drive/folder, install status, and launch entry executable. Cached web store
//! metadata under `web` -> `default` -> `appInfo` (JSON) can provide custom
//! `managed_install_dir` paths, launch arguments, and HTTPS artwork URLs.
//!
//! When `taptap.db` is missing or incomplete, Irori also scans
//! `drive_c/TapTap/PC Games/*` (and any secondary drive referenced by
//! `HKLM\Software\TapTap` or `HKCU\Software\Classes\taptap`) for installed game
//! directories.

use std::collections::HashMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use prost::Message;

use crate::bbolt;
use crate::{
    InstalledGame, LaunchSpec, Launcher, OwnedArt, OwnedGame, Registry, ScanReport, drive_c,
    folder_name, join_path_case_insensitive, registry, resolve_windows_path, retain_present,
    user_homes,
};

/// TapTap's BoltDB database, relative to a Windows user's profile folder.
pub const USER_DB: &str = "AppData/Roaming/TapTap/taptap.db";

/// Default PC games library folder, relative to a drive root (`drive_c` / `C:\`).
pub const GAMES_DIR: &str = "TapTap/PC Games";

/// Machine-wide TapTap install registry key (`InstallPath`).
pub(crate) const HKLM_TAPTAP_KEY: &str = r"SOFTWARE\TapTap";

/// Windows Uninstall registry key (`DisplayIcon`, `InstallLocation`).
pub(crate) const HKLM_UNINSTALL_KEY: &str =
    r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\TapTap";

/// Per-user protocol handler registry key in `user.reg`.
pub(crate) const HKCU_PROTOCOL_KEY: &str = r"Software\Classes\taptap\shell\open\command";

/// Upper bound on `taptap.db` bytes loaded into memory so a corrupt or sparse
/// multi-gigabyte file cannot OOM the scanner.
const MAX_TAPTAP_DB_BYTES: u64 = 128 * 1024 * 1024;

/// Executables skipped when heuristically selecting a game launcher in fallback
/// folder scans.
const IGNORED_EXE_PREFIXES: &[&str] = &[
    "unins",
    "uninstall",
    "vc_redist",
    "vcredist",
    "dxsetup",
    "directx",
    "crashreport",
    "crashhandler",
    "ue4prereq",
    "ueprereq",
    "unitycrashhandler",
];

/// Hand-written subset of TapTap PC's `game` bucket protobuf schema.
pub(crate) mod proto {
    #[derive(Clone, PartialEq, prost::Message)]
    pub struct GameEntry {
        #[prost(uint64, tag = "1")]
        pub app_id: u64,
        #[prost(message, optional, tag = "20")]
        pub record: Option<GameRecord>,
    }

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct GameRecord {
        #[prost(uint64, tag = "2")]
        pub package_id: u64,
        #[prost(string, tag = "3")]
        pub version: String,
        #[prost(string, tag = "4")]
        pub title: String,
        #[prost(string, tag = "10")]
        pub install_disk: String,
        #[prost(string, tag = "11")]
        pub install_folder_name: String,
        #[prost(uint64, tag = "20")]
        pub install_status: u64,
        #[prost(message, optional, tag = "30")]
        pub launch: Option<LaunchEntry>,
        #[prost(message, repeated, tag = "31")]
        pub launch_options: Vec<LaunchEntry>,
        #[prost(uint64, tag = "32")]
        pub launch_options_loaded: u64,
    }

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct LaunchEntry {
        #[prost(string, tag = "1")]
        pub entry: String,
        #[prost(string, tag = "2")]
        pub args: String,
    }
}

/// Optional metadata parsed from `web/default -> appInfo` JSON for one app id.
#[derive(Debug, Clone, Default)]
struct AppInfoMeta {
    title: Option<String>,
    managed_install_dir: Option<String>,
    launch_entry: Option<String>,
    launch_args: Vec<String>,
    art: OwnedArt,
}

/// Parses installed games and optional artwork metadata from `taptap.db` bytes.
pub fn parse_taptap_db(bytes: &[u8]) -> anyhow::Result<ScanReport> {
    let (report, _) = parse_taptap_db_with_meta(bytes)?;
    Ok(report)
}

fn parse_taptap_db_with_meta(
    bytes: &[u8],
) -> anyhow::Result<(ScanReport, HashMap<String, AppInfoMeta>)> {
    let db = bbolt::Db::open(bytes).context("TapTap's taptap.db isn't a valid BoltDB database")?;
    let app_info = db
        .get(&[b"web", b"default"], b"appInfo")
        .ok()
        .flatten()
        .map(|raw| parse_app_info_json(&raw))
        .unwrap_or_default();

    let mut report = ScanReport::default();
    let Some(entries) = db
        .bucket(&[b"game"])
        .context("Couldn't read TapTap's game bucket")?
    else {
        return Ok((report, app_info));
    };

    for (key, value) in entries {
        let entry = match proto::GameEntry::decode(value.as_slice()) {
            Ok(e) => e,
            Err(e) => {
                report.warnings.push(format!(
                    "Skipped an unreadable TapTap game entry ({}): {e}",
                    String::from_utf8_lossy(&key)
                ));
                continue;
            }
        };
        let Some(record) = entry.record else {
            continue;
        };
        if record.install_status != 1 {
            continue;
        }
        let id = if entry.app_id != 0 {
            entry.app_id.to_string()
        } else {
            String::from_utf8_lossy(&key).trim().to_string()
        };
        if id.is_empty() || report.games.iter().any(|g| g.id == id) {
            continue;
        }
        let meta = app_info.get(&id);
        let install_dir = resolve_install_dir(&id, &record, meta);
        let Some(install_dir) = install_dir else {
            continue;
        };
        let title = non_empty(&record.title)
            .map(str::to_string)
            .or_else(|| meta.and_then(|m| m.title.clone()))
            .or_else(|| folder_name(&install_dir).map(str::to_string))
            .unwrap_or_else(|| id.clone());

        let (executable, args) = resolve_launch(&record, meta);
        let launch = match &executable {
            Some(exe) => LaunchSpec::GameExe {
                executable: exe.clone(),
                args,
            },
            None => LaunchSpec::LauncherArgs(Vec::new()),
        };

        report.games.push(InstalledGame {
            launcher: Launcher::TapTap,
            id: id.clone(),
            title: title.clone(),
            install_dir: PathBuf::from(install_dir),
            executable,
            launch,
        });

        if let Some(meta) = meta
            && has_any_art(&meta.art)
        {
            report.owned.push(OwnedGame {
                launcher: Launcher::TapTap,
                id,
                title,
                art: meta.art.clone(),
                install: None,
                uninstall: None,
            });
        }
    }
    Ok((report, app_info))
}

fn resolve_install_dir(
    id: &str,
    record: &proto::GameRecord,
    meta: Option<&AppInfoMeta>,
) -> Option<String> {
    if let Some(custom) = meta.and_then(|m| m.managed_install_dir.as_deref()) {
        let cleaned = custom.trim().trim_matches('"');
        if drive_letter(cleaned).is_some() && !cleaned.contains("..") {
            return Some(cleaned.to_string());
        }
    }
    let drive = record
        .install_disk
        .trim()
        .chars()
        .find(char::is_ascii_alphabetic)
        .map(|c| c.to_ascii_uppercase())
        .unwrap_or('C');
    let folder = non_empty(&record.install_folder_name).unwrap_or(id);
    if folder.contains("..") || folder.contains(['/', '\\', ':']) {
        return None;
    }
    Some(format!("{drive}:\\TapTap\\PC Games\\{folder}"))
}

fn resolve_launch(
    record: &proto::GameRecord,
    meta: Option<&AppInfoMeta>,
) -> (Option<String>, Vec<String>) {
    let from_proto = record
        .launch
        .iter()
        .chain(record.launch_options.iter())
        .find_map(|opt| {
            let exe = clean_rel_exe(&opt.entry)?;
            Some((exe, split_args(&opt.args)))
        });
    if let Some((exe, mut args)) = from_proto {
        if args.is_empty()
            && let Some(meta) = meta
        {
            args.clone_from(&meta.launch_args);
        }
        return (Some(exe), args);
    }
    if let Some(meta) = meta
        && let Some(exe) = meta.launch_entry.as_deref().and_then(clean_rel_exe)
    {
        return (Some(exe), meta.launch_args.clone());
    }
    (None, Vec::new())
}

fn clean_rel_exe(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_start_matches(['/', '\\']);
    if trimmed.is_empty() || trimmed.contains("..") {
        return None;
    }
    Some(trimmed.to_string())
}

fn parse_app_info_json(bytes: &[u8]) -> HashMap<String, AppInfoMeta> {
    let Ok(serde_json::Value::Object(root)) = serde_json::from_slice(bytes) else {
        return HashMap::new();
    };
    let mut out = HashMap::new();
    for (id, value) in root {
        let Some(obj) = value.as_object() else {
            continue;
        };
        let title = json_str(obj.get("title"))
            .or_else(|| json_str(obj.get("name")))
            .map(str::to_string);
        let running = obj
            .get("running_state")
            .and_then(serde_json::Value::as_object);
        let managed_install_dir = running
            .and_then(|r| json_str(r.get("managed_install_dir")))
            .map(str::to_string);
        let launch_obj = running
            .and_then(|r| r.get("launch"))
            .and_then(serde_json::Value::as_object);
        let launch_entry = launch_obj
            .and_then(|l| json_str(l.get("entry")))
            .map(str::to_string);
        let launch_args = launch_obj
            .and_then(|l| l.get("args"))
            .map(parse_json_args)
            .unwrap_or_default();
        let art = OwnedArt {
            cover: extract_https_url(obj.get("cover")),
            background: extract_https_url(obj.get("banner"))
                .or_else(|| extract_https_url(obj.get("background"))),
            logo: extract_https_url(obj.get("logo")),
            icon: extract_https_url(obj.get("icon")),
        };
        out.insert(
            id,
            AppInfoMeta {
                title,
                managed_install_dir,
                launch_entry,
                launch_args,
                art,
            },
        );
    }
    out
}

fn json_str(value: Option<&serde_json::Value>) -> Option<&str> {
    value
        .and_then(serde_json::Value::as_str)
        .and_then(non_empty)
}

fn extract_https_url(value: Option<&serde_json::Value>) -> Option<String> {
    let raw = match value? {
        serde_json::Value::String(s) => non_empty(s)?,
        serde_json::Value::Object(map) => {
            json_str(map.get("url")).or_else(|| json_str(map.get("original_url")))?
        }
        _ => return None,
    };
    raw.starts_with("https://").then(|| raw.to_string())
}

fn parse_json_args(value: &serde_json::Value) -> Vec<String> {
    match value {
        serde_json::Value::String(s) => split_args(s),
        serde_json::Value::Array(items) => items
            .iter()
            .filter_map(|v| v.as_str().and_then(non_empty).map(str::to_string))
            .collect(),
        _ => Vec::new(),
    }
}

fn split_args(raw: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    for ch in raw.chars() {
        match ch {
            '"' => in_quotes = !in_quotes,
            c if c.is_whitespace() && !in_quotes => {
                if !cur.is_empty() {
                    args.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        args.push(cur);
    }
    args
}

fn has_any_art(art: &OwnedArt) -> bool {
    art.cover.is_some() || art.background.is_some() || art.logo.is_some() || art.icon.is_some()
}

fn non_empty(s: &str) -> Option<&str> {
    let trimmed = s.trim();
    (!trimmed.is_empty()).then_some(trimmed)
}

/// Extracts `TapTap.exe` from `HKCU\Software\Classes\taptap\shell\open\command`
/// in Wine's `user.reg`.
pub fn exe_from_user_reg(user_reg: &Registry) -> Option<String> {
    let cmd = user_reg.string(HKCU_PROTOCOL_KEY, "")?.trim();
    extract_command_exe(cmd)
}

/// Extracts an executable path from a Windows command line or `DisplayIcon`
/// string (handling quoted paths, unquoted paths containing spaces up to
/// `.exe`, and any trailing `,0` icon index).
pub(crate) fn extract_command_exe(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let path = if let Some(rest) = trimmed.strip_prefix('"') {
        rest.split_once('"')?.0
    } else if let Some(exe_path) = slice_unquoted_exe(trimmed) {
        exe_path
    } else {
        trimmed.split_whitespace().next()?
    };
    let path = strip_icon_index(path).trim();
    (!path.is_empty()).then(|| path.to_string())
}

fn slice_unquoted_exe(trimmed: &str) -> Option<&str> {
    let bytes = trimmed.as_bytes();
    let mut i = 0usize;
    while let Some(window) = bytes.get(i..i.saturating_add(4)) {
        if window.eq_ignore_ascii_case(b".exe") {
            let end = i + 4;
            let at_boundary = match bytes.get(end) {
                None => true,
                Some(&b) => b.is_ascii_whitespace() || b == b',',
            };
            if at_boundary {
                return trimmed.get(..end);
            }
        }
        i += 1;
    }
    None
}

fn strip_icon_index(path: &str) -> &str {
    path.rsplit_once(',')
        .filter(|(_, idx)| {
            let t = idx.trim();
            !t.is_empty() && t.chars().all(|c| c.is_ascii_digit() || c == '-')
        })
        .map_or(path, |(p, _)| p)
}

/// The TapTap games installed in the Wine prefix at `prefix`.
pub fn scan_prefix(prefix: &Path) -> ScanReport {
    let mut warnings = Vec::new();
    let system_reg = registry::load_machine(prefix, &mut warnings);
    let user_reg = registry::load_user(prefix, &mut warnings);
    let mut report = scan_with_registries(Some(prefix), &drive_c(prefix), &system_reg, &user_reg);
    report.warnings.splice(0..0, warnings);
    report
}

/// The TapTap games installed on `drive` (`drive_c`, or `C:\`), with `registry`
/// holding `HKEY_LOCAL_MACHINE`.
pub fn scan_drive(drive: &Path, registry: &Registry) -> ScanReport {
    scan_with_registries(None, drive, registry, &Registry::new())
}

pub(crate) fn scan_with_registries(
    prefix: Option<&Path>,
    drive: &Path,
    system_reg: &Registry,
    user_reg: &Registry,
) -> ScanReport {
    let mut report = ScanReport::default();
    let mut app_info_titles: HashMap<String, String> = HashMap::new();

    let db_paths = collect_db_paths(drive);

    for path in db_paths {
        if !path.is_file() {
            continue;
        }
        let parsed = read_taptap_db(&path, MAX_TAPTAP_DB_BYTES)
            .and_then(|bytes| parse_taptap_db_with_meta(&bytes));
        match parsed {
            Ok((sub, meta)) => {
                for (id, info) in meta {
                    if let Some(title) = info.title {
                        app_info_titles.entry(id).or_insert(title);
                    }
                }
                for game in sub.games {
                    if !report.games.iter().any(|g| g.id == game.id) {
                        report.games.push(game);
                    }
                }
                for owned in sub.owned {
                    if !report.owned.iter().any(|o| o.id == owned.id) {
                        report.owned.push(owned);
                    }
                }
                report.warnings.extend(sub.warnings);
            }
            Err(e) => report.warnings.push(format!("{e:#}")),
        }
    }

    retain_present(drive, &mut report);
    // Keep only artwork entries for installed games so TapTap stays installed-only.
    let present_ids: Vec<String> = report.games.iter().map(|g| g.id.clone()).collect();
    report.owned.retain(|o| present_ids.contains(&o.id));

    // Fallback scan of `TapTap/PC Games/*` on drive C and any drive referenced
    // by TapTap's registry entries.
    let mut game_roots: Vec<(char, PathBuf)> =
        vec![('C', join_path_case_insensitive(drive, GAMES_DIR))];
    for reg_path in [
        system_reg
            .machine_string(HKLM_TAPTAP_KEY, "InstallPath")
            .map(str::to_string),
        exe_from_user_reg(user_reg),
    ]
    .into_iter()
    .flatten()
    {
        if let Some(letter) = drive_letter(&reg_path)
            && !game_roots.iter().any(|(d, _)| *d == letter)
            && let Some(dir) =
                resolve_windows_path(prefix, drive, &format!("{letter}:\\TapTap\\PC Games"))
            && dir.is_dir()
        {
            game_roots.push((letter, dir));
        }
    }

    for (letter, games_root) in game_roots {
        scan_fallback_games_dir(letter, &games_root, &app_info_titles, &mut report);
    }

    report
}

fn read_taptap_db(path: &Path, max_bytes: u64) -> anyhow::Result<Vec<u8>> {
    let file =
        std::fs::File::open(path).with_context(|| format!("Couldn't read {}", path.display()))?;
    let len = file
        .metadata()
        .with_context(|| format!("Couldn't read metadata for {}", path.display()))?
        .len();
    if len > max_bytes {
        bail!(
            "Skipped TapTap database {}: size ({len} bytes) exceeds {max_bytes}-byte safety limit",
            path.display()
        );
    }
    let mut bytes = Vec::with_capacity(usize::try_from(len).unwrap_or(0));
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)
        .with_context(|| format!("Couldn't read {}", path.display()))?;
    if bytes.len() as u64 > max_bytes {
        bail!(
            "Skipped TapTap database {}: size exceeds {max_bytes}-byte safety limit",
            path.display()
        );
    }
    Ok(bytes)
}

fn collect_db_paths(drive: &Path) -> Vec<PathBuf> {
    let paths: Vec<PathBuf> = user_homes(drive)
        .into_iter()
        .map(|user| join_path_case_insensitive(&user, USER_DB))
        .collect();
    #[cfg(windows)]
    {
        let mut paths = paths;
        if let Some(appdata) = std::env::var_os("APPDATA") {
            let win_db = PathBuf::from(appdata).join("TapTap").join("taptap.db");
            if !paths.iter().any(|p| p == &win_db) {
                paths.push(win_db);
            }
        }
        paths
    }
    #[cfg(not(windows))]
    {
        paths
    }
}

fn drive_letter(windows_path: &str) -> Option<char> {
    let bytes = windows_path.trim().trim_matches('"').as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        Some((bytes[0] as char).to_ascii_uppercase())
    } else {
        None
    }
}

fn scan_fallback_games_dir(
    drive_letter: char,
    games_root: &Path,
    titles: &HashMap<String, String>,
    report: &mut ScanReport,
) {
    let Ok(entries) = std::fs::read_dir(games_root) else {
        return;
    };
    let mut folders: Vec<_> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.file_name())
        .collect();
    folders.sort();

    for folder in folders {
        let name = folder.to_string_lossy();
        if name.starts_with('.') || name.is_empty() {
            continue;
        }
        let windows_dir = format!("{drive_letter}:\\TapTap\\PC Games\\{name}");
        let already_known = report.games.iter().any(|g| {
            g.id == name.as_ref()
                || g.install_dir
                    .to_string_lossy()
                    .trim_end_matches(['\\', '/'])
                    .eq_ignore_ascii_case(&windows_dir)
        });
        if already_known {
            continue;
        }
        let folder_path = games_root.join(&folder);
        let executable = find_fallback_exe(&folder_path);
        // Require a discoverable executable (or a non-empty numeric app id dir)
        // so empty leftover folders do not appear as games.
        let is_non_empty_id = name.chars().all(|c| c.is_ascii_digit())
            && std::fs::read_dir(&folder_path)
                .ok()
                .is_some_and(|mut it| it.next().is_some());
        if executable.is_none() && !is_non_empty_id {
            continue;
        }
        let title = titles
            .get(name.as_ref())
            .cloned()
            .unwrap_or_else(|| name.to_string());
        let launch = match &executable {
            Some(exe) => LaunchSpec::GameExe {
                executable: exe.clone(),
                args: Vec::new(),
            },
            None => LaunchSpec::LauncherArgs(Vec::new()),
        };
        report.games.push(InstalledGame {
            launcher: Launcher::TapTap,
            id: name.to_string(),
            title,
            install_dir: PathBuf::from(windows_dir),
            executable,
            launch,
        });
    }
}

/// Finds a launchable `.exe` at depth 0 or 1 inside `game_dir`, preferring
/// `*launcher*.exe` and skipping uninstallers/redistributables.
fn find_fallback_exe(game_dir: &Path) -> Option<String> {
    let mut candidates: Vec<String> = Vec::new();
    let Ok(entries) = std::fs::read_dir(game_dir) else {
        return None;
    };
    let mut top: Vec<_> = entries.flatten().collect();
    top.sort_by_key(|e| e.file_name());
    for entry in top {
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        if path.is_file() {
            if is_candidate_exe(&name) {
                candidates.push(name);
            }
        } else if path.is_dir()
            && let Ok(sub_entries) = std::fs::read_dir(&path)
        {
            let mut sub: Vec<_> = sub_entries.flatten().collect();
            sub.sort_by_key(|e| e.file_name());
            for child in sub {
                if child.path().is_file() {
                    let child_name = child.file_name().to_string_lossy().into_owned();
                    if is_candidate_exe(&child_name) {
                        candidates.push(format!("{name}/{child_name}"));
                    }
                }
            }
        }
    }
    candidates
        .iter()
        .find(|rel| rel.to_ascii_lowercase().contains("launcher"))
        .or_else(|| candidates.first())
        .cloned()
}

fn is_candidate_exe(file_name: &str) -> bool {
    let lower = file_name.to_ascii_lowercase();
    lower.ends_with(".exe")
        && !IGNORED_EXE_PREFIXES
            .iter()
            .any(|prefix| lower.starts_with(prefix))
}

#[cfg(test)]
pub(crate) mod tests;
