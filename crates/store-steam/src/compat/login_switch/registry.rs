//! Reading and editing Steam's `registry.vdf` (`AutoLoginUser`) on macOS and
//! Linux so the Steam client actually logs into the switched account on start.
//!
//! Steam reads `Registry -> HKCU -> Software -> Valve -> Steam -> AutoLoginUser`
//! from `registry.vdf` alongside `config/loginusers.vdf`. Like `config.vdf` and
//! `localconfig.vdf`, edits splice only the affected bytes into the existing
//! file, refuse unreadable files rather than guessing, keep a
//! `registry.vdf.irori-backup` copy before modifying an existing file, and
//! verify the saved file on read-back.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_runtime::vdf::{self, Vdf};

use super::super::mapping::{
    Node, Splice, Value, find, insert_before_close, leaf, object_block, parse_strict, quote,
};

/// Path to Steam's client registry section inside `registry.vdf`.
const REGISTRY_STEAM_PATH: [&str; 5] = ["Registry", "HKCU", "Software", "Valve", "Steam"];

/// Value key that selects which remembered account Steam logs into at startup.
const AUTO_LOGIN_USER_KEY: &str = "AutoLoginUser";

/// Resolve the `registry.vdf` path for `steam_dir` without inspecting `$HOME`.
///
/// Covers:
/// - macOS: `<home>/Library/Application Support/Steam/registry.vdf`
/// - Linux native: `<home>/.steam/registry.vdf` (from `.steam/steam`,
///   `.steam/debian-installation`, or `.local/share/Steam`)
/// - Flatpak: `<home>/.var/app/com.valvesoftware.Steam/.steam/registry.vdf`
/// - Snap: `<home>/snap/steam/common/.steam/registry.vdf`
/// - Custom and test layouts: `<steam_dir>/registry.vdf`
pub(crate) fn resolve_registry_vdf(steam_dir: &Path) -> Option<PathBuf> {
    if steam_dir.as_os_str().is_empty() {
        return None;
    }
    let candidates = derived_registry_candidates(steam_dir);
    if let Some(existing) = candidates.iter().find(|p| p.is_file()) {
        return Some(existing.clone());
    }
    if let Ok(canonical) = std::fs::canonicalize(steam_dir)
        && canonical != steam_dir
        && let Some(existing) = derived_registry_candidates(&canonical)
            .into_iter()
            .find(|p| p.is_file())
    {
        return Some(existing);
    }
    candidates.into_iter().next()
}

fn derived_registry_candidates(steam_dir: &Path) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    let mut push = |path: PathBuf| {
        if !candidates.contains(&path) {
            candidates.push(path);
        }
    };

    // Linux layouts whose immediate parent is `.steam` (`~/.steam/steam`,
    // `~/.steam/debian-installation`, Flatpak `.steam/steam`, Snap `.steam/steam`).
    if let Some(parent) = steam_dir.parent()
        && parent.file_name().is_some_and(|n| n == ".steam")
    {
        push(parent.join("registry.vdf"));
    }

    // Linux XDG layouts ending in `<root>/.local/share/Steam` (native, Flatpak, Snap).
    if steam_dir
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("steam"))
        && let Some(share) = steam_dir.parent()
        && share.file_name().is_some_and(|n| n == "share")
        && let Some(local) = share.parent()
        && local.file_name().is_some_and(|n| n == ".local")
        && let Some(root) = local.parent()
    {
        push(root.join(".steam").join("registry.vdf"));
    }

    // Flatpak Steam layouts (including newer `.../com.valvesoftware.Steam/data/Steam`).
    for ancestor in steam_dir.ancestors() {
        if ancestor
            .file_name()
            .is_some_and(|n| n == "com.valvesoftware.Steam")
        {
            push(ancestor.join(".steam").join("registry.vdf"));
            break;
        }
    }

    // Snap Steam layouts under `.../snap/steam/common/...`.
    for ancestor in steam_dir.ancestors() {
        if ancestor.file_name().is_some_and(|n| n == "common")
            && let Some(steam) = ancestor.parent()
            && steam.file_name().is_some_and(|n| n == "steam")
            && let Some(snap) = steam.parent()
            && snap.file_name().is_some_and(|n| n == "snap")
        {
            push(ancestor.join(".steam").join("registry.vdf"));
            break;
        }
    }

    // macOS (`~/Library/Application Support/Steam/registry.vdf`) and custom/test roots.
    push(steam_dir.join("registry.vdf"));
    candidates
}

