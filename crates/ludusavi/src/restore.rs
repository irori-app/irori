//! Restoring a backup into the game's Wine prefix as it is now.
//!
//! `ludusavi restore` writes each file back to the absolute path it was
//! backed up from, which is wrong whenever the prefix moved: a reinstall in
//! another library, a recreated prefix, another Wine user name, or a backup
//! made on Windows. Ludusavi has no `--wine-prefix` for restores, but it
//! reads redirects from its configuration, so a restore runs with a copy of
//! the user's configuration (`--config`, a throwaway folder) holding
//! redirects into the current prefix. Ludusavi's own configuration is never
//! written.
//!
//! [`plan`] decides, from the paths a preview reports, where each file goes:
//! - the prefix holding most of the files moves into the game's current one
//!   (its Wine user renamed to the current one); a stale copy from another
//!   prefix is left out rather than written over the real one;
//! - Windows paths (a backup made on Windows) go into the current prefix's
//!   `drive_c`, or are left out when the game has no prefix;
//! - the prefix's registry files (`user.reg`, `system.reg`) are left out
//!   unless asked for: restoring them rolls back every program in the
//!   prefix, not just the game.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// What a file of a backup is, for the restore preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FileKind {
    /// A save of the game.
    Save,
    /// A Wine prefix's registry file.
    Registry,
    /// A file of another Wine prefix than the one restored into.
    OtherPrefix,
    /// A Windows path with no place on this computer.
    NoPlace,
}

/// One file of a restore, with where it goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedFile {
    /// Where it was backed up from, as Ludusavi reports it.
    pub original: String,
    /// Where it is written.
    pub target: String,
    pub bytes: u64,
    pub kind: FileKind,
    pub included: bool,
}

/// A path prefix Ludusavi rewrites when restoring.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Redirect {
    pub source: String,
    pub target: String,
}

/// What kind of cross-device or cross-prefix path remapping a restore performs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RedirectKind {
    /// Saves came from a different Wine/Proton prefix on a POSIX host.
    WinePrefix,
    /// Saves came from a Windows PC and are placed into this game's Wine prefix.
    WindowsToWine,
    /// Saves came from a Linux/macOS Wine/Proton prefix and are placed on Windows.
    WineToWindows,
    /// Saves came from another user's home folder on the same OS family.
    UserFolder,
}

/// Host environment context for cross-device restore planning.
#[derive(Debug, Clone, Copy, Default)]
pub struct RestoreContext<'a> {
    /// The game's current Wine/Proton prefix (`drive_c`'s parent), if any.
    pub current_prefix: Option<&'a Path>,
    /// The Wine user inside `current_prefix`, or the Windows username on Windows.
    pub current_user: Option<&'a str>,
    /// Current host user's home folder (for POSIX-to-POSIX home remaps).
    pub current_home: Option<&'a Path>,
    /// Originating device's home folder, when known from a remote sync index.
    pub origin_home: Option<&'a str>,
    /// Single validated local custom save folder for this game, if configured.
    /// Cross-OS `FileKind::NoPlace` entries with a safe shared parent redirect here.
    pub custom_save_folder: Option<&'a Path>,
    /// True when restoring onto a Windows host.
    pub windows_host: bool,
    /// Include Wine prefix registry files (`user.reg`, `system.reg`, `userdef.reg`).
    pub registry: bool,
}

/// Where a restore writes, decided before it runs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    /// Longest source first, so a Wine user's folder is matched before its
    /// prefix.
    pub redirects: Vec<Redirect>,
    pub files: Vec<PlannedFile>,
    /// The prefix or folder the saves came from, when they move into another one.
    pub moved_from: Option<String>,
    /// The destination prefix or folder when `moved_from` is set.
    pub moved_into: Option<String>,
    /// What kind of remapping was applied, for accurate confirmation copy.
    pub redirect_kind: Option<RedirectKind>,
}

