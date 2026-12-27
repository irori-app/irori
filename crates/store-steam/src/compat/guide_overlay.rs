//! Steam client Guide/Home button focus (`Controller_CheckGuideButton`) and
//! global Steam In-Game Overlay (`system/EnableGameOverlay`) toggles stored in
//! every account's `userdata/<account>/config/localconfig.vdf`.
//!
//! Follows the same safety guarantees as [`super::launch_options`]: strict VDF
//! parsing, minimal byte-splicing, read-back verification ensuring no sibling
//! settings changed, atomic writes with `localconfig.vdf.irori-backup`, and
//! writing only while Steam is closed.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_runtime::vdf::{self, Vdf};

use super::mapping::{
    Node, Splice, Value, find, insert_before_close, leaf, object_block, parse_strict, quote,
};

const ROOT_KEY: &str = "UserLocalConfigStore";
const GUIDE_KEY: &str = "Controller_CheckGuideButton";
const SYSTEM_KEY: &str = "system";
const OVERLAY_KEY: &str = "EnableGameOverlay";

/// Parsed Guide button focus and global Steam Overlay preferences from one
/// `localconfig.vdf` file. Missing keys default to `true` (Steam's defaults).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct GuideOverlayFilePrefs {
    pub guide_focuses_steam: bool,
    pub game_overlay_enabled: bool,
}

impl GuideOverlayFilePrefs {
    /// True only when both Steam's Guide button focus and in-game overlay are
    /// explicitly disabled (`"0"`).
    pub(crate) fn is_disabled(self) -> bool {
        !self.guide_focuses_steam && !self.game_overlay_enabled
    }
}

/// Read Guide focus and global Steam Overlay flags from `localconfig.vdf`.
pub(crate) fn read_prefs(text: &str) -> GuideOverlayFilePrefs {
    let doc = vdf::parse(text);
    let Some(root) = doc.get(ROOT_KEY) else {
        return GuideOverlayFilePrefs {
            guide_focuses_steam: true,
            game_overlay_enabled: true,
        };
    };
    let guide_focuses_steam = root
        .get(GUIDE_KEY)
        .and_then(Vdf::as_str)
        .map(|s| s.trim() != "0")
        .unwrap_or(true);
    let game_overlay_enabled = root
        .get(SYSTEM_KEY)
        .and_then(|sys| sys.get(OVERLAY_KEY))
        .and_then(Vdf::as_str)
        .map(|s| s.trim() != "0")
        .unwrap_or(true);
    GuideOverlayFilePrefs {
        guide_focuses_steam,
        game_overlay_enabled,
    }
}

/// Return `text` with both `Controller_CheckGuideButton` and
/// `system/EnableGameOverlay` set to `"0"` when `disabled`, or `"1"` when
/// re-enabled. Every unrelated key, comment, and formatting stays intact.
pub(crate) fn set_disabled(text: &str, disabled: bool) -> Result<String> {
    let target = if disabled { "0" } else { "1" };
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let step1 = apply_root_key(text, GUIDE_KEY, target, nl)?;
    let step2 = apply_system_key(&step1, OVERLAY_KEY, target, nl)?;
    verify(text, &step2, disabled)?;
    Ok(step2)
}

/// All numeric Steam account `userdata/<account>/config/localconfig.vdf` files
/// under `steam_dir`, sorted deterministically.
pub(crate) fn all_localconfig_files(steam_dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(steam_dir.join("userdata")) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let s = name.to_str()?;
            if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let file = entry.path().join("config").join("localconfig.vdf");
            file.is_file().then_some(file)
        })
        .collect();
    files.sort();
    files
}

fn apply_root_key(text: &str, key: &str, value: &str, nl: &str) -> Result<String> {
    let root = parse_strict(text).context("Steam's account settings file could not be read")?;
    let Some(store) = find(&root, ROOT_KEY) else {
        bail!("This is not Steam's account settings file");
    };
    let Value::Obj {
        children, close, ..
    } = &store.value
    else {
        bail!("Steam's account settings file has an unexpected layout");
    };
    let splice = plan_leaf(text, children, *close, 1, key, value, nl)?;
    Ok(match splice {
        Some(s) => s.apply(text),
        None => text.to_string(),
    })
}

fn apply_system_key(text: &str, key: &str, value: &str, nl: &str) -> Result<String> {
    let root = parse_strict(text).context("Steam's account settings file could not be read")?;
    let Some(store) = find(&root, ROOT_KEY) else {
        bail!("This is not Steam's account settings file");
    };
    let Value::Obj {
        children, close, ..
    } = &store.value
    else {
        bail!("Steam's account settings file has an unexpected layout");
    };
    let splice = match find(children, SYSTEM_KEY) {
        Some(Node {
            value:
                Value::Obj {
                    children: sys_children,
                    close: sys_close,
                    ..
                },
            ..
        }) => plan_leaf(text, sys_children, *sys_close, 2, key, value, nl)?,
        Some(_) => bail!("Steam's account settings file has an unexpected layout"),
        None => {
            let inner = leaf(key, value, 2, nl);
            let block = object_block(SYSTEM_KEY, &inner, 1, nl);
            Some(insert_before_close(text, *close, block, 1, nl))
        }
    };
    Ok(match splice {
        Some(s) => s.apply(text),
        None => text.to_string(),
    })
}

