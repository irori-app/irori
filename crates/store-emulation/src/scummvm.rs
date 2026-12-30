//! ScummVM target metadata, folder detection helpers, name/tag parsing, and
//! idempotent upsert helpers for [`crate::EmulationStore`].

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use irori_core::{GameId, Runner};
use serde::{Deserialize, Serialize};
use sha1::{Digest as _, Sha1};

use crate::names::RomName;
use crate::scan::RomEntry;

/// ScummVM-specific launch and metadata fields stored on a [`RomEntry`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScummvmMeta {
    /// Section name from `scummvm.ini` (e.g. `bladerunner-final-win`) or bare
    /// game id from Lutris.
    pub target: String,
    /// `true` when `target` comes from a `scummvm.ini` section (launches as
    /// `scummvm [opts] <target>`). `false` for a Lutris `game_id` (launches as
    /// `scummvm [opts] --path=<dir> <target>`).
    #[serde(default)]
    pub from_config: bool,
    /// ScummVM `gameid` field from `scummvm.ini` (or Lutris), kept for
    /// metadata matching.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_id: Option<String>,
    /// ScummVM `engineid` field from `scummvm.ini`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine_id: Option<String>,
    /// Path to the `scummvm.ini` (or macOS `ScummVM Preferences`) file that
    /// defined this target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config_path: Option<PathBuf>,
}

/// Input item for [`crate::EmulationStore::upsert_scummvm_entries`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScummvmUpsertItem {
    pub title: String,
    pub tags: Vec<String>,
    pub stem: String,
    pub path: PathBuf,
    pub meta: ScummvmMeta,
}

/// Summary returned by [`crate::EmulationStore::upsert_scummvm_entries`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScummvmUpsertReport {
    pub imported: usize,
    pub updated: usize,
    pub unchanged: usize,
    pub ids: Vec<GameId>,
}

/// Deterministic `app_name` for a ScummVM target entry. Keyed by `target`
/// rather than `path` so multiple targets sharing one data folder coexist and
/// re-imports update paths in place without duplicating games.
pub fn target_app_name(target: &str) -> String {
    let mut h = Sha1::new();
    h.update(b"scummvm:target");
    h.update([0]);
    h.update(target.trim().as_bytes());
    hex::encode(&h.finalize()[..8])
}

/// Whether `folder` directly contains at least one non-hidden regular file.
///
/// Used to distinguish a real ScummVM game folder from a grouping parent folder
/// such as `Indiana Jones (Multi-Platform)/` that only holds version
/// subfolders.
pub fn has_regular_file(folder: &Path) -> bool {
    let Ok(read) = std::fs::read_dir(folder) else {
        return false;
    };
    for entry in read.flatten() {
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_file() || (ft.is_symlink() && entry.metadata().is_ok_and(|m| m.is_file())) {
            return true;
        }
    }
    false
}

/// Parse a ScummVM folder name or `scummvm.ini` `description` into a clean
/// title and platform/language/edition tags.
///
/// Examples:
/// - `"Codename: Iceman (DOS/English)"` -> title `"Codename: Iceman"`, tags `["DOS", "English"]`
/// - `"Indiana Jones and the Fate of Atlantis (DOS CD)"` -> title `"Indiana Jones and the Fate of Atlantis"`, tags `["DOS CD"]`
pub fn parse_name(raw: &str) -> RomName {
    let trimmed = raw.trim();
    let mut base = trimmed;
    let mut groups: Vec<&str> = Vec::new();
    while let Some(without_close) = base.strip_suffix(')') {
        let Some(open) = without_close.rfind('(') else {
            break;
        };
        let inside = without_close.get(open + 1..).unwrap_or_default().trim();
        let before = without_close.get(..open).unwrap_or_default().trim_end();
        if before.is_empty() {
            break;
        }
        if !inside.is_empty() {
            groups.push(inside);
        }
        base = before;
    }
    groups.reverse();

    let mut seen: HashSet<String> = HashSet::new();
    let mut tags: Vec<String> = Vec::new();
    for group in groups {
        for part in group.split(['/', ',']) {
            let token = part.trim();
            if token.is_empty() {
                continue;
            }
            if seen.insert(token.to_ascii_lowercase()) {
                tags.push(token.to_string());
            }
        }
    }

    let parsed = crate::names::parse(base);
    let title = if parsed.title.is_empty() {
        trimmed.to_string()
    } else {
        parsed.title
    };
    for extra in parsed.tags {
        if seen.insert(extra.to_ascii_lowercase()) {
            tags.push(extra);
        }
    }
    let group = title.to_lowercase();
    RomName {
        title,
        tags,
        disc: None,
        group,
    }
}