impl Plan {
    /// The files written.
    pub fn included(&self) -> impl Iterator<Item = &PlannedFile> {
        self.files.iter().filter(|f| f.included)
    }

    /// Files of `kind` left out.
    pub fn left_out(&self, kind: FileKind) -> usize {
        self.files
            .iter()
            .filter(|f| !f.included && f.kind == kind)
            .count()
    }

    /// The paths to switch off in Ludusavi's `restore.toggledPaths`: both
    /// the original and the redirected path of every file left out, so the
    /// toggle holds whichever Ludusavi compares.
    pub fn toggled_off(&self) -> BTreeSet<String> {
        self.files
            .iter()
            .filter(|f| !f.included)
            .flat_map(|f| [f.original.clone(), f.target.clone()])
            .collect()
    }
}

/// `path` with forward slashes and no trailing one, as Ludusavi writes
/// paths.
fn norm(path: &str) -> String {
    let p = path.replace('\\', "/");
    p.trim_end_matches('/').to_string()
}

/// The prefix a path lies in (everything before its `drive_c`), the Wine
/// user it belongs to (`drive_c/users/<user>`), and the rest after
/// `drive_c`.
fn in_prefix(path: &str) -> Option<(String, Option<String>, String)> {
    let parts: Vec<&str> = path.split('/').collect();
    let at = parts
        .iter()
        .position(|p| p.eq_ignore_ascii_case("drive_c"))?;
    let prefix = parts[..at].join("/");
    let rest = parts[at + 1..].join("/");
    let user = match parts.get(at + 1..at + 3) {
        Some([users, name]) if users.eq_ignore_ascii_case("users") => Some(name.to_string()),
        _ => None,
    };
    Some((prefix, user, rest))
}

/// A Windows drive path (`C:/…`): its drive letter and the rest.
fn windows_path(path: &str) -> Option<(char, &str)> {
    let mut chars = path.chars();
    let letter = chars.next().filter(char::is_ascii_alphabetic)?;
    let rest = path.get(1..)?.strip_prefix(":/")?;
    Some((letter.to_ascii_lowercase(), rest))
}

/// Whether `rest` (a path after `drive_c`'s parent) is a registry file at
/// the prefix's root.
fn is_registry_file(prefix_rest: &str) -> bool {
    matches!(
        prefix_rest.to_ascii_lowercase().as_str(),
        "user.reg" | "system.reg" | "userdef.reg"
    )
}

/// Rewrite `path` with the first redirect whose source it starts with (at a
/// folder boundary).
pub fn redirect(path: &str, redirects: &[Redirect]) -> String {
    for r in redirects {
        if path == r.source {
            return r.target.clone();
        }
        if let Some(rest) = path.strip_prefix(&r.source)
            && rest.starts_with('/')
        {
            return format!("{}{rest}", r.target);
        }
    }
    path.to_string()
}

/// Where each of `files` (path and size, as a preview reports them) goes
/// when restored into `current` (the game's Wine prefix, the folder holding
/// `drive_c`; `None` for a native game) whose Wine user is `user`.
/// `windows_host`: this is Windows.
/// `registry`: restore the prefix's registry files too.
pub fn plan(
    files: &[(String, u64)],
    current: Option<&Path>,
    user: Option<&str>,
    windows_host: bool,
    registry: bool,
) -> Plan {
    plan_with_context(
        files,
        RestoreContext {
            current_prefix: current,
            current_user: user,
            current_home: None,
            origin_home: None,
            custom_save_folder: None,
            windows_host,
            registry,
        },
    )
}

type PrefixInfo = Option<(String, Option<String>, String)>;

