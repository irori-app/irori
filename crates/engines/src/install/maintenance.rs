//! Managed version retention, 1-click rollback, and user-adopted external
//! portable folder adoption & in-place updates.

use std::collections::BTreeSet;
use std::path::PathBuf;

use anyhow::{Context as _, Result, bail, ensure};
use irori_core::util;
use irori_settings_schema::{AppSettings, OpContext};

use super::{InstallLock, download, download_file};
use crate::discovery::locate_program;
use crate::host::Os;
use crate::manifest::{EngineManifest, is_safe_relative_path};
use crate::portable::inplace::{InPlaceUpdateReport, ensure_safe_portable_root, update_in_place};
use crate::releases::{self, Release};
use crate::state::{self, ExternalPortableInstall};

/// Record an existing portable emulator folder for 1-click in-place updates
/// (preserving BIOS, saves, configs, and portable folders). Blocking.
pub fn adopt_external_portable(
    engine: &str,
    dir: PathBuf,
    program: PathBuf,
    version: Option<String>,
    extra_preserve: Vec<String>,
    app: &AppSettings,
) -> Result<ExternalPortableInstall> {
    ensure_safe_portable_root(&dir, app)?;
    let is_macos_app_bundle = cfg!(target_os = "macos")
        && program.is_dir()
        && program
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("app"));
    ensure!(
        program.is_file() || is_macos_app_bundle,
        "{} is not a program file",
        program.display()
    );
    let canon_dir = std::fs::canonicalize(&dir)?;
    let canon_prog = std::fs::canonicalize(&program)?;
    ensure!(
        canon_prog.starts_with(&canon_dir),
        "The selected program must live inside the portable folder {}",
        dir.display()
    );
    let clean_extra: Vec<String> = extra_preserve
        .into_iter()
        .map(|s| s.trim().replace('\\', "/"))
        .collect();
    ensure!(
        clean_extra.iter().all(|s| is_safe_relative_path(s)),
        "Paths to preserve must be relative to the portable emulator folder"
    );
    let record = ExternalPortableInstall {
        dir,
        program,
        version: version.filter(|v| !v.trim().is_empty()),
        updated_at: util::now_rfc3339(),
        extra_preserve: clean_extra,
    };
    let id = engine.to_string();
    let rec_clone = record.clone();
    state::update(|s| {
        s.external_portables.insert(id.clone(), rec_clone);
        s.preferred.insert(id, "external-portable".to_string());
    })?;
    Ok(record)
}

/// Stop tracking an external portable folder (leaves all user files untouched).
pub fn detach_external_portable(engine: &str) -> Result<()> {
    let id = engine.to_string();
    state::update(|s| {
        s.external_portables.remove(&id);
        if s.preferred.get(&id).map(String::as_str) == Some("external-portable") {
            s.preferred.remove(&id);
        }
    })
}

