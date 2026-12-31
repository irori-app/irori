//! Per-game custom save folder validation, Ludusavi `customGames` YAML
//! injection, and config-aware backup/restore helpers.
//!
//! Custom save folders let Ludusavi scan, back up, and restore saves for games
//! missing from its manifest (such as sideloaded or modded titles) or extend
//! an existing manifest match with extra folders, without mutating Ludusavi's
//! own `config.yaml`.

use std::path::{Component, Path, PathBuf};

use anyhow::{Result, anyhow, bail};
use irori_core::cmd_spec::CancellationToken;
use irori_core::paths::expand_home;
use irori_core_io::fs_guard::is_user_mount_subpath;

use crate::client::{Ludusavi, Operation, Retention, Shared, parse_operation};
use crate::preview::{os, shared};

/// Maximum number of custom save folders allowed per game.
pub const MAX_CUSTOM_SAVE_PATHS: usize = 16;

/// System directories whose contents must never be scanned or backed up as
/// custom game save folders.
const POSIX_SYSTEM_ROOTS: &[&str] = &[
    "/bin", "/boot", "/dev", "/etc", "/lib", "/lib32", "/lib64", "/proc", "/root", "/run", "/sbin",
    "/snap", "/sys", "/usr", "/var",
];

fn strip_verbatim_prefix(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let text = path.to_string_lossy();
        if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{rest}"));
        }
        if let Some(rest) = text.strip_prefix(r"\\?\") {
            return PathBuf::from(rest);
        }
    }
    path.to_path_buf()
}

fn normalize_lexical(path: &Path) -> PathBuf {
    strip_verbatim_prefix(path)
        .components()
        .filter(|c| !matches!(c, Component::CurDir))
        .collect()
}

fn canonicalize_existing_ancestor(path: &Path) -> PathBuf {
    let norm = normalize_lexical(path);
    if let Ok(resolved) = std::fs::canonicalize(&norm) {
        return strip_verbatim_prefix(&resolved);
    }
    if norm.components().any(|c| c == Component::ParentDir) {
        return norm;
    }
    let mut tail = Vec::new();
    let mut cur = norm.as_path();
    while let Some(name) = cur.file_name() {
        tail.push(name.to_os_string());
        let Some(parent) = cur.parent() else {
            return norm;
        };
        if let Ok(resolved) = std::fs::canonicalize(parent) {
            let mut out = strip_verbatim_prefix(&resolved);
            for part in tail.into_iter().rev() {
                out.push(part);
            }
            return out;
        }
        cur = parent;
    }
    norm
}

fn comparable_key(path: &Path) -> String {
    let clean = normalize_lexical(path);
    let text = clean.to_string_lossy().replace('\\', "/");
    let trimmed = if text.len() > 1 {
        text.trim_end_matches('/')
    } else {
        text.as_str()
    };
    if cfg!(windows) {
        trimmed.to_ascii_lowercase()
    } else {
        trimmed.to_string()
    }
}

/// Whether `a` and `b` refer to the same folder path after normalization
/// (case-insensitive on Windows).
pub fn same_folder_path(a: &Path, b: &Path) -> bool {
    comparable_key(a) == comparable_key(b)
}

fn path_contains(parent: &Path, child: &Path) -> bool {
    let p = comparable_key(parent);
    let c = comparable_key(child);
    if p == c {
        return true;
    }
    c.strip_prefix(&p)
        .is_some_and(|rest| rest.starts_with('/') || p.ends_with('/'))
}

fn path_overlaps(a: &Path, b: &Path) -> bool {
    path_contains(a, b) || path_contains(b, a)
}

fn is_system_dir(candidate: &Path, in_home: bool, in_temp: bool) -> bool {
    if in_temp || in_home || is_user_mount_subpath(candidate) {
        return false;
    }
    if cfg!(target_os = "macos")
        && ["/System", "/Library", "/private"]
            .iter()
            .any(|root| path_contains(Path::new(root), candidate))
    {
        return true;
    }
    if cfg!(windows) {
        // Keep `ProgramData` allowed because Windows games store saves there.
        return ["SystemRoot", "WINDIR"]
            .iter()
            .filter_map(std::env::var_os)
            .any(|root| path_contains(Path::new(&root), candidate));
    }
    POSIX_SYSTEM_ROOTS
        .iter()
        .any(|root| path_contains(Path::new(root), candidate))
}