/// Detect Wine prefix locations, dominant prefix, and dominant Wine user across `files`.
fn detect_prefixes(files: &[(String, u64)]) -> (Vec<PrefixInfo>, Option<String>, Option<String>) {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut raw = Vec::with_capacity(files.len());
    for (p, _) in files {
        let info = in_prefix(p);
        if let Some((prefix, _, _)) = &info {
            *counts.entry(prefix.clone()).or_default() += 1;
        }
        raw.push(info);
    }
    let prefixes: Vec<PrefixInfo> = files
        .iter()
        .zip(raw)
        .map(|((p, _), place)| {
            place.or_else(|| {
                let (parent, name) = p.rsplit_once('/')?;
                is_registry_file(name).then(|| (parent.to_string(), None, name.to_string()))
            })
        })
        .collect();
    let dominant = counts
        .iter()
        .max_by(|a, b| a.1.cmp(b.1).then_with(|| b.0.cmp(a.0)))
        .map(|(p, _)| p.clone());
    let mut users: BTreeMap<&str, usize> = BTreeMap::new();
    for (prefix, u, _) in prefixes.iter().flatten() {
        if Some(prefix) == dominant.as_ref()
            && let Some(u) = u
        {
            *users.entry(u.as_str()).or_default() += 1;
        }
    }
    let old_user = users
        .iter()
        .max_by(|a, b| a.1.cmp(b.1).then_with(|| b.0.cmp(a.0)))
        .map(|(u, _)| u.to_string());
    (prefixes, dominant, old_user)
}

fn windows_user_dirs(files: &[(String, u64)]) -> BTreeSet<(String, String)> {
    let mut out = BTreeSet::new();
    for (p, _) in files {
        if let Some(('c', rest)) = windows_path(p) {
            let mut parts = rest.split('/');
            if let (Some(users), Some(name)) = (parts.next(), parts.next())
                && users.eq_ignore_ascii_case("users")
                && !name.eq_ignore_ascii_case("public")
                && let Some(prefix) = p.get(..2 + users.len() + 1)
            {
                out.insert((format!("{prefix}/{name}"), name.to_string()));
            }
        }
    }
    out
}

fn is_under_folder(path: &str, folder: &str) -> bool {
    path == folder
        || path
            .strip_prefix(folder)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// Cross-device restore planning supporting Wine prefix moves, Windows-to-Wine,
/// Wine-to-Windows, Windows-to-Windows user remaps, POSIX home remaps, and
/// safe redirection of cross-OS `NoPlace` files into a single local custom save
/// folder.
pub fn plan_with_context(files: &[(String, u64)], ctx: RestoreContext<'_>) -> Plan {
    let files: Vec<(String, u64)> = files.iter().map(|(p, b)| (norm(p), *b)).collect();
    let mut plan = if ctx.windows_host {
        plan_windows_host(files, ctx)
    } else {
        plan_posix_host(files, ctx)
    };
    if let Some(custom_dir) = ctx.custom_save_folder {
        redirect_no_place_to_custom(&mut plan, custom_dir);
    }
    plan
}

fn has_parent_segment(path: &str) -> bool {
    path.split('/').any(|seg| seg == "..")
}

/// Deepest shared non-root parent directory of `paths` (exact forward-slash
/// segments so [`redirect`] matches every path). Returns `None` if empty,
/// containing `..`, or collapsing to `/` or a bare Windows drive (`C:`).
fn common_no_place_root(paths: &[&str]) -> Option<String> {
    if paths.is_empty() || paths.iter().any(|p| has_parent_segment(p)) {
        return None;
    }
    let mut common: Option<Vec<&str>> = None;
    for path in paths {
        let (parent, _) = path.rsplit_once('/')?;
        let segs: Vec<&str> = parent.split('/').collect();
        match &mut common {
            None => common = Some(segs),
            Some(prefix) => {
                let matched = prefix.iter().zip(&segs).take_while(|(a, b)| a == b).count();
                prefix.truncate(matched);
            }
        }
    }
    let segs = common?;
    let first = *segs.first()?;
    let is_posix_root = first.is_empty();
    let is_win_drive = first.len() == 2
        && first
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphabetic)
        && first.as_bytes().get(1) == Some(&b':');
    if !is_posix_root && !is_win_drive {
        return None;
    }
    let normal_after_root = segs
        .get(1..)?
        .iter()
        .filter(|s| !s.is_empty() && **s != ".")
        .count();
    if normal_after_root < 1 {
        return None;
    }
    let root = segs.join("/");
    paths
        .iter()
        .all(|p| is_under_folder(p, &root))
        .then_some(root)
}