/// Download `release`, unpack into staging, and update `external.dir` in-place
/// while strictly preserving BIOS, saves, configs, and portable folders.
pub async fn install_external_portable(
    manifest: &EngineManifest,
    release: &Release,
    external: &ExternalPortableInstall,
    app: &AppSettings,
    ctx: &OpContext,
) -> Result<Option<(ExternalPortableInstall, InPlaceUpdateReport)>> {
    ensure_safe_portable_root(&external.dir, app)?;
    (ctx.step)("Downloading");
    let Some(file) = download(manifest, release, ctx).await? else {
        return Ok(None);
    };
    let mut extras = Vec::with_capacity(release.extras.len());
    for extra in &release.extras {
        let Some(path) = download_file(manifest, release, extra, ctx).await? else {
            return Ok(None);
        };
        extras.push((path, extra.file_name.clone()));
    }

    (ctx.step)("Unpacking");
    let _lock = InstallLock::acquire(external.dir.clone()).await?;
    let staging = crate::dirs::cache().join("staging").join(format!(
        "{}.{}",
        manifest.id,
        uuid::Uuid::new_v4()
    ));

    let kind = crate::archive::classify(&release.file_name);
    let unpacked = if kind == crate::archive::Kind::Dmg {
        let scratch = crate::dirs::cache().join("mount").join(&manifest.id);
        crate::archive::unpack_dmg(&file, &staging, &scratch).await
    } else {
        let (file, name, staging, cancel) = (
            file.clone(),
            release.file_name.clone(),
            staging.clone(),
            ctx.cancel.clone(),
        );
        irori_core::task::spawn_blocking(move || {
            crate::archive::unpack(&file, &name, &staging, &cancel)
        })
        .await
        .context("unpacking stopped")?
    };
    let unpacked = match unpacked {
        Ok(()) if !extras.is_empty() => {
            let (extras, staging, cancel) = (extras.clone(), staging.clone(), ctx.cancel.clone());
            irori_core::task::spawn_blocking(move || {
                extras.iter().try_for_each(|(extra, name)| {
                    crate::archive::unpack(extra, name, &staging, &cancel)
                })
            })
            .await
            .context("unpacking stopped")?
        }
        other => other,
    };
    if let Err(e) = unpacked {
        if let Err(rm) = irori_core_io::fs_guard::remove_dir_all_async(&staging).await {
            tracing::debug!("removing staging {}: {rm}", staging.display());
        }
        if ctx.cancel.is_cancelled() {
            return Ok(None);
        }
        return Err(e.context(format!(
            "Could not unpack {} {}",
            manifest.name, release.version
        )));
    }

    let names = manifest.binaries.get(Os::current()).clone();
    let Some(staged_prog) = locate_program(&staging, &names) else {
        if let Err(rm) = irori_core_io::fs_guard::remove_dir_all_async(&staging).await {
            tracing::debug!("removing staging {}: {rm}", staging.display());
        }
        bail!(
            "The {} download does not contain the program Irori expected ({}).",
            manifest.name,
            names.join(", ")
        );
    };
    let relative = staged_prog
        .strip_prefix(&staging)
        .unwrap_or(&staged_prog)
        .to_path_buf();

    let protected =
        crate::portable::protected_paths(manifest, Os::current(), &external.extra_preserve);
    let target_dir = external.dir.clone();
    let staging_clone = staging.clone();
    let app_clone = app.clone();
    let report = irori_core::task::spawn_blocking(move || {
        update_in_place(&target_dir, &staging_clone, &protected, &app_clone)
    })
    .await
    .context("in-place update stopped")?;
    if let Err(rm) = irori_core_io::fs_guard::remove_dir_all_async(&staging).await {
        tracing::debug!("removing staging {}: {rm}", staging.display());
    }
    let report = report?;

    let new_program = external.dir.join(relative);
    if new_program
        .extension()
        .is_none_or(|e| !e.eq_ignore_ascii_case("app"))
        && let Err(e) = crate::archive::make_executable(&new_program)
    {
        tracing::debug!("setting executable bit on {}: {e:#}", new_program.display());
    }

    let updated = ExternalPortableInstall {
        dir: external.dir.clone(),
        program: new_program,
        version: Some(release.version.clone()),
        updated_at: util::now_rfc3339(),
        extra_preserve: external.extra_preserve.clone(),
    };
    let (id, rec) = (manifest.id.clone(), updated.clone());
    irori_core::task::spawn_blocking(move || {
        state::update(|s| {
            s.external_portables.insert(id, rec);
        })
    })
    .await
    .context("saving external portable update")??;

    if let Err(e) = tokio::fs::remove_file(&file).await {
        tracing::debug!("removing archive {}: {e}", file.display());
    }
    for (extra, _) in &extras {
        if let Err(e) = tokio::fs::remove_file(extra).await {
            tracing::debug!("removing extra archive {}: {e}", extra.display());
        }
    }
    Ok(Some((updated, report)))
}