fn plan_leaf(
    text: &str,
    children: &[Node],
    close: usize,
    depth: usize,
    key: &str,
    value: &str,
    nl: &str,
) -> Result<Option<Splice>> {
    match find(children, key) {
        None => Ok(Some(insert_before_close(
            text,
            close,
            leaf(key, value, depth, nl),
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
        }) => Ok((current != value).then(|| Splice {
            start: *start,
            end: *end,
            with: quote(value),
        })),
        Some(_) => bail!("Steam's account settings file has an unexpected layout"),
    }
}

fn verify(before: &str, after: &str, disabled: bool) -> Result<()> {
    parse_strict(after).context("The changed settings file could not be read back")?;
    let prefs = read_prefs(after);
    if prefs.guide_focuses_steam == disabled || prefs.game_overlay_enabled == disabled {
        bail!("The changed settings file doesn't hold the new Steam Guide/overlay setting");
    }
    let strip = |src: &str| {
        let mut doc = vdf::parse(src);
        strip_managed_keys(&mut doc);
        doc
    };
    if strip(before) != strip(after) {
        bail!("Changing the Steam Guide/overlay setting would have changed other Steam settings");
    }
    Ok(())
}

fn strip_managed_keys(doc: &mut Vdf) {
    let Vdf::Obj(root_items) = doc else { return };
    let Some((_, Vdf::Obj(store_items))) = root_items
        .iter_mut()
        .find(|(k, _)| k.eq_ignore_ascii_case(ROOT_KEY))
    else {
        return;
    };
    store_items.retain(|(k, _)| !k.eq_ignore_ascii_case(GUIDE_KEY));
    if let Some(sys_ix) = store_items
        .iter()
        .position(|(k, _)| k.eq_ignore_ascii_case(SYSTEM_KEY))
    {
        if let Some((_, Vdf::Obj(sys_items))) = store_items.get_mut(sys_ix) {
            sys_items.retain(|(k, _)| !k.eq_ignore_ascii_case(OVERLAY_KEY));
        }
        if store_items
            .get(sys_ix)
            .is_some_and(|(_, v)| *v == Vdf::Obj(Vec::new()))
        {
            store_items.remove(sys_ix);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\"UserLocalConfigStore\"\n{\n\t\"system\"\n\t{\n\t\t\"OverlayLogCleanupDone\"\t\t\"1\"\n\t}\n\t\"friends\"\n\t{\n\t\t\"PersonaName\"\t\t\"ana\"\n\t}\n}\n";

    #[test]
    fn defaults_to_enabled_when_keys_are_absent() {
        let prefs = read_prefs(SAMPLE);
        assert!(prefs.guide_focuses_steam);
        assert!(prefs.game_overlay_enabled);
        assert!(!prefs.is_disabled());
    }

    #[test]
    fn disables_and_reenables_both_keys_without_touching_neighbors() {
        let off = set_disabled(SAMPLE, true).unwrap();
        let off_prefs = read_prefs(&off);
        assert!(!off_prefs.guide_focuses_steam);
        assert!(!off_prefs.game_overlay_enabled);
        assert!(off_prefs.is_disabled());
        assert!(off.contains("\"OverlayLogCleanupDone\"\t\t\"1\""));
        assert!(off.contains("\"PersonaName\"\t\t\"ana\""));

        // Re-running with the same target is a no-op.
        assert_eq!(set_disabled(&off, true).unwrap(), off);

        let on = set_disabled(&off, false).unwrap();
        let on_prefs = read_prefs(&on);
        assert!(on_prefs.guide_focuses_steam);
        assert!(on_prefs.game_overlay_enabled);
        assert!(!on_prefs.is_disabled());
    }

    #[test]
    fn creates_system_section_when_missing_and_preserves_crlf() {
        let bare = "\"UserLocalConfigStore\"\r\n{\r\n\t\"friends\"\r\n\t{\r\n\t\t\"PersonaName\"\t\t\"ana\"\r\n\t}\r\n}\r\n";
        let edited = set_disabled(bare, true).unwrap();
        assert!(read_prefs(&edited).is_disabled());
        assert!(edited.contains("\r\n"));
        assert!(!edited.replace("\r\n", "").contains('\n'));
    }

    #[test]
    fn rejects_invalid_or_unrelated_vdf() {
        assert!(set_disabled("\"Other\" { }", true).is_err());
        assert!(set_disabled("\"UserLocalConfigStore\" {", true).is_err());
    }

    #[test]
    fn discovers_only_numeric_account_localconfigs() {
        let dir = tempfile::tempdir().unwrap();
        for acct in ["105158178", "751045274", "anonymous"] {
            let cfg = dir.path().join("userdata").join(acct).join("config");
            std::fs::create_dir_all(&cfg).unwrap();
            std::fs::write(cfg.join("localconfig.vdf"), SAMPLE).unwrap();
        }
        let files = all_localconfig_files(dir.path());
        assert_eq!(files.len(), 2);
        assert!(files[0].to_string_lossy().contains("105158178"));
        assert!(files[1].to_string_lossy().contains("751045274"));
    }
}