fn redirect_no_place_to_custom(plan: &mut Plan, custom_dir: &Path) {
    let raw_dest = norm(&custom_dir.to_string_lossy());
    let dest = raw_dest
        .strip_prefix("//?/")
        .unwrap_or(&raw_dest)
        .to_string();
    if dest.is_empty() || has_parent_segment(&dest) {
        return;
    }
    let no_place: Vec<&str> = plan
        .files
        .iter()
        .filter(|f| f.kind == FileKind::NoPlace)
        .map(|f| f.original.as_str())
        .collect();
    let Some(source) = common_no_place_root(&no_place) else {
        return;
    };
    plan.redirects.push(Redirect {
        source: source.clone(),
        target: dest.clone(),
    });
    irori_core::util::sort_by_key(&mut plan.redirects, |r| std::cmp::Reverse(r.source.len()));

    let mut redirected_any = false;
    for file in &mut plan.files {
        if file.kind != FileKind::NoPlace {
            continue;
        }
        let target = redirect(&file.original, &plan.redirects);
        if is_under_folder(&target, &dest) && !has_parent_segment(&target) {
            file.target = target;
            file.kind = FileKind::Save;
            file.included = true;
            redirected_any = true;
        }
    }
    if redirected_any && plan.redirect_kind.is_none() {
        plan.moved_from = Some(source);
        plan.moved_into = Some(dest);
        plan.redirect_kind = Some(RedirectKind::UserFolder);
    }
}

fn plan_windows_host(files: Vec<(String, u64)>, ctx: RestoreContext<'_>) -> Plan {
    let (prefixes, dominant, old_user) = detect_prefixes(&files);
    let win_user = ctx.current_user.map(str::to_string).or_else(|| {
        ctx.current_home
            .and_then(|h| h.file_name())
            .map(|n| n.to_string_lossy().into_owned())
    });

    let mut redirects = Vec::new();
    let mut moved_from = None;
    let mut moved_into = None;
    let mut redirect_kind = None;

    if let Some(dom) = &dominant {
        if let (Some(old), Some(new)) = (&old_user, &win_user) {
            redirects.push(Redirect {
                source: format!("{dom}/drive_c/users/{old}"),
                target: format!("C:/Users/{new}"),
            });
        }
        redirects.push(Redirect {
            source: format!("{dom}/drive_c"),
            target: "C:".into(),
        });
        moved_from = Some(dom.clone());
        moved_into = Some("C:".into());
        redirect_kind = Some(RedirectKind::WineToWindows);
    }

    if let Some(new) = &win_user {
        for (source, old_name) in windows_user_dirs(&files) {
            if !old_name.eq_ignore_ascii_case(new) {
                let target = format!("C:/Users/{new}");
                if redirect_kind.is_none() {
                    moved_from = Some(source.clone());
                    moved_into = Some(target.clone());
                    redirect_kind = Some(RedirectKind::UserFolder);
                }
                redirects.push(Redirect { source, target });
            }
        }
    }

    irori_core::util::sort_by_key(&mut redirects, |r| std::cmp::Reverse(r.source.len()));

    let planned = files
        .into_iter()
        .zip(prefixes)
        .map(|((original, bytes), place)| {
            let kind = match &place {
                Some((prefix, _, _)) if Some(prefix) != dominant.as_ref() => FileKind::OtherPrefix,
                Some((prefix, None, rest))
                    if prefix.len() + 1 + rest.len() == original.len()
                        && is_registry_file(rest) =>
                {
                    FileKind::Registry
                }
                None if original.starts_with('/') => FileKind::NoPlace,
                _ => FileKind::Save,
            };
            let included = kind == FileKind::Save;
            let target = if included {
                redirect(&original, &redirects)
            } else {
                original.clone()
            };
            PlannedFile {
                original,
                target,
                bytes,
                kind,
                included,
            }
        })
        .collect();

    Plan {
        redirects,
        files: planned,
        moved_from,
        moved_into,
        redirect_kind,
    }
}

