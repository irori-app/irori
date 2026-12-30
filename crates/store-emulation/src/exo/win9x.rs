//! eXoWin9x support: DOSBox-X and 86Box selection, `util/win9x.txt` parsing,
//! VHD path awareness, and launch configuration preparation.
//!
//! Never modifies files inside the user's eXo collection folder; all derived
//! configs and solo netboot files are written into Irori's launch cache.

use std::collections::{BTreeMap, HashMap};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::cmd_spec::CommandSpec;
use irori_core_io::json_store;
use serde_json::Value;

use super::conf::{exo_host_base, path_for_dosbox, resolve_host_rel, rewrite_host_paths};
use super::{ExoEntryMeta, find_file_ci};

/// Maximum `util/win9x.txt` size read from disk (4 MiB).
const MAX_WIN9X_MAP_BYTES: u64 = 4 * 1024 * 1024;
/// Maximum config file size read from disk (2 MiB).
const MAX_WIN9X_CONF_BYTES: u64 = 2 * 1024 * 1024;

/// Which Windows 9x emulator an eXoWin9x title uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Win9xEngine {
    DosboxX,
    Box86,
}

impl Win9xEngine {
    /// Matching Irori engine manifest id.
    pub fn engine_id(self) -> &'static str {
        match self {
            Self::DosboxX => "dosbox-x",
            Self::Box86 => "86box",
        }
    }
}

/// Parsed per-game emulator assignments from `eXo/util/win9x.txt`.
#[derive(Debug, Default, Clone)]
pub struct Win9xEngineMap {
    entries: HashMap<String, Win9xEngine>,
}

impl Win9xEngineMap {
    /// Load `eXo/util/win9x.txt` (or `util/win9x.txt`) under `exo_root` when present.
    pub fn load(exo_root: &Path) -> Self {
        let candidates = [
            exo_root.join("eXo").join("util"),
            exo_root.join("util"),
            exo_root.join("eXo").join("eXoWin9x").join("util"),
        ];
        for dir in candidates {
            if let Some(path) = find_file_ci(&dir, "win9x.txt")
                && let Ok(meta) = std::fs::metadata(&path)
                && meta.len() <= MAX_WIN9X_MAP_BYTES
                && let Ok(raw) = std::fs::read_to_string(&path)
            {
                return Self::parse(&raw);
            }
        }
        Self::default()
    }

    /// Parse `<game>:<launcher>.bat` lines from `win9x.txt`.
    pub fn parse(raw: &str) -> Self {
        let mut entries = HashMap::new();
        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let Some((game, launcher)) = trimmed.rsplit_once(':') else {
                continue;
            };
            let key = game.trim().to_ascii_lowercase();
            if key.is_empty() {
                continue;
            }
            let engine = if launcher.to_ascii_lowercase().contains("86box") {
                Win9xEngine::Box86
            } else {
                Win9xEngine::DosboxX
            };
            entries.insert(key, engine);
        }
        Self { entries }
    }

    /// Look up the declared emulator for a title directory or display title.
    pub fn get(&self, shortcode: &str, title: &str) -> Option<Win9xEngine> {
        self.entries
            .get(&shortcode.to_ascii_lowercase())
            .or_else(|| self.entries.get(&title.to_ascii_lowercase()))
            .copied()
    }
}

/// Discovered VHD images for an eXoWin9x title (C: disposable OS differencing
/// VHD and D: per-game dynamic VHD).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Win9xVhdLayout {
    pub os_c_vhd: Option<PathBuf>,
    pub game_d_vhd: Option<PathBuf>,
}

/// Inspect `game_dir` for the game's VHD images (`C:` OS differencing child vs `D:` game VHD).
pub fn inspect_vhds(game_dir: &Path) -> Win9xVhdLayout {
    let Ok(read) = std::fs::read_dir(game_dir) else {
        return Win9xVhdLayout::default();
    };
    let mut vhds: Vec<PathBuf> = read
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .map(|e| e.path())
        .filter(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("vhd") || e.eq_ignore_ascii_case("img"))
        })
        .collect();
    vhds.sort();

    let mut layout = Win9xVhdLayout::default();
    for path in vhds {
        let lower = path
            .file_name()
            .map(|n| n.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        let is_os_child = lower.contains("win98")
            || lower.contains("win95")
            || lower.contains("w98")
            || lower.contains("w95")
            || lower.contains("os")
            || lower.contains("child")
            || lower.contains("boot");
        if is_os_child && layout.os_c_vhd.is_none() {
            layout.os_c_vhd = Some(path);
        } else if layout.game_d_vhd.is_none() {
            layout.game_d_vhd = Some(path);
        } else if layout.os_c_vhd.is_none() {
            layout.os_c_vhd = Some(path);
        }
    }
    layout
}

