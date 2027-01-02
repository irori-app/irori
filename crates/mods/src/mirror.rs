//! Same-volume mod mirror for cross-drive Windows installs.
//!
//! [`ModLibrary`](crate::ModLibrary) stores each game's mods under Irori's data
//! folder (`C:\Users\...\AppData\Local\irori\mods\...`). When a game is
//! installed on another drive (such as `D:\Games\...`), Windows cannot create
//! NTFS hard links across volumes (`ERROR_NOT_SAME_DEVICE`) and symbolic links
//! require administrator rights or Developer Mode, so [`deploy`](crate::deploy)
//! would otherwise copy every gigabyte of enabled mods on every launch.
//!
//! Mirroring enabled mod files once into `<game_parent>/.irori-mods/<runner>/<app>/`
//! lets subsequent launches hard-link instantly on the game's own volume while
//! keeping `<data>/mods` as the pristine source of truth.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use irori_core::{GameId, paths::sanitize};
use irori_core_io::{fs_guard, json_store};
use irori_settings_schema::AppSettings;
use serde::{Deserialize, Serialize};

use crate::deploy::Layer;
use crate::fsutil::{copy_whole, join_rel, modified_ns, walk_files};
use crate::library::WRITTEN_LAYER;
use crate::model::is_valid_id;

/// Hidden sibling directory next to game folders holding same-volume mod mirrors.
pub const MIRROR_DIR_NAME: &str = ".irori-mods";

const SYNC_INDEX_FILE: &str = "sync.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FileStamp {
    src_size: u64,
    src_modified_ns: Option<u64>,
    mirror_size: u64,
    mirror_modified_ns: Option<u64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SyncIndex {
    files: BTreeMap<String, FileStamp>,
}

/// Mirror root for `id` beside `game_dir`: `<game_dir_parent>/.irori-mods/<runner>/<app>`.
pub fn game_mirror_dir(game_dir: &Path, id: &GameId) -> Option<PathBuf> {
    let parent = game_dir.parent()?;
    if parent.as_os_str().is_empty() {
        return None;
    }
    Some(
        parent
            .join(MIRROR_DIR_NAME)
            .join(id.runner.id())
            .join(sanitize(&id.app_name)),
    )
}

/// Test whether hard links work between `src_dir` and `dst_dir` by creating and
/// immediately removing a zero-byte probe file. Works reliably across drive
/// letters, NTFS folder mounts, btrfs subvolumes, and filesystems without hard
/// link support (such as exFAT or FAT32).
pub fn supports_hard_link_between(src_dir: &Path, dst_dir: &Path) -> bool {
    if !src_dir.is_dir() || !dst_dir.is_dir() {
        return false;
    }
    let token = format!(".irori-hl-probe-{}", uuid::Uuid::new_v4().simple());
    let src_probe = src_dir.join(&token);
    let dst_probe = dst_dir.join(&token);
    if std::fs::File::create(&src_probe).is_err() {
        return false;
    }
    let ok = std::fs::hard_link(&src_probe, &dst_probe).is_ok();
    let _ = std::fs::remove_file(&dst_probe);
    let _ = std::fs::remove_file(&src_probe);
    ok
}

/// Synchronize enabled mod layers into `mirror_root`, copying only new, changed,
/// or in-place-mutated files and pruning stale mod folders. The `.written`
/// layer stays in [`ModLibrary`](crate::ModLibrary).
pub fn sync_layers(layers: &[Layer], mirror_root: &Path) -> Result<Vec<Layer>> {
    std::fs::create_dir_all(mirror_root)
        .with_context(|| format!("creating {}", mirror_root.display()))?;

    let active_ids: HashSet<&str> = layers
        .iter()
        .filter(|l| l.id != WRITTEN_LAYER && is_valid_id(&l.id))
        .map(|l| l.id.as_str())
        .collect();

    // Prune mirrors of mods that were disabled or removed.
    if let Ok(entries) = std::fs::read_dir(mirror_root) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if is_valid_id(&name) && !active_ids.contains(name.as_str()) {
                let path = entry.path();
                if path.is_dir() {
                    let _ = irori_core_io::fs_guard::remove_dir_all(&path);
                }
            }
        }
    }

    let mut out = Vec::with_capacity(layers.len());
    for layer in layers {
        if layer.id == WRITTEN_LAYER || !is_valid_id(&layer.id) {
            out.push(layer.clone());
            continue;
        }
        let mod_mirror = mirror_root.join(&layer.id);
        let files_dir = mod_mirror.join("files");
        sync_one_layer(&layer.dir, &files_dir, &mod_mirror.join(SYNC_INDEX_FILE))?;
        out.push(Layer {
            id: layer.id.clone(),
            dir: files_dir,
            excluded: layer.excluded.clone(),
        });
    }
    Ok(out)
}