fn plan_posix_host(files: Vec<(String, u64)>, ctx: RestoreContext<'_>) -> Plan {
    let current = ctx.current_prefix.map(|c| norm(&c.to_string_lossy()));
    let (prefixes, dominant, old_user) = detect_prefixes(&files);

    let mut redirects = Vec::new();
    let mut moved_from = None;
    let mut moved_into = None;
    let mut redirect_kind = None;

    if let Some(cur) = &current {
        if let Some(dom) = &dominant {
            if let (Some(old), Some(new)) = (&old_user, ctx.current_user)
                && (old != new || dom != cur)
            {
                redirects.push(Redirect {
                    source: format!("{dom}/drive_c/users/{old}"),
                    target: format!("{cur}/drive_c/users/{new}"),
                });
            }
            if dom != cur {
                redirects.push(Redirect {
                    source: dom.clone(),
                    target: cur.clone(),
                });
                moved_from = Some(dom.clone());
                moved_into = Some(cur.clone());
                redirect_kind = Some(RedirectKind::WinePrefix);
            }
        }
        // A backup made on Windows: its user folder and its C: drive.
        if let Some(new) = ctx.current_user {
            for (source, _) in windows_user_dirs(&files) {
                redirects.push(Redirect {
                    source,
                    target: format!("{cur}/drive_c/users/{new}"),
                });
            }
        }
        let drives: BTreeSet<char> = files
            .iter()
            .filter_map(|(p, _)| windows_path(p))
            .map(|(d, _)| d)
            .collect();
        for drive in &drives {
            redirects.push(Redirect {
                source: format!("{}:", drive.to_ascii_uppercase()),
                target: format!("{cur}/drive_{drive}"),
            });
        }
        if !drives.is_empty() && redirect_kind.is_none() {
            moved_from = Some("C:".into());
            moved_into = Some(cur.clone());
            redirect_kind = Some(RedirectKind::WindowsToWine);
        }
    }

    // Native POSIX saves from another user's home folder.
    if let (Some(origin), Some(here)) = (ctx.origin_home, ctx.current_home) {
        let origin = norm(origin);
        let here = norm(&here.to_string_lossy());
        if origin.starts_with('/') && here.starts_with('/') && origin != here {
            let has_home_file = files
                .iter()
                .zip(&prefixes)
                .any(|((p, _), place)| place.is_none() && is_under_folder(p, &origin));
            if has_home_file {
                redirects.push(Redirect {
                    source: origin.clone(),
                    target: here.clone(),
                });
                if redirect_kind.is_none() {
                    moved_from = Some(origin);
                    moved_into = Some(here);
                    redirect_kind = Some(RedirectKind::UserFolder);
                }
            }
        }
    }

    irori_core::util::sort_by_key(&mut redirects, |r| std::cmp::Reverse(r.source.len()));

    let planned = files
        .into_iter()
        .zip(prefixes)
        .map(|((original, bytes), place)| {
            let kind = match (&place, windows_path(&original)) {
                (Some((prefix, _, _)), _) if Some(prefix) != dominant.as_ref() => {
                    FileKind::OtherPrefix
                }
                (Some((prefix, None, rest)), _)
                    if prefix.len() + 1 + rest.len() == original.len()
                        && is_registry_file(rest) =>
                {
                    FileKind::Registry
                }
                (None, Some(_)) if current.is_none() => FileKind::NoPlace,
                _ => FileKind::Save,
            };
            let included = match kind {
                FileKind::Save => true,
                FileKind::Registry => ctx.registry,
                FileKind::OtherPrefix | FileKind::NoPlace => false,
            };
            let target = if kind == FileKind::OtherPrefix {
                original.clone()
            } else {
                redirect(&original, &redirects)
            };
            PlannedFile {
                original,
                target,
                bytes,
                kind,
                included,
            }
        })
        .collect();
    Plan {
        redirects,
        files: planned,
        moved_from,
        moved_into,
        redirect_kind,
    }
}