/// Return the previous managed version available on disk for 1-click rollback
/// of `engine` (the newest installed managed version different from the active
/// managed default).
pub fn rollback_candidate(engine: &str, state: &state::EngineState) -> Option<String> {
    let active = state
        .preferred
        .get(engine)
        .and_then(|p| p.strip_prefix("managed:"))
        .map(str::to_string);
    let mut versions: Vec<&str> = state
        .managed_versions(engine)
        .iter()
        .filter(|m| m.program.exists())
        .map(|m| m.version.as_str())
        .collect();
    irori_core::util::sort_by(&mut versions, |a, b| releases::compare_versions(b, a));
    let active_ver = active.or_else(|| versions.first().map(|v| (*v).to_string()))?;
    versions
        .into_iter()
        .find(|v| *v != active_ver)
        .map(str::to_string)
}

/// Switch `engine`'s default managed installation back to its newest previous
/// version still on disk. Returns the version rolled back to, or `None` when
/// no previous version exists.
pub fn rollback(engine: &str) -> Result<Option<String>> {
    let id = engine.to_string();
    state::update(|s| {
        let prev = rollback_candidate(&id, s)?;
        s.preferred.insert(id, format!("managed:{prev}"));
        Some(prev)
    })
}

/// Remove excess old managed versions of `engine`, always keeping:
/// 1. the active `preferred` version,
/// 2. up to `keep_previous` newest previous versions (for 1-click rollback),
/// 3. every version present in `pinned_versions` (used by games via `iroriEngineVersion`).
///
/// Before deleting any excess version, migrates any legacy portable folders and
/// syncs preserved files into `<data>/engines/home/<id>/`.
pub async fn prune_old_versions(
    engine: &str,
    keep_previous: usize,
    pinned_versions: &BTreeSet<String>,
    app: &AppSettings,
) -> Result<Vec<String>> {
    let root = crate::dirs::engine(engine);
    let _lock = InstallLock::acquire(root.clone()).await?;
    let current = state::load();
    let mut versions: Vec<state::ManagedInstall> = current.managed_versions(engine).to_vec();
    if versions.len() <= keep_previous.saturating_add(1) {
        return Ok(Vec::new());
    }
    irori_core::util::sort_by(&mut versions, |a, b| {
        releases::compare_versions(&b.version, &a.version)
    });

    let active_ver = current
        .preferred
        .get(engine)
        .and_then(|p| p.strip_prefix("managed:"))
        .map(str::to_string)
        .or_else(|| versions.first().map(|m| m.version.clone()));

    let mut keep: BTreeSet<String> = pinned_versions.clone();
    if let Some(ref active) = active_ver {
        keep.insert(active.clone());
    }
    let mut prev_kept = 0usize;
    for m in &versions {
        if keep.contains(&m.version) {
            continue;
        }
        if prev_kept < keep_previous {
            keep.insert(m.version.clone());
            prev_kept += 1;
        }
    }

    let to_remove: Vec<state::ManagedInstall> = versions
        .into_iter()
        .filter(|m| !keep.contains(&m.version))
        .collect();
    if to_remove.is_empty() {
        return Ok(Vec::new());
    }

    let manifest = crate::engine(engine);
    let engine_home = crate::dirs::home(engine);
    let mut removed = Vec::new();
    for m in to_remove {
        if !m.dir.starts_with(&root) {
            continue;
        }
        if let Some(ref manifest) = manifest
            && m.dir.is_dir()
        {
            let m_clone = manifest.clone();
            let dir_clone = m.dir.clone();
            let home_clone = engine_home.clone();
            if let Err(e) = irori_core::task::spawn_blocking(move || {
                if let Err(err) = crate::portable::sync_preserved_files_back(
                    &m_clone,
                    &dir_clone,
                    &home_clone,
                    Os::current(),
                ) {
                    tracing::debug!(
                        "syncing preserved files before prune {}: {err:#}",
                        dir_clone.display()
                    );
                }
                if let Some(layout) = crate::portable::active_layout(&m_clone, Os::current())
                    && let Err(err) = crate::portable::migrate_legacy_portable(
                        layout,
                        std::slice::from_ref(&dir_clone),
                        &home_clone,
                    )
                {
                    tracing::debug!(
                        "migrating legacy portable before prune {}: {err:#}",
                        dir_clone.display()
                    );
                }
            })
            .await
            {
                tracing::debug!("pre-prune portable sync task stopped: {e}");
            }
        }
        if m.dir.exists() {
            if let Err(e) = irori_core_io::fs_guard::ensure_deletable(&m.dir, app) {
                tracing::warn!("skipping prune of {}: {e:#}", m.dir.display());
                continue;
            }
            if let Err(e) = irori_core_io::fs_guard::remove_dir_all_async(&m.dir).await {
                tracing::warn!("pruning {}: {e}", m.dir.display());
                continue;
            }
        }
        removed.push(m.version);
    }

    if !removed.is_empty() {
        let id = engine.to_string();
        let removed_set: BTreeSet<String> = removed.iter().cloned().collect();
        irori_core::task::spawn_blocking(move || {
            state::update(|s| {
                if let Some(list) = s.managed.get_mut(&id) {
                    list.retain(|m| !removed_set.contains(&m.version));
                }
            })
        })
        .await
        .context("updating pruned versions")??;
    }
    Ok(removed)
}