/// Read `Registry -> HKCU -> Software -> Valve -> Steam -> AutoLoginUser` from
/// `registry.vdf` text.
pub(crate) fn registry_auto_login_user(text: &str) -> Option<String> {
    let doc = vdf::parse(text);
    let steam = REGISTRY_STEAM_PATH
        .iter()
        .try_fold(&doc, |node, key| node.get(key))?;
    let user = steam.get(AUTO_LOGIN_USER_KEY)?.as_str()?.trim();
    (!user.is_empty()).then(|| user.to_string())
}

/// Read `AutoLoginUser` from the `registry.vdf` corresponding to `steam_dir`. Blocking.
pub(crate) fn read_registry_auto_login_user(steam_dir: &Path) -> Option<String> {
    let path = resolve_registry_vdf(steam_dir)?;
    let text = std::fs::read_to_string(path).ok()?;
    registry_auto_login_user(&text)
}

fn validate_account_name(account_name: &str) -> Result<()> {
    if account_name.trim().is_empty() || account_name.chars().any(char::is_control) {
        bail!("“{account_name}” is not a valid Steam account name");
    }
    Ok(())
}

/// Rewrite `registry.vdf` text so `Registry -> HKCU -> Software -> Valve -> Steam -> AutoLoginUser`
/// is set to `account_name`, preserving all other keys, comments, and spacing.
pub(crate) fn set_registry_auto_login_user(text: &str, account_name: &str) -> Result<String> {
    validate_account_name(account_name)?;
    let root = parse_strict(text).context("Steam's registry.vdf could not be read")?;
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let edited = match plan(text, &root, account_name, nl)? {
        None => return Ok(text.to_string()),
        Some(splice) => splice.apply(text),
    };
    verify_registry_auto_login_user(text, &edited, account_name)?;
    Ok(edited)
}

fn plan(text: &str, root: &[Node], account_name: &str, nl: &str) -> Result<Option<Splice>> {
    let Some(registry) = find(root, REGISTRY_STEAM_PATH[0]) else {
        bail!("This is not Steam's registry.vdf file");
    };
    let mut parent = registry;
    let mut depth = 1;
    for key in &REGISTRY_STEAM_PATH[1..] {
        let Value::Obj { children, .. } = &parent.value else {
            bail!("Steam's registry.vdf has an unexpected layout");
        };
        match find(children, key) {
            Some(child) if matches!(child.value, Value::Obj { .. }) => {
                parent = child;
                depth += 1;
            }
            Some(_) => bail!("Steam's registry.vdf has an unexpected layout"),
            None => break,
        }
    }
    let Value::Obj {
        children, close, ..
    } = &parent.value
    else {
        bail!("Steam's registry.vdf has an unexpected layout");
    };
    let missing = &REGISTRY_STEAM_PATH[depth..];
    if !missing.is_empty() {
        let mut block = leaf(AUTO_LOGIN_USER_KEY, account_name, depth + missing.len(), nl);
        for (i, key) in missing.iter().enumerate().rev() {
            block = object_block(key, &block, depth + i, nl);
        }
        return Ok(Some(insert_before_close(text, *close, block, depth, nl)));
    }
    match find(children, AUTO_LOGIN_USER_KEY) {
        None => Ok(Some(insert_before_close(
            text,
            *close,
            leaf(AUTO_LOGIN_USER_KEY, account_name, depth, nl),
            depth,
            nl,
        ))),
        Some(Node {
            value:
                Value::Str {
                    start,
                    end,
                    text: current,
                },
            ..
        }) => Ok((current != account_name).then(|| Splice {
            start: *start,
            end: *end,
            with: quote(account_name),
        })),
        Some(_) => bail!("Steam's registry.vdf has an unexpected layout"),
    }
}