/// The Wine user of a prefix (the folder holding `drive_c`): `steamuser`
/// when Proton made it, else its only user, else this computer's user.
pub fn wine_user(prefix: &Path) -> Option<String> {
    let mut names: Vec<String> = std::fs::read_dir(prefix.join("drive_c").join("users"))
        .ok()?
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| !n.eq_ignore_ascii_case("public"))
        .collect();
    names.sort();
    if names.iter().any(|n| n == "steamuser") {
        return Some("steamuser".into());
    }
    if names.len() == 1 {
        return names.pop();
    }
    let me = std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .ok();
    me.filter(|m| names.contains(m))
        .or_else(|| names.into_iter().next())
}

/// Ludusavi's configuration `config` (its `config.yaml`, read as YAML) with
/// the plan's redirects added before the user's own and the left-out files
/// of `title` switched off.
pub fn configure(config: &str, title: &str, plan: &Plan) -> anyhow::Result<String> {
    use serde_yaml_ng::{Mapping, Value};
    let mut root: Value = if config.trim().is_empty() {
        Value::Mapping(Mapping::new())
    } else {
        serde_yaml_ng::from_str(config)?
    };
    let root_map = root
        .as_mapping_mut()
        .ok_or_else(|| anyhow::anyhow!("Ludusavi’s settings aren’t what Irori expects"))?;
    let mut redirects: Vec<Value> = plan
        .redirects
        .iter()
        .map(|r| {
            let mut m = Mapping::new();
            m.insert("kind".into(), "restore".into());
            m.insert("source".into(), r.source.clone().into());
            m.insert("target".into(), r.target.clone().into());
            Value::Mapping(m)
        })
        .collect();
    if let Some(Value::Sequence(own)) = root_map.get("redirects") {
        redirects.extend(own.iter().cloned());
    }
    root_map.insert("redirects".into(), Value::Sequence(redirects));

    let restore = root_map
        .entry("restore".into())
        .or_insert_with(|| Value::Mapping(Mapping::new()));
    if !restore.is_mapping() {
        *restore = Value::Mapping(Mapping::new());
    }
    #[expect(clippy::expect_used, reason = "a mapping")]
    let restore = restore.as_mapping_mut().expect("a mapping");
    let toggled = restore
        .entry("toggledPaths".into())
        .or_insert_with(|| Value::Mapping(Mapping::new()));
    if !toggled.is_mapping() {
        *toggled = Value::Mapping(Mapping::new());
    }
    #[expect(clippy::expect_used, reason = "a mapping")]
    let toggled = toggled.as_mapping_mut().expect("a mapping");
    let game = toggled
        .entry(title.into())
        .or_insert_with(|| Value::Mapping(Mapping::new()));
    if !game.is_mapping() {
        *game = Value::Mapping(Mapping::new());
    }
    #[expect(clippy::expect_used, reason = "a mapping")]
    let game = game.as_mapping_mut().expect("a mapping");
    for path in plan.toggled_off() {
        game.insert(path.into(), false.into());
    }
    Ok(serde_yaml_ng::to_string(&root)?)
}

/// The backup folder named in Ludusavi's configuration (`backup.path`).
pub fn backup_path(config: &str) -> Option<std::path::PathBuf> {
    let root: serde_yaml_ng::Value = serde_yaml_ng::from_str(config).ok()?;
    let path = root.get("backup")?.get("path")?.as_str()?.trim();
    (!path.is_empty()).then(|| irori_core::paths::expand_home(path))
}

#[cfg(test)]
#[path = "restore_tests.rs"]
mod tests;