/// Set or clear a user release channel override for `engine`.
pub fn set_channel_override(engine: &str, channel: Option<crate::ReleaseChannel>) -> Result<()> {
    let id = engine.to_string();
    state::update(|s| match channel {
        Some(ch) => {
            s.channel_overrides.insert(id, ch);
        }
        None => {
            s.channel_overrides.remove(&id);
        }
    })
}

/// Set or clear a user track-only override for `engine`.
pub fn set_track_only_override(engine: &str, track_only: Option<bool>) -> Result<()> {
    let id = engine.to_string();
    state::update(|s| match track_only {
        Some(v) => {
            s.track_only_overrides.insert(id, v);
        }
        None => {
            s.track_only_overrides.remove(&id);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::ManagedInstall;

    #[tokio::test]
    async fn prune_keeps_active_previous_and_pinned_versions_and_rollback_switches() {
        let root = crate::test_root("prune-and-rollback");
        let app = AppSettings {
            default_install_path: root.join("games").display().to_string(),
            ..Default::default()
        };
        let eng_root = crate::dirs::engine("prune-emu");
        let mut records = Vec::new();
        for ver in ["1.0.0", "1.1.0", "1.2.0", "1.3.0"] {
            let dir = eng_root.join(ver);
            std::fs::create_dir_all(&dir).unwrap();
            let prog = dir.join("emu");
            std::fs::write(&prog, ver.as_bytes()).unwrap();
            records.push(ManagedInstall {
                version: ver.into(),
                dir,
                program: prog,
                size: 4,
                installed_at: String::new(),
                url: String::new(),
            });
        }
        state::update(|s| {
            s.managed.insert("prune-emu".into(), records);
            s.preferred
                .insert("prune-emu".into(), "managed:1.3.0".into());
        })
        .unwrap();

        // Pin 1.0.0 by a game; keep_previous = 1 keeps 1.2.0 + active 1.3.0 -> only 1.1.0 is pruned!
        let pinned = BTreeSet::from(["1.0.0".to_string()]);
        let pruned = prune_old_versions("prune-emu", 1, &pinned, &app)
            .await
            .unwrap();
        assert_eq!(pruned, ["1.1.0"]);
        assert!(eng_root.join("1.0.0").exists(), "pinned version must stay");
        assert!(!eng_root.join("1.1.0").exists(), "excess version removed");
        assert!(
            eng_root.join("1.2.0").exists(),
            "previous rollback version must stay"
        );
        assert!(eng_root.join("1.3.0").exists(), "active version must stay");

        // Rollback switches preferred from 1.3.0 -> 1.2.0.
        let rolled = rollback("prune-emu").unwrap();
        assert_eq!(rolled.as_deref(), Some("1.2.0"));
        assert_eq!(
            state::load().preferred.get("prune-emu").map(String::as_str),
            Some("managed:1.2.0")
        );
    }

    #[tokio::test]
    async fn external_portable_in_place_install_preserves_bios_and_saves() {
        let root = crate::test_root("external-portable-install");
        let app = AppSettings {
            default_install_path: root.join("games").display().to_string(),
            ..Default::default()
        };
        let ext_dir = root.join("my-portable-emu");
        std::fs::create_dir_all(ext_dir.join("bios")).unwrap();
        std::fs::create_dir_all(ext_dir.join("saves")).unwrap();
        std::fs::write(ext_dir.join("bios/console.bin"), b"bios-bytes").unwrap();
        std::fs::write(ext_dir.join("saves/slot1.sav"), b"save-bytes").unwrap();
        let prog_name = if cfg!(windows) { "emu.exe" } else { "emu" };
        let ext_prog = ext_dir.join(prog_name);
        std::fs::write(&ext_prog, b"old-bin").unwrap();

        let adopted = adopt_external_portable(
            "ext-emu",
            ext_dir.clone(),
            ext_prog.clone(),
            Some("1.0".into()),
            vec!["custom.cfg".into()],
            &app,
        )
        .unwrap();
        std::fs::write(ext_dir.join("custom.cfg"), b"keep-me").unwrap();

        let zip = {
            use std::io::Write as _;
            let mut out = std::io::Cursor::new(Vec::new());
            let mut z = zip::ZipWriter::new(&mut out);
            let o = zip::write::SimpleFileOptions::default().unix_permissions(0o755);
            for (name, data) in [
                ("emu", b"new-bin".as_slice()),
                ("emu.exe", b"new-bin".as_slice()),
                ("bios/console.bin", b"clobber".as_slice()),
                ("custom.cfg", b"clobber".as_slice()),
            ] {
                z.start_file(name, o).unwrap();
                z.write_all(data).unwrap();
            }
            z.finish().unwrap();
            out.into_inner()
        };
        let server = irori_depot::test_server::TestServer::start(move |req| {
            irori_depot::test_server::serve_bytes(req, &zip, true)
        });
        let manifest = EngineManifest::parse(
            &serde_json::json!({
                "id": "ext-emu",
                "name": "ExtEmu",
                "license": "MIT",
                "systems": ["nes"],
                "sources": [],
                "binaries": {"linux": ["emu"], "macos": ["emu"], "windows": ["emu.exe"]}
            })
            .to_string(),
        )
        .unwrap();
        let release = Release {
            version: "2.0".into(),
            date: None,
            url: server.url("/ext-emu-2.0.zip"),
            file_name: "ext-emu-2.0.zip".into(),
            size: None,
            sha256: None,
            checksum_url: None,
            extras: Vec::new(),
        };
        let (updated, report) =
            install_external_portable(&manifest, &release, &adopted, &app, &OpContext::detached())
                .await
                .unwrap()
                .unwrap();
        assert_eq!(updated.version.as_deref(), Some("2.0"));
        assert!(report.files_preserved >= 2);
        assert_eq!(std::fs::read(&ext_prog).unwrap(), b"new-bin");
        assert_eq!(
            std::fs::read(ext_dir.join("bios/console.bin")).unwrap(),
            b"bios-bytes"
        );
        assert_eq!(
            std::fs::read(ext_dir.join("saves/slot1.sav")).unwrap(),
            b"save-bytes"
        );
        assert_eq!(
            std::fs::read(ext_dir.join("custom.cfg")).unwrap(),
            b"keep-me"
        );
    }
}