/// Determine whether an eXoWin9x title uses DOSBox-X or 86Box.
pub fn detect_engine(
    config_dir: &Path,
    shortcode: &str,
    title: &str,
    map: &Win9xEngineMap,
) -> Win9xEngine {
    if let Some(mapped) = map.get(shortcode, title) {
        return mapped;
    }
    let has_box86_cfg = find_86box_config(config_dir).is_some();
    let has_dosbox_x_conf = find_dosbox_x_config(config_dir).is_some();
    if has_box86_cfg && !has_dosbox_x_conf {
        Win9xEngine::Box86
    } else {
        Win9xEngine::DosboxX
    }
}

/// Find the DOSBox-X config file (`Play.conf` or `dosbox.conf`) inside `config_dir`.
pub fn find_dosbox_x_config(config_dir: &Path) -> Option<PathBuf> {
    find_file_ci(config_dir, "Play.conf").or_else(|| find_file_ci(config_dir, "dosbox.conf"))
}

/// Find the 86Box config file (`play.cfg`, `86box.cfg`, `Host.cfg`, `Join.cfg`) inside `config_dir`.
pub fn find_86box_config(config_dir: &Path) -> Option<PathBuf> {
    for name in ["play.cfg", "86box.cfg", "Host.cfg", "Join.cfg"] {
        if let Some(path) = find_file_ci(config_dir, name) {
            return Some(path);
        }
    }
    None
}

/// Find the primary config file for `engine` inside `config_dir`.
pub fn find_config(config_dir: &Path, engine: Win9xEngine) -> Option<PathBuf> {
    match engine {
        Win9xEngine::DosboxX => {
            find_dosbox_x_config(config_dir).or_else(|| find_86box_config(config_dir))
        }
        Win9xEngine::Box86 => {
            find_86box_config(config_dir).or_else(|| find_dosbox_x_config(config_dir))
        }
    }
}

/// Prepare a DOSBox-X launch configuration for an eXoWin9x title inside `launch_dir`.
///
/// Rewrites `.\` host paths case-insensitively (resolving parent VHD casing such as
/// `Win98jap`/`win98jap`), wires a local solo netboot directory when `netboot` is
/// referenced, and leaves `exo.exo_root` untouched.
pub fn prepare_dosbox_x_conf(
    exo: &ExoEntryMeta,
    launch_dir: &Path,
    app_name: &str,
    values: &BTreeMap<String, Value>,
) -> Result<PathBuf> {
    let host_base = exo_host_base(exo);
    let conf_source = exo
        .conf_path
        .clone()
        .filter(|p| p.is_file())
        .or_else(|| find_dosbox_x_config(&exo.config_dir));
    let raw = match conf_source {
        Some(path) => read_bounded(&path)?,
        None => fallback_dosbox_x_conf(exo),
    };
    let fullscreen = values
        .get("fullscreen")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let translated = translate_dosbox_x_conf(&raw, &host_base, fullscreen);

    let safe_name = irori_core::paths::sanitize(app_name);
    let out_path = launch_dir.join(format!("win9x-{safe_name}.conf"));
    json_store::write_bytes(&out_path, translated.as_bytes())
        .with_context(|| format!("writing DOSBox-X launch config {}", out_path.display()))?;
    Ok(out_path)
}

/// Pure translation from an eXoWin9x `Play.conf` to a portable DOSBox-X config.
pub fn translate_dosbox_x_conf(raw: &str, host_base: &Path, fullscreen: bool) -> String {
    let rewritten = rewrite_host_paths(raw, &|rel| {
        let resolved = resolve_host_rel(host_base, rel);
        let formatted = path_for_dosbox(&resolved);
        let trimmed = formatted.trim_end_matches('/');
        if trimmed.is_empty() || trimmed.ends_with(':') {
            formatted
        } else {
            trimmed.to_string()
        }
    });

    let mut out = String::with_capacity(rewritten.len() + 96);
    let mut section = String::new();
    for line in rewritten.lines() {
        let trimmed = line.trim();
        if let Some(inner) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            section = inner.trim().to_ascii_lowercase();
            out.push_str(line);
            out.push('\n');
            continue;
        }
        if section == "sdl"
            && let Some((k, _)) = trimmed.split_once('=')
            && k.trim().eq_ignore_ascii_case("fullscreen")
        {
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }

    out.push_str("\n[sdl]\n");
    out.push_str(&format!(
        "fullscreen = {}\n",
        if fullscreen { "true" } else { "false" }
    ));
    out
}