/// Build a minimal valid `registry.vdf` when none exists yet on disk.
pub(crate) fn create_registry_vdf(account_name: &str) -> Result<String> {
    validate_account_name(account_name)?;
    let nl = "\n";
    let mut block = leaf(
        AUTO_LOGIN_USER_KEY,
        account_name,
        REGISTRY_STEAM_PATH.len(),
        nl,
    );
    for (i, key) in REGISTRY_STEAM_PATH.iter().enumerate().rev() {
        block = object_block(key, &block, i, nl);
    }
    parse_strict(&block).context("The generated registry.vdf could not be read back")?;
    if registry_auto_login_user(&block).as_deref() != Some(account_name) {
        bail!("The generated registry.vdf doesn't hold the new AutoLoginUser");
    }
    Ok(block)
}

/// Update `AutoLoginUser` in the `registry.vdf` for `steam_dir`, keeping a
/// `registry.vdf.irori-backup` copy before changing an existing file and
/// verifying the written file on read-back. Returns `Ok(false)` when no change
/// was needed. Blocking.
pub(crate) fn write_registry_auto_login_user(steam_dir: &Path, account_name: &str) -> Result<bool> {
    validate_account_name(account_name)?;
    let Some(reg_file) = resolve_registry_vdf(steam_dir) else {
        return Ok(false);
    };
    let backup = reg_file.with_file_name("registry.vdf.irori-backup");
    match std::fs::read_to_string(&reg_file) {
        Ok(text) => {
            let edited = set_registry_auto_login_user(&text, account_name)?;
            if edited == text {
                return Ok(false);
            }
            irori_core_io::json_store::write_bytes(&backup, text.as_bytes())
                .with_context(|| format!("Couldn't keep a copy of {}", reg_file.display()))?;
            irori_core_io::json_store::write_bytes(&reg_file, edited.as_bytes())
                .with_context(|| format!("Couldn't save {}", reg_file.display()))?;
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let created = create_registry_vdf(account_name)?;
            irori_core_io::json_store::write_bytes(&reg_file, created.as_bytes())
                .with_context(|| format!("Couldn't save {}", reg_file.display()))?;
        }
        Err(e) => return Err(e).with_context(|| format!("Couldn't read {}", reg_file.display())),
    }

    let written = std::fs::read_to_string(&reg_file)
        .with_context(|| format!("Couldn't verify {}", reg_file.display()))?;
    parse_strict(&written).context("Steam's saved registry.vdf could not be read back")?;
    if registry_auto_login_user(&written).as_deref() != Some(account_name) {
        bail!("Steam's registry.vdf did not hold the switched account after saving");
    }
    Ok(true)
}

/// Confirm the edited `registry.vdf` parses strictly, carries `account_name`,
/// and left every other key and value in the file untouched.
fn verify_registry_auto_login_user(before: &str, after: &str, account_name: &str) -> Result<()> {
    parse_strict(after).context("The changed registry.vdf could not be read back")?;
    if registry_auto_login_user(after).as_deref() != Some(account_name) {
        bail!("Steam's registry.vdf doesn't hold the new AutoLoginUser");
    }
    let strip = |text: &str| {
        let mut doc = vdf::parse(text);
        if let Some(steam) = steam_entries_mut(&mut doc) {
            steam.retain(|(k, _)| !k.eq_ignore_ascii_case(AUTO_LOGIN_USER_KEY));
        }
        prune_empty_registry_path(&mut doc);
        doc
    };
    if strip(before) != strip(after) {
        bail!("Changing AutoLoginUser would have changed other Steam registry settings");
    }
    Ok(())
}

fn steam_entries_mut(doc: &mut Vdf) -> Option<&mut Vec<(String, Vdf)>> {
    let mut node = doc;
    for key in REGISTRY_STEAM_PATH {
        let Vdf::Obj(items) = node else {
            return None;
        };
        node = items
            .iter_mut()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v)?;
    }
    match node {
        Vdf::Obj(items) => Some(items),
        Vdf::Str(_) => None,
    }
}

fn prune_empty_registry_path(doc: &mut Vdf) {
    fn prune(node: &mut Vdf, path: &[&str]) {
        let (Some(key), Vdf::Obj(items)) = (path.first(), node) else {
            return;
        };
        if let Some(i) = items.iter().position(|(k, _)| k.eq_ignore_ascii_case(key)) {
            prune(&mut items[i].1, &path[1..]);
            if path.len() < REGISTRY_STEAM_PATH.len() && items[i].1 == Vdf::Obj(Vec::new()) {
                items.remove(i);
            }
        }
    }
    prune(doc, &REGISTRY_STEAM_PATH);
}