fn sync_one_layer(src_dir: &Path, dst_dir: &Path, index_path: &Path) -> Result<()> {
    std::fs::create_dir_all(dst_dir).with_context(|| format!("creating {}", dst_dir.display()))?;
    let previous: SyncIndex = json_store::read(index_path)?.unwrap_or_default();
    let mut next = SyncIndex::default();

    let src_files = walk_files(src_dir)?;
    let expected_rels: HashSet<&str> = src_files.iter().map(|(rel, _)| rel.as_str()).collect();

    for (rel, _) in walk_files(dst_dir)? {
        if !expected_rels.contains(rel.as_str()) {
            let stale = join_rel(dst_dir, &rel);
            let _ = std::fs::remove_file(&stale);
        }
    }

    for (rel, _) in &src_files {
        let src_file = join_rel(src_dir, rel);
        let dst_file = join_rel(dst_dir, rel);
        let src_meta = std::fs::metadata(&src_file)
            .with_context(|| format!("reading {}", src_file.display()))?;
        let src_size = src_meta.len();
        let src_modified_ns = modified_ns(&src_meta);

        let up_to_date = previous.files.get(rel).is_some_and(|stamp| {
            stamp.src_size == src_size
                && stamp.src_modified_ns == src_modified_ns
                && std::fs::metadata(&dst_file).ok().is_some_and(|dst_meta| {
                    dst_meta.is_file()
                        && dst_meta.len() == stamp.mirror_size
                        && modified_ns(&dst_meta) == stamp.mirror_modified_ns
                })
        });

        let (mirror_size, mirror_modified_ns) = if up_to_date {
            let prev = &previous.files[rel];
            (prev.mirror_size, prev.mirror_modified_ns)
        } else {
            copy_whole(&src_file, &dst_file)?;
            let dst_meta = std::fs::metadata(&dst_file)
                .with_context(|| format!("reading {}", dst_file.display()))?;
            (dst_meta.len(), modified_ns(&dst_meta))
        };

        next.files.insert(
            rel.clone(),
            FileStamp {
                src_size,
                src_modified_ns,
                mirror_size,
                mirror_modified_ns,
            },
        );
    }

    json_store::write(index_path, &next)?;
    Ok(())
}

/// If `lib_root` cannot hard-link directly into `game_dir`, prepare a
/// same-volume mirror beside `game_dir` and return `(mirror_root, mirrored_layers)`.
/// Returns `Ok(None)` when direct hard links already work or when the game's
/// filesystem does not support hard links (e.g. exFAT).
pub fn prepare_same_volume_layers(
    lib_root: &Path,
    game_dir: &Path,
    id: &GameId,
    layers: &[Layer],
) -> Result<Option<(PathBuf, Vec<Layer>)>> {
    if supports_hard_link_between(lib_root, game_dir) {
        return Ok(None);
    }
    let Some(mirror_root) = game_mirror_dir(game_dir, id) else {
        return Ok(None);
    };
    if let Err(e) = std::fs::create_dir_all(&mirror_root) {
        tracing::debug!(
            "cannot create same-volume mod mirror {}: {e}",
            mirror_root.display()
        );
        return Ok(None);
    }
    if !supports_hard_link_between(&mirror_root, game_dir) {
        prune_empty_mirror_ancestors(&mirror_root);
        return Ok(None);
    }
    let mirrored = sync_layers(layers, &mirror_root)?;
    Ok(Some((mirror_root, mirrored)))
}

/// Remove a single mod's mirror subfolder, pruning empty ancestors when no mods remain.
pub fn remove_mod_mirror(game_dir: &Path, id: &GameId, mod_id: &str, app: &AppSettings) {
    if !is_valid_id(mod_id) {
        return;
    }
    let Some(mirror_root) = game_mirror_dir(game_dir, id) else {
        return;
    };
    let target = mirror_root.join(mod_id);
    if !target.exists() {
        return;
    }
    if fs_guard::ensure_deletable(&target, app).is_ok() {
        let _ = irori_core_io::fs_guard::remove_dir_all(&target);
    }
    prune_empty_mirror_ancestors(&mirror_root);
}

/// Remove the entire same-volume mirror for `id` beside `game_dir`.
pub fn remove_game_mirror(game_dir: &Path, id: &GameId, app: &AppSettings) -> Result<()> {
    let Some(mirror_root) = game_mirror_dir(game_dir, id) else {
        return Ok(());
    };
    if !mirror_root.exists() {
        return Ok(());
    }
    fs_guard::ensure_deletable(&mirror_root, app)?;
    irori_core_io::fs_guard::remove_dir_all(&mirror_root)
        .with_context(|| format!("removing {}", mirror_root.display()))?;
    prune_empty_mirror_ancestors(&mirror_root);
    Ok(())
}