/// Build [`irori_engines::GameFile`] for `entry`, attaching non-eXo ScummVM
/// target metadata when present.
pub(crate) fn game_file(
    path: PathBuf,
    system: String,
    entry: &RomEntry,
) -> irori_engines::GameFile {
    let scummvm = if entry.exo.is_none() {
        entry
            .scummvm
            .as_ref()
            .map(|m| irori_engines::ScummvmLaunch {
                target: m.target.clone(),
                use_config_target: m.from_config,
                config_path: m.config_path.clone(),
            })
    } else {
        None
    };
    irori_engines::GameFile {
        path,
        system,
        scummvm,
    }
}

/// Upsert ScummVM target entries into `added` (and clear any `removed` markers
/// for their paths) in place.
pub(crate) fn apply_upserts(
    added: &mut Vec<RomEntry>,
    removed: &mut std::collections::BTreeSet<PathBuf>,
    items: Vec<ScummvmUpsertItem>,
) -> ScummvmUpsertReport {
    let mut report = ScummvmUpsertReport::default();
    let mut by_target: HashMap<String, usize> = added
        .iter()
        .enumerate()
        .filter_map(|(ix, e)| e.scummvm.as_ref().map(|m| (m.target.clone(), ix)))
        .collect();

    for item in items {
        let target = item.meta.target.trim().to_string();
        if target.is_empty() {
            continue;
        }
        let mut meta = item.meta;
        meta.target.clone_from(&target);
        removed.remove(&item.path);

        let root = item
            .path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default();
        let stem = if item.stem.trim().is_empty() {
            item.title.clone()
        } else {
            item.stem
        };

        if let Some(&ix) = by_target.get(&target) {
            if let Some(existing) = added.get_mut(ix) {
                let changed = existing.path != item.path
                    || existing.title != item.title
                    || existing.tags != item.tags
                    || existing.stem != stem
                    || existing.scummvm.as_ref() != Some(&meta);
                if changed {
                    existing.path = item.path;
                    existing.title = item.title;
                    existing.tags = item.tags;
                    existing.stem = stem;
                    existing.root = root;
                    existing.scummvm = Some(meta);
                    report.updated += 1;
                } else {
                    report.unchanged += 1;
                }
                report
                    .ids
                    .push(GameId::new(Runner::Emulation, existing.app_name.as_str()));
            }
            continue;
        }

        let app_name = target_app_name(&target);
        let id = GameId::new(Runner::Emulation, app_name.as_str());
        let ix = added.len();
        added.push(RomEntry {
            app_name,
            system: "scummvm".into(),
            title: item.title,
            tags: item.tags,
            path: item.path,
            discs: Vec::new(),
            size: 0,
            stem,
            root,
            exo: None,
            romm: None,
            scummvm: Some(meta),
        });
        by_target.insert(target, ix);
        report.imported += 1;
        report.ids.push(id);
    }

    report
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use irori_core::{EventBus, Store as _};
    use irori_settings_schema::AppSettings;

    use super::*;
    use crate::EmulationStore;

    #[test]
    fn parses_scummvm_descriptions_and_folder_names_into_title_and_tags() {
        let iceman = parse_name("Codename: Iceman (DOS/English)");
        assert_eq!(iceman.title, "Codename: Iceman");
        assert_eq!(iceman.tags, ["DOS", "English"]);

        let indy = parse_name("Indiana Jones and the Fate of Atlantis (CD/DOS/English)");
        assert_eq!(indy.title, "Indiana Jones and the Fate of Atlantis");
        assert_eq!(indy.tags, ["CD", "DOS", "English"]);

        let plain = parse_name("Monkey Island");
        assert_eq!(plain.title, "Monkey Island");
        assert!(plain.tags.is_empty());

        let folder = parse_name("Indiana Jones and the Fate of Atlantis (DOS CD)");
        assert_eq!(folder.title, "Indiana Jones and the Fate of Atlantis");
        assert_eq!(folder.tags, ["DOS CD"]);
    }

    #[tokio::test]
    async fn upserts_shared_path_targets_updates_in_place_and_shadows_scanned_duplicates() {
        let dir = tempfile::tempdir().unwrap();
        let shared_dir = dir.path().join("roms/scummvm/Blade Runner");
        std::fs::create_dir_all(&shared_dir).unwrap();
        std::fs::write(shared_dir.join("STARTUP.MIX"), b"data").unwrap();

        let roms_root = dir.path().join("roms");
        let settings = Arc::new(move || {
            Arc::new(AppSettings {
                rom_folders: vec![roms_root.display().to_string()],
                ..Default::default()
            })
        });
        let store = EmulationStore::with_dirs(
            EventBus::new(),
            settings,
            dir.path().join("config"),
            dir.path().join("cache"),
        );
        store.refresh(true).await.unwrap();
        assert_eq!(store.games().len(), 1);
        assert!(
            store.games()[0]
                .install
                .as_ref()
                .unwrap()
                .scummvm_target
                .is_none()
        );

        let first = store
            .upsert_scummvm_entries(vec![
                ScummvmUpsertItem {
                    title: "Blade Runner".into(),
                    tags: vec!["Windows".into(), "English".into()],
                    stem: "Blade Runner (Windows/English)".into(),
                    path: shared_dir.clone(),
                    meta: ScummvmMeta {
                        target: "bladerunner-win".into(),
                        from_config: true,
                        game_id: Some("bladerunner".into()),
                        engine_id: Some("bladerunner".into()),
                        config_path: Some(dir.path().join("scummvm.ini")),
                    },
                },
                ScummvmUpsertItem {
                    title: "Blade Runner with restored content".into(),
                    tags: vec!["Windows".into(), "English".into()],
                    stem: "Blade Runner with restored content (Windows/English)".into(),
                    path: shared_dir.clone(),
                    meta: ScummvmMeta {
                        target: "bladerunner-final-win".into(),
                        from_config: true,
                        game_id: Some("bladerunner-final".into()),
                        engine_id: Some("bladerunner".into()),
                        config_path: Some(dir.path().join("scummvm.ini")),
                    },
                },
            ])
            .await
            .unwrap();
        assert_eq!(first.imported, 2);
        assert_eq!(first.updated, 0);
        // The scanned folder entry on `shared_dir` is shadowed; only the two
        // imported targets appear.
        let games = store.games();
        assert_eq!(games.len(), 2);
        let mut targets: Vec<Option<String>> = games
            .iter()
            .map(|g| g.install.as_ref().and_then(|i| i.scummvm_target.clone()))
            .collect();
        targets.sort();
        assert_eq!(
            targets,
            vec![
                Some("bladerunner-final-win".into()),
                Some("bladerunner-win".into()),
            ]
        );

        // Re-importing with a moved path updates in place without duplicating.
        let moved_dir = dir.path().join("moved/Blade Runner");
        std::fs::create_dir_all(&moved_dir).unwrap();
        let second = store
            .upsert_scummvm_entries(vec![
                ScummvmUpsertItem {
                    title: "Blade Runner".into(),
                    tags: vec!["Windows".into(), "English".into()],
                    stem: "Blade Runner (Windows/English)".into(),
                    path: moved_dir.clone(),
                    meta: ScummvmMeta {
                        target: "bladerunner-win".into(),
                        from_config: true,
                        game_id: Some("bladerunner".into()),
                        engine_id: Some("bladerunner".into()),
                        config_path: Some(dir.path().join("scummvm.ini")),
                    },
                },
                ScummvmUpsertItem {
                    title: "Blade Runner with restored content".into(),
                    tags: vec!["Windows".into(), "English".into()],
                    stem: "Blade Runner with restored content (Windows/English)".into(),
                    path: shared_dir.clone(),
                    meta: ScummvmMeta {
                        target: "bladerunner-final-win".into(),
                        from_config: true,
                        game_id: Some("bladerunner-final".into()),
                        engine_id: Some("bladerunner".into()),
                        config_path: Some(dir.path().join("scummvm.ini")),
                    },
                },
            ])
            .await
            .unwrap();
        assert_eq!(second.imported, 0);
        assert_eq!(second.updated, 1);
        assert_eq!(second.unchanged, 1);
        assert_eq!(store.games().len(), 2);
        assert_eq!(
            store.scummvm_targets().get("bladerunner-win"),
            Some(&moved_dir)
        );
    }
}