fn fallback_dosbox_x_conf(exo: &ExoEntryMeta) -> String {
    let vhds = inspect_vhds(&exo.game_dir);
    let mut out = String::from("[autoexec]\n");
    if let Some(c_vhd) = vhds.os_c_vhd {
        out.push_str(&format!(
            "imgmount c \"{}\" -t hdd -fs fat\n",
            path_for_dosbox(&c_vhd)
        ));
    }
    if let Some(d_vhd) = vhds.game_d_vhd {
        out.push_str(&format!(
            "imgmount d \"{}\" -t hdd -fs fat\n",
            path_for_dosbox(&d_vhd)
        ));
    }
    out.push_str("boot c:\n");
    out
}

/// Prepared 86Box launch paths under Irori's launch cache.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Box86Launch {
    pub cfg_path: PathBuf,
    pub vm_dir: PathBuf,
    pub rom_dir: Option<PathBuf>,
}

/// Prepare an 86Box `.cfg` inside `launch_dir` with absolute, case-resolved
/// image paths (C: differencing VHD, D: game VHD, CD/floppy images).
pub fn prepare_86box_cfg(
    exo: &ExoEntryMeta,
    launch_dir: &Path,
    app_name: &str,
) -> Result<Box86Launch> {
    let cfg_source = find_86box_config(&exo.config_dir)
        .or_else(|| exo.conf_path.clone().filter(|p| p.is_file()))
        .with_context(|| {
            format!(
                "No 86Box configuration (play.cfg) was found in {}",
                exo.config_dir.display()
            )
        })?;
    let raw = read_bounded(&cfg_source)?;
    let host_base = exo_host_base(exo);
    let translated = translate_86box_cfg(&raw, &host_base, &exo.game_dir);

    let safe_name = irori_core::paths::sanitize(app_name);
    let vm_dir = launch_dir.join(format!("86box-{safe_name}"));
    let cfg_path = vm_dir.join("86box.cfg");
    json_store::write_bytes(&cfg_path, translated.as_bytes())
        .with_context(|| format!("writing 86Box launch config {}", cfg_path.display()))?;

    let rom_dir = detect_86box_roms(&exo.exo_root);
    Ok(Box86Launch {
        cfg_path,
        vm_dir,
        rom_dir,
    })
}

/// Translate relative disk/media image paths inside an 86Box `.cfg` into
/// absolute paths resolved case-insensitively against `host_base` and `game_dir`.
pub fn translate_86box_cfg(raw: &str, host_base: &Path, game_dir: &Path) -> String {
    let mut out = String::with_capacity(raw.len() + 128);
    for line in raw.lines() {
        if let Some((k, v)) = line.split_once('=') {
            let key = k.trim();
            let key_lower = key.to_ascii_lowercase();
            let val = v.trim();
            if is_86box_media_key(&key_lower) && !val.is_empty() {
                let resolved = resolve_86box_media_path(val, host_base, game_dir);
                out.push_str(&format!("{key} = {}\n", path_for_dosbox(&resolved)));
                continue;
            }
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

fn is_86box_media_key(key_lower: &str) -> bool {
    key_lower.ends_with("_fn") || key_lower.ends_with("_image_path")
}

fn resolve_86box_media_path(raw: &str, host_base: &Path, game_dir: &Path) -> PathBuf {
    let trimmed = raw.trim_matches('"');
    let stripped = trimmed
        .strip_prefix(".\\")
        .or_else(|| trimmed.strip_prefix("./"))
        .unwrap_or(trimmed);
    let candidate = Path::new(stripped);
    if candidate.is_absolute() && candidate.exists() {
        return candidate.to_path_buf();
    }
    let from_game = resolve_host_rel(game_dir, stripped);
    if from_game.exists() {
        return from_game;
    }
    resolve_host_rel(host_base, stripped)
}

fn detect_86box_roms(exo_root: &Path) -> Option<PathBuf> {
    let base = exo_root.join("eXo").join("emulators");
    for rel in ["86Box/roms", "86box/roms", "86BoxME/roms", "86BoxP2/roms"] {
        let candidate = resolve_host_rel(&base, rel);
        if candidate.is_dir() {
            return Some(candidate);
        }
    }
    None
}

/// Add `--vmpath` and optional `--rompath` flags to an 86Box command.
pub fn inject_86box_args(command: &mut CommandSpec, launch: &Box86Launch) {
    command.args.push(OsString::from("--vmpath"));
    command.args.push(launch.vm_dir.clone().into_os_string());
    if let Some(rom_dir) = &launch.rom_dir {
        command.args.push(OsString::from("--rompath"));
        command.args.push(rom_dir.clone().into_os_string());
    }
}

fn read_bounded(path: &Path) -> Result<String> {
    let meta = std::fs::metadata(path)
        .with_context(|| format!("reading metadata of {}", path.display()))?;
    if meta.len() > MAX_WIN9X_CONF_BYTES {
        bail!("{} exceeds the 2 MiB config size limit", path.display());
    }
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}