fn check_safe_candidate(
    candidate: &Path,
    display_path: &Path,
    home: Option<&Path>,
    temp: &Path,
    backup_root: Option<&Path>,
) -> Result<()> {
    let depth = candidate
        .components()
        .filter(|c| matches!(c, Component::Normal(_)))
        .count();
    if depth < 2 {
        bail!(
            "Refusing save folder {}: top-level or drive root folders aren’t allowed.",
            display_path.display()
        );
    }
    if let Some(home) = home
        && path_contains(candidate, home)
    {
        bail!(
            "Refusing save folder {}: choose a subfolder instead of your home folder.",
            display_path.display()
        );
    }
    let in_home = home.is_some_and(|h| path_contains(h, candidate) && !path_contains(candidate, h));
    let in_temp = path_contains(temp, candidate) && !path_contains(candidate, temp);
    if is_system_dir(candidate, in_home, in_temp) {
        bail!(
            "Refusing save folder {}: system folders can’t be used as game save folders.",
            display_path.display()
        );
    }
    if let Some(root) = backup_root
        && path_overlaps(candidate, root)
    {
        bail!(
            "Refusing save folder {}: it overlaps Ludusavi’s backup folder ({}).",
            display_path.display(),
            root.display()
        );
    }
    Ok(())
}

/// Validate a user-supplied custom save folder path.
///
/// Rejects empty/control-character strings, relative paths, `..` traversal,
/// top-level roots, `$HOME` (or its ancestors), OS system folders, overlaps
/// with `backup_root`, and symlink escapes targeting any disallowed location.
/// When `require_existing` is `true`, the path must exist on disk and be a
/// directory.
pub fn validate_custom_save_folder(
    raw: &str,
    home: Option<&Path>,
    backup_root: Option<&Path>,
    require_existing: bool,
) -> Result<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!("Save folder path cannot be empty.");
    }
    if trimmed.contains(['\0', '\r', '\n']) {
        bail!("Save folder path contains invalid characters.");
    }
    let expanded = expand_home(trimmed);
    if !expanded.is_absolute() || expanded.components().any(|c| c == Component::ParentDir) {
        bail!(
            "Refusing save folder {}: path must be an absolute folder without ‘..’.",
            expanded.display()
        );
    }
    let clean = normalize_lexical(&expanded);
    if require_existing {
        let meta = std::fs::metadata(&clean)
            .map_err(|_| anyhow!("Save folder {} does not exist.", clean.display()))?;
        if !meta.is_dir() {
            bail!(
                "Refusing save folder {}: path is not a folder.",
                clean.display()
            );
        }
    }
    let resolved = canonicalize_existing_ancestor(&clean);
    let temp = canonicalize_existing_ancestor(&std::env::temp_dir());
    let resolved_home = home.map(canonicalize_existing_ancestor);
    let resolved_backup = backup_root.map(canonicalize_existing_ancestor);

    check_safe_candidate(&clean, &clean, home, &temp, backup_root)?;
    check_safe_candidate(
        &resolved,
        &clean,
        resolved_home.as_deref(),
        &temp,
        resolved_backup.as_deref(),
    )?;
    Ok(clean)
}

/// Format a validated literal directory path for Ludusavi's `customGames[].files`:
/// forward slashes, trimmed trailing slash, and bracket-escaped glob metacharacters
/// so literal folder names containing `[` / `]` / `*` / `?` match verbatim.
fn to_ludusavi_path(path: &Path) -> String {
    let normalized = strip_verbatim_prefix(path)
        .to_string_lossy()
        .replace('\\', "/");
    let trimmed = if normalized.len() > 1 {
        normalized.trim_end_matches('/')
    } else {
        normalized.as_str()
    };
    let mut out = String::with_capacity(trimmed.len());
    for ch in trimmed.chars() {
        match ch {
            '[' => out.push_str("[[]"),
            ']' => out.push_str("[]]"),
            '*' => out.push_str("[*]"),
            '?' => out.push_str("[?]"),
            other => out.push(other),
        }
    }
    out
}