fn prune_empty_mirror_ancestors(mirror_root: &Path) {
    // Only ever remove empty `<app>`, `<runner>`, and `.irori-mods` folders.
    let _ = std::fs::remove_dir(mirror_root);
    if let Some(runner_dir) = mirror_root.parent() {
        let _ = std::fs::remove_dir(runner_dir);
        if let Some(container) = runner_dir.parent()
            && container.file_name().and_then(|n| n.to_str()) == Some(MIRROR_DIR_NAME)
        {
            let _ = std::fs::remove_dir(container);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deploy::{LinkKind, deploy_links_using, undeploy};
    use irori_core::Runner;

    #[test]
    fn mirror_sync_is_incremental_and_heals_in_place_edits() {
        let tmp = tempfile::tempdir().unwrap();
        let src_a = tmp.path().join("lib/mod-a/files");
        let src_b = tmp.path().join("lib/mod-b/files");
        let written = tmp.path().join("lib/.written");
        let mirror = tmp.path().join("games/.irori-mods/gog/game-1");
        let game = tmp.path().join("games/Game One");
        let manifest = tmp.path().join("lib/deployment.json");
        std::fs::create_dir_all(&src_a).unwrap();
        std::fs::create_dir_all(&src_b).unwrap();
        std::fs::create_dir_all(&written).unwrap();
        std::fs::create_dir_all(&game).unwrap();

        std::fs::write(src_a.join("config.ini"), b"original=1").unwrap();
        std::fs::write(src_b.join("extra.pak"), b"pak").unwrap();

        let layers = vec![
            Layer {
                id: "mod-a".into(),
                dir: src_a.clone(),
                excluded: HashSet::new(),
            },
            Layer {
                id: "mod-b".into(),
                dir: src_b.clone(),
                excluded: HashSet::new(),
            },
            Layer {
                id: WRITTEN_LAYER.into(),
                dir: written.clone(),
                excluded: HashSet::new(),
            },
        ];

        let mirrored = sync_layers(&layers, &mirror).unwrap();
        assert_eq!(mirrored.len(), 3);
        assert_eq!(mirrored[0].dir, mirror.join("mod-a/files"));
        assert_eq!(mirrored[2].dir, written);

        // Deploy strictly via Hard links from the mirror.
        let deployed = deploy_links_using(&game, &mirrored, &manifest, &[LinkKind::Hard]).unwrap();
        assert_eq!(deployed.files.len(), 2);
        assert!(deployed.files.iter().all(|f| f.how == Some(LinkKind::Hard)));

        // Simulate the game mutating a hard-linked mod file in place.
        std::fs::write(game.join("config.ini"), b"mutated_by_game=2").unwrap();

        // Undeploy captures the in-place edit into `.written` while the pristine
        // ModLibrary source stays completely untouched.
        let report = undeploy(&manifest, &written, &AppSettings::default()).unwrap();
        assert_eq!(report.kept, 1);
        assert_eq!(
            std::fs::read(written.join("config.ini")).unwrap(),
            b"mutated_by_game=2"
        );
        assert_eq!(
            std::fs::read(src_a.join("config.ini")).unwrap(),
            b"original=1"
        );

        // Next sync heals the mutated mirror file from the pristine ModLibrary
        // and prunes disabled `mod-b`.
        let next_layers = vec![
            Layer {
                id: "mod-a".into(),
                dir: src_a.clone(),
                excluded: HashSet::new(),
            },
            Layer {
                id: WRITTEN_LAYER.into(),
                dir: written.clone(),
                excluded: HashSet::new(),
            },
        ];
        sync_layers(&next_layers, &mirror).unwrap();
        assert_eq!(
            std::fs::read(mirror.join("mod-a/files/config.ini")).unwrap(),
            b"original=1"
        );
        assert!(!mirror.join("mod-b").exists());
    }

    #[test]
    fn remove_game_mirror_prunes_empty_ancestors() {
        let tmp = tempfile::tempdir().unwrap();
        let game = tmp.path().join("library/MyGame");
        std::fs::create_dir_all(&game).unwrap();
        let id = GameId::new(Runner::Gog, "12345");
        let mirror = game_mirror_dir(&game, &id).unwrap();
        std::fs::create_dir_all(mirror.join("mod-a/files")).unwrap();
        std::fs::write(mirror.join("mod-a/files/a.txt"), b"x").unwrap();

        remove_game_mirror(&game, &id, &AppSettings::default()).unwrap();
        assert!(!mirror.exists());
        assert!(!tmp.path().join("library").join(MIRROR_DIR_NAME).exists());
    }
}