/// Merge `folders` into a copy of Ludusavi's `config.yaml` under `customGames`
/// for `title` using `integration: extend` so built-in manifest paths (when
/// present) and any existing user-defined `customGames` entries are preserved.
pub fn configure_custom_game(config: &str, title: &str, folders: &[PathBuf]) -> Result<String> {
    use serde_yaml_ng::{Mapping, Value};

    let mut root: Value = if config.trim().is_empty() {
        Value::Mapping(Mapping::new())
    } else {
        serde_yaml_ng::from_str(config)?
    };
    let root_map = root
        .as_mapping_mut()
        .ok_or_else(|| anyhow!("Ludusavi’s settings aren’t what Irori expects"))?;

    let mut formatted: Vec<String> = Vec::new();
    for folder in folders {
        let entry = to_ludusavi_path(folder);
        if !entry.is_empty() && !formatted.contains(&entry) {
            formatted.push(entry);
        }
    }
    if formatted.is_empty() {
        return Ok(serde_yaml_ng::to_string(&root)?);
    }

    let list_val = root_map
        .entry(Value::String("customGames".into()))
        .or_insert_with(|| Value::Sequence(Vec::new()));
    if !list_val.is_sequence() {
        *list_val = Value::Sequence(Vec::new());
    }
    let list = list_val
        .as_sequence_mut()
        .ok_or_else(|| anyhow!("Ludusavi customGames is not a list"))?;

    let existing = list.iter_mut().find_map(|item| {
        let map = item.as_mapping_mut()?;
        let name = map.get(Value::String("name".into()))?.as_str()?;
        (name == title).then_some(map)
    });

    if let Some(game) = existing {
        game.insert(Value::String("enabled".into()), Value::Bool(true));
        game.insert(Value::String("ignore".into()), Value::Bool(false));
        let files_val = game
            .entry(Value::String("files".into()))
            .or_insert_with(|| Value::Sequence(Vec::new()));
        if !files_val.is_sequence() {
            *files_val = Value::Sequence(Vec::new());
        }
        let files = files_val
            .as_sequence_mut()
            .ok_or_else(|| anyhow!("Ludusavi customGames files is not a list"))?;
        for path in formatted {
            let already = files.iter().any(|v| v.as_str() == Some(path.as_str()));
            if !already {
                files.push(Value::String(path));
            }
        }
    } else {
        let mut entry = Mapping::new();
        entry.insert(Value::String("name".into()), Value::String(title.into()));
        entry.insert(Value::String("enabled".into()), Value::Bool(true));
        entry.insert(Value::String("ignore".into()), Value::Bool(false));
        entry.insert(
            Value::String("integration".into()),
            Value::String("extend".into()),
        );
        entry.insert(
            Value::String("files".into()),
            Value::Sequence(formatted.into_iter().map(Value::String).collect()),
        );
        entry.insert(
            Value::String("registry".into()),
            Value::Sequence(Vec::new()),
        );
        list.push(Value::Mapping(entry));
    }

    Ok(serde_yaml_ng::to_string(&root)?)
}

/// Temporary Ludusavi configuration directory plus extra host folders that
/// must be mounted into a Flatpak Ludusavi sandbox for a backup or preview.
#[derive(Debug, Clone, Copy)]
pub struct CustomConfig<'a> {
    pub dir: &'a Path,
    pub shared: &'a [PathBuf],
}

impl Ludusavi {
    /// Back up `title`'s saves, optionally reading a temporary configuration
    /// folder (holding `customGames` folders) and sharing extra directories
    /// with a Flatpak Ludusavi.
    pub async fn backup_with_config(
        &self,
        title: &str,
        wine_prefix: Option<&Path>,
        folder: Option<&Path>,
        limits: Retention,
        custom: Option<CustomConfig<'_>>,
        cancel: CancellationToken,
    ) -> Result<Operation> {
        let mut args = os(&["backup", "--api", "--force"]);
        if let Some(full) = limits.full {
            args.push("--full-limit".into());
            args.push(full.to_string().into());
        }
        if let Some(differential) = limits.differential {
            args.push("--differential-limit".into());
            args.push(differential.to_string().into());
        }
        if let Some(prefix) = wine_prefix {
            args.push("--wine-prefix".into());
            args.push(prefix.into());
        }
        if let Some(folder) = folder {
            args.push("--path".into());
            args.push(folder.into());
        }
        args.push("--".into());
        args.push(title.into());
        let mut shared_paths = shared(wine_prefix, folder);
        let spec = match custom {
            Some(cfg) => {
                for dir in cfg.shared {
                    shared_paths.push(Shared {
                        path: dir.as_path(),
                        create: false,
                    });
                }
                shared_paths.push(Shared {
                    path: cfg.dir,
                    create: false,
                });
                self.spec_with_config(cfg.dir, args, &shared_paths)
            }
            None => self.spec(args, &shared_paths),
        };
        let json = self.call_spec(spec, Some(cancel)).await?;
        parse_operation(&json, title)
    }

    /// Restore `backup` of `title`, sharing `extra_shared` custom save folders
    /// (`:create`) when running Ludusavi inside Flatpak.
    pub async fn restore_with_shared(
        &self,
        title: &str,
        backup: Option<&str>,
        folder: Option<&Path>,
        preview: bool,
        config: Option<&Path>,
        extra_shared: &[PathBuf],
    ) -> Result<Operation> {
        let mut args = os(&["restore", "--api", "--force"]);
        if preview {
            args.push("--preview".into());
        }
        if let Some(backup) = backup {
            args.push("--backup".into());
            args.push(backup.into());
        }
        if let Some(folder) = folder {
            args.push("--path".into());
            args.push(folder.into());
        }
        args.push("--".into());
        args.push(title.into());
        let mut shared_paths = shared(None, folder);
        for dir in extra_shared {
            shared_paths.push(Shared {
                path: dir.as_path(),
                create: true,
            });
        }
        let spec = match config {
            Some(config_dir) => {
                shared_paths.push(Shared {
                    path: config_dir,
                    create: false,
                });
                self.spec_with_config(config_dir, args, &shared_paths)
            }
            None => self.spec(args, &shared_paths),
        };
        let json = self.call_spec(spec, None).await?;
        parse_operation(&json, title)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_safe_custom_save_folders_and_rejects_unsafe_paths() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home").join("player");
        let saves = home.join("Documents").join("FH2 Azimuth").join("Saves");
        let backup_root = home.join("ludusavi-backup");
        std::fs::create_dir_all(&saves).unwrap();
        std::fs::create_dir_all(&backup_root).unwrap();

        let ok = validate_custom_save_folder(
            &saves.to_string_lossy(),
            Some(&home),
            Some(&backup_root),
            true,
        )
        .unwrap();
        assert_eq!(ok, normalize_lexical(&saves));

        // Reject empty, newlines, relative, and `..` traversal.
        assert!(validate_custom_save_folder("", Some(&home), None, false).is_err());
        assert!(validate_custom_save_folder("   ", Some(&home), None, false).is_err());
        assert!(validate_custom_save_folder("relative/saves", Some(&home), None, false).is_err());
        let traversal = format!("{}/../other", saves.display());
        assert!(validate_custom_save_folder(&traversal, Some(&home), None, false).is_err());
        let with_newline = format!("{}\n/etc", saves.display());
        assert!(validate_custom_save_folder(&with_newline, Some(&home), None, false).is_err());

        // Reject $HOME itself and its ancestor.
        assert!(
            validate_custom_save_folder(&home.to_string_lossy(), Some(&home), None, true).is_err()
        );
        assert!(
            validate_custom_save_folder(
                &home.parent().unwrap().to_string_lossy(),
                Some(&home),
                None,
                true
            )
            .is_err()
        );

        // Reject overlap with Ludusavi's backup root in either direction.
        assert!(
            validate_custom_save_folder(
                &backup_root.to_string_lossy(),
                Some(&home),
                Some(&backup_root),
                true
            )
            .is_err()
        );
        let inside_backup = backup_root.join("Forza");
        std::fs::create_dir_all(&inside_backup).unwrap();
        assert!(
            validate_custom_save_folder(
                &inside_backup.to_string_lossy(),
                Some(&home),
                Some(&backup_root),
                true
            )
            .is_err()
        );

        // Reject plain files and missing directories when require_existing = true.
        let file = saves.join("slot1.sav");
        std::fs::write(&file, b"save").unwrap();
        assert!(
            validate_custom_save_folder(&file.to_string_lossy(), Some(&home), None, true).is_err()
        );
        let missing = home.join("Documents").join("MissingSaves");
        assert!(
            validate_custom_save_folder(&missing.to_string_lossy(), Some(&home), None, true)
                .is_err()
        );
        // Existing requirement off accepts a safe non-existent path (e.g. unmounted drive).
        assert!(
            validate_custom_save_folder(&missing.to_string_lossy(), Some(&home), None, false)
                .is_ok()
        );

        // Reject OS root / system folders.
        #[cfg(unix)]
        {
            assert!(validate_custom_save_folder("/", Some(&home), None, false).is_err());
            assert!(validate_custom_save_folder("/etc/passwd", Some(&home), None, false).is_err());
            assert!(validate_custom_save_folder("/usr/local", Some(&home), None, false).is_err());
        }
        #[cfg(windows)]
        {
            assert!(validate_custom_save_folder(r"C:\", Some(&home), None, false).is_err());
            assert!(
                validate_custom_save_folder(r"C:\Windows\System32", Some(&home), None, false)
                    .is_err()
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlink_escape_to_home_or_system_dir() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home").join("player");
        let games = home.join("Games");
        std::fs::create_dir_all(&games).unwrap();

        let link_home = games.join("escape-home");
        std::os::unix::fs::symlink(&home, &link_home).unwrap();
        assert!(
            validate_custom_save_folder(&link_home.to_string_lossy(), Some(&home), None, true)
                .is_err()
        );

        let link_etc = games.join("escape-etc");
        std::os::unix::fs::symlink("/etc", &link_etc).unwrap();
        assert!(
            validate_custom_save_folder(&link_etc.to_string_lossy(), Some(&home), None, true)
                .is_err()
        );
    }

    #[test]
    fn escapes_glob_metacharacters_and_normalizes_separators() {
        assert_eq!(
            to_ludusavi_path(Path::new(r"C:\Games\Forza [Azimuth]\Saves\")),
            "C:/Games/Forza [[]Azimuth[]]/Saves"
        );
        assert_eq!(
            to_ludusavi_path(Path::new("/home/u/My*Game?/Saves/")),
            "/home/u/My[*]Game[?]/Saves"
        );
        assert_eq!(
            to_ludusavi_path(Path::new("/home/u/Plain/Saves")),
            "/home/u/Plain/Saves"
        );
    }

    #[test]
    fn configures_custom_game_extending_manifest_and_preserving_existing_entries() {
        let own = "manifest:\n  url: https://example.invalid/m.yaml\ncustomGames:\n  - name: Other Game\n    files:\n      - /other/saves\n    registry: []\n";
        let out = configure_custom_game(
            own,
            "Forza Horizon 2 Azimuth",
            &[
                PathBuf::from("/games/fh2/saves"),
                PathBuf::from("/games/fh2/saves/"),
                PathBuf::from("/games/fh2 [mod]/extra"),
            ],
        )
        .unwrap();
        let v: serde_yaml_ng::Value = serde_yaml_ng::from_str(&out).unwrap();
        let games = v["customGames"].as_sequence().unwrap();
        assert_eq!(games.len(), 2);
        assert_eq!(games[0]["name"].as_str(), Some("Other Game"));
        assert_eq!(games[1]["name"].as_str(), Some("Forza Horizon 2 Azimuth"));
        assert_eq!(games[1]["enabled"].as_bool(), Some(true));
        assert_eq!(games[1]["ignore"].as_bool(), Some(false));
        assert_eq!(games[1]["integration"].as_str(), Some("extend"));
        let files: Vec<&str> = games[1]["files"]
            .as_sequence()
            .unwrap()
            .iter()
            .filter_map(|x| x.as_str())
            .collect();
        assert_eq!(files, ["/games/fh2/saves", "/games/fh2 [[]mod[]]/extra"]);

        // Extending an existing entry preserves its existing files and registry keys.
        let with_existing = "customGames:\n  - name: Skyrim\n    files:\n      - /existing/path\n    registry:\n      - HKEY_CURRENT_USER/Software/Bethesda\n";
        let merged = configure_custom_game(
            with_existing,
            "Skyrim",
            &[
                PathBuf::from("/existing/path"),
                PathBuf::from("/modded/saves"),
            ],
        )
        .unwrap();
        let mv: serde_yaml_ng::Value = serde_yaml_ng::from_str(&merged).unwrap();
        let mgames = mv["customGames"].as_sequence().unwrap();
        assert_eq!(mgames.len(), 1);
        assert_eq!(mgames[0]["enabled"].as_bool(), Some(true));
        assert_eq!(mgames[0]["ignore"].as_bool(), Some(false));
        let mfiles: Vec<&str> = mgames[0]["files"]
            .as_sequence()
            .unwrap()
            .iter()
            .filter_map(|x| x.as_str())
            .collect();
        assert_eq!(mfiles, ["/existing/path", "/modded/saves"]);
        assert_eq!(
            mgames[0]["registry"][0].as_str(),
            Some("HKEY_CURRENT_USER/Software/Bethesda")
        );
    }

    #[test]
    fn same_folder_path_normalizes_trailing_slashes() {
        assert!(same_folder_path(
            Path::new("/home/u/Saves/"),
            Path::new("/home/u/Saves")
        ));
        assert!(!same_folder_path(
            Path::new("/home/u/SavesA"),
            Path::new("/home/u/SavesB")
        ));
    }
}
