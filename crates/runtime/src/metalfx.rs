//! NVIDIA DLSS translated to Apple's MetalFX on macOS, for the Wine builds
//! that ship the translation: Game Porting Toolkit 3's D3DMetal (also in
//! recent CrossOver), which brings `nvngx-on-metalfx.dll`, and DXMT, which
//! brings its own `nvngx.dll` beside `winemetal.dll`. A build without those
//! files can't do it, so nothing is switched on there.
//!
//! Turning it on for a game copies the build's NGX and NVAPI DLLs into the
//! prefix's `system32` (the build itself is never changed), points
//! `HKLM\Software\NVIDIA Corporation\Global\NGXCore\FullPath` at that folder
//! (where games look for NGX), prefers those copies over Wine's own and sets
//! the build's switch (`D3DM_ENABLE_METALFX=1` or `DXMT_ENABLE_NVEXT=1`).
//! What it wrote is recorded in the prefix first (`.irori-metalfx.json`), so
//! turning it off, or a build that can't, puts back exactly that: files
//! still as written are removed and a file they replaced comes back.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use irori_core_io::json_store;
use irori_settings_schema::{AppSettings, GameSettings, OpContext, WineInstallation};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::env::EnvMap;
use crate::prefix::{self, WineCommand, WineContext};

const NGX_KEY: &str = r"HKLM\Software\NVIDIA Corporation\Global\NGXCore";
const NGX_PATH: &str = r"C:\Windows\System32";
const RECORD: &str = ".irori-metalfx.json";
/// Suffix of a prefix file a copy replaced, kept beside it.
const KEPT: &str = ".irori-metalfx-original";

/// Which translation a Wine build ships, with the DLLs it needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Translation {
    /// D3DMetal 3 (Game Porting Toolkit 3, CrossOver).
    D3dMetal { ngx: PathBuf, nvapi: PathBuf },
    /// DXMT's NVIDIA extension.
    Dxmt { ngx: PathBuf, nvapi: PathBuf },
}

impl Translation {
    /// The variable that switches the translation on.
    pub fn switch(&self) -> &'static str {
        match self {
            Translation::D3dMetal { .. } => "D3DM_ENABLE_METALFX",
            Translation::Dxmt { .. } => "DXMT_ENABLE_NVEXT",
        }
    }

    /// The prefix's `system32` names and the build's files they are copied
    /// from. NGX's loader asks for `_nvngx.dll`, games for `nvngx.dll`.
    fn copies(&self) -> [(&'static str, &Path); 3] {
        let (ngx, nvapi) = match self {
            Translation::D3dMetal { ngx, nvapi } | Translation::Dxmt { ngx, nvapi } => (ngx, nvapi),
        };
        [
            ("nvngx.dll", ngx),
            ("_nvngx.dll", ngx),
            ("nvapi64.dll", nvapi),
        ]
    }
}

/// Folders of a Wine build where its 64-bit Windows DLLs and add-ons live,
/// from the build's `bin/wine`.
pub fn build_dirs(wine: &WineInstallation) -> Vec<PathBuf> {
    let bin = crate::discovery::unquote(&wine.bin);
    let Some(root) = Path::new(&bin).parent().and_then(Path::parent) else {
        return Vec::new();
    };
    [
        "lib/wine/x86_64-windows",
        "lib64/wine/x86_64-windows",
        "lib/external",
        "lib/dxmt/x86_64-windows",
    ]
    .iter()
    .map(|d| root.join(d))
    .collect()
}

/// The translation the files in `dirs` provide, D3DMetal's first.
pub fn find_translation(dirs: &[PathBuf]) -> Option<Translation> {
    let file = |name: &str| dirs.iter().map(|d| d.join(name)).find(|p| p.is_file());
    if let (Some(ngx), Some(nvapi)) = (file("nvngx-on-metalfx.dll"), file("nvapi64.dll")) {
        return Some(Translation::D3dMetal { ngx, nvapi });
    }
    let dxmt = dirs.iter().find(|d| d.join("winemetal.dll").is_file())?;
    let (ngx, nvapi) = (dxmt.join("nvngx.dll"), dxmt.join("nvapi64.dll"));
    (ngx.is_file() && nvapi.is_file()).then_some(Translation::Dxmt { ngx, nvapi })
}

/// The translation `wine` ships (or an active Irori-managed DXMT directory
/// provides), if any (blocking: looks at files).
pub fn translation_with_dxmt(
    wine: &WineInstallation,
    dxmt_dir: Option<&Path>,
) -> Option<Translation> {
    let mut dirs = build_dirs(wine);
    if let Some(dir) = dxmt_dir {
        dirs.insert(0, dir.join("x86_64-windows"));
    }
    find_translation(&dirs)
}

/// The translation `wine` ships, if any (blocking: looks at files).
pub fn translation(wine: &WineInstallation) -> Option<Translation> {
    translation_with_dxmt(wine, None)
}

/// What turning it on wrote into a prefix.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Record {
    /// `system32` files written, with the SHA-256 of what was written.
    pub files: Vec<Written>,
    /// Whether the NGX registry value was set by Irori.
    pub registry: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Written {
    pub name: String,
    pub sha256: String,
    /// A file that was there before was kept as `<name>.irori-metalfx-original`.
    pub kept: bool,
}

fn sha256(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    Some(hex::encode(Sha256::digest(&bytes)))
}

fn system32(prefix: &Path) -> PathBuf {
    prefix.join("drive_c/windows/system32")
}

fn record_path(prefix: &Path) -> PathBuf {
    prefix.join(RECORD)
}

/// Copy the translation's DLLs into the prefix, recording each before it is
/// written. Blocking. Returns the record as it now is.
pub fn install_files(prefix: &Path, translation: &Translation) -> Result<Record> {
    let dir = system32(prefix);
    anyhow::ensure!(dir.is_dir(), "The prefix has no system32 folder yet");
    let mut record: Record = json_store::read(&record_path(prefix))?.unwrap_or_default();
    for (name, source) in translation.copies() {
        let wanted =
            sha256(source).with_context(|| format!("Could not read {}", source.display()))?;
        let target = dir.join(name);
        if sha256(&target).as_deref() == Some(wanted.as_str()) {
            continue;
        }
        let ours = record.files.iter().position(|w| w.name == name);
        let kept = match ours {
            Some(i) => record.files[i].kept,
            // Not ours: keep what is there, so turning it off brings it back.
            None if target.exists() => {
                std::fs::rename(&target, dir.join(format!("{name}{KEPT}")))
                    .with_context(|| format!("Could not set aside {}", target.display()))?;
                true
            }
            None => false,
        };
        let entry = Written {
            name: name.to_string(),
            sha256: wanted,
            kept,
        };
        match ours {
            Some(i) => record.files[i] = entry,
            None => record.files.push(entry),
        }
        json_store::write(&record_path(prefix), &record)?;
        std::fs::copy(source, &target)
            .with_context(|| format!("Could not copy {} into the prefix", source.display()))?;
    }
    Ok(record)
}

/// Take out what [`install_files`] wrote: files still as written go (a file
/// they replaced comes back), changed ones stay. Blocking. Returns the
/// record as it was, for the registry value, or `None` when there was none.
pub fn remove_files(prefix: &Path) -> Result<Option<Record>> {
    let Some(record) = json_store::read::<Record>(&record_path(prefix))? else {
        return Ok(None);
    };
    let dir = system32(prefix);
    for written in &record.files {
        if written.name.contains(['/', '\\']) || written.name.starts_with('.') {
            continue;
        }
        let target = dir.join(&written.name);
        if sha256(&target).as_deref() == Some(written.sha256.as_str()) {
            std::fs::remove_file(&target)
                .with_context(|| format!("Could not remove {}", target.display()))?;
        }
        let kept = dir.join(format!("{}{KEPT}", written.name));
        if written.kept && kept.is_file() && !target.exists() {
            std::fs::rename(&kept, &target)
                .with_context(|| format!("Could not put back {}", target.display()))?;
        }
    }
    Ok(Some(record))
}

/// Whether `system.reg`'s text has NGX's `FullPath`.
pub fn ngx_path_in(system_reg: &str) -> bool {
    let mut in_section = false;
    for line in system_reg.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_section = line.split(']').next().is_some_and(|h| {
                h.eq_ignore_ascii_case(r"[Software\\NVIDIA Corporation\\Global\\NGXCore")
            });
            continue;
        }
        if in_section && line.starts_with("\"FullPath\"=") {
            return true;
        }
    }
    false
}

async fn set_registry(
    app: &AppSettings,
    settings: &GameSettings,
    wc: &WineContext,
    on: bool,
    ctx: &OpContext,
) -> Result<()> {
    let argv: Vec<&str> = if on {
        vec![
            "reg", "add", NGX_KEY, "/v", "FullPath", "/t", "REG_SZ", "/d", NGX_PATH, "/f",
        ]
    } else {
        vec!["reg", "delete", NGX_KEY, "/v", "FullPath", "/f"]
    };
    let mut cmd = WineCommand::new(argv);
    cmd.wait = true;
    cmd.skip_prefix_check = true;
    prefix::run_wine(app, settings, wc, cmd, ctx)
        .await?
        .check()?;
    Ok(())
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    irori_core::task::spawn_blocking(f)
        .await
        .context("The DLSS setup stopped")?
}

/// What [`apply`] left the launch to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Applied {
    /// The build's switch, when DLSS goes through MetalFX this session.
    pub switch: Option<&'static str>,
    /// Why it doesn't although the game asks for it.
    pub unavailable: Option<&'static str>,
}

impl Applied {
    /// Add the switch and the DLL preferences to a launch's variables, after
    /// the user's own `WINEDLLOVERRIDES` (only these DLLs' entries change).
    pub fn add_to(&self, vars: &mut EnvMap) {
        let Some(switch) = self.switch else {
            return;
        };
        vars.insert(switch.into(), "1".into());
        let key = vars
            .keys()
            .find(|k| k.eq_ignore_ascii_case("WINEDLLOVERRIDES"))
            .cloned()
            .unwrap_or_else(|| "WINEDLLOVERRIDES".to_string());
        // DXMT builds `nvngx.dll` and `nvapi64.dll` with `--builtin`, which
        // Wine's `load_builtin()` rejects under pure `=n`.
        let mode = if switch == "DXMT_ENABLE_NVEXT" {
            "n,b"
        } else {
            "n"
        };
        let value = crate::env::add_dll_overrides(
            vars.get(&key).map(String::as_str),
            &[("nvngx", mode), ("_nvngx", mode), ("nvapi64", mode)],
        );
        vars.insert(key, value);
    }
}

/// Why DLSS doesn't go through MetalFX with a build that lacks it.
const UNAVAILABLE: &str = "This Wine build can't translate DLSS to MetalFX. Use Game Porting Toolkit 3, a recent CrossOver, or enable DXMT for it.";

/// What [`apply`] would leave the launch to do with `found`, the build's
/// translation, when the game asks for it (`enabled`).
fn planned_with(found: Option<&Translation>, enabled: bool) -> Applied {
    match found.filter(|_| enabled) {
        Some(found) => Applied {
            switch: Some(found.switch()),
            unavailable: None,
        },
        None => Applied {
            switch: None,
            unavailable: enabled.then_some(UNAVAILABLE),
        },
    }
}

/// What [`apply`] would leave the launch to do for `wine` and optional DXMT dir.
pub fn planned_with_dxmt(wine: &WineInstallation, dxmt: Option<&Path>, enabled: bool) -> Applied {
    let found = enabled.then(|| translation_with_dxmt(wine, dxmt)).flatten();
    planned_with(found.as_ref(), enabled)
}

/// What [`apply`] would leave the launch to do for `wine`, without touching
/// the prefix (a launch's preview). Blocking: looks in the build's folders.
pub fn planned(wine: &WineInstallation, enabled: bool) -> Applied {
    planned_with_dxmt(wine, None, enabled)
}

/// Bring the prefix in line with the game's DLSS-through-MetalFX setting,
/// also checking an optional active DXMT directory (`dxmt_dir/x86_64-windows`).
pub async fn apply(
    app: &AppSettings,
    settings: &GameSettings,
    wc: &WineContext,
    dxmt_dir: Option<&Path>,
    enabled: bool,
    ctx: &OpContext,
) -> Result<Applied> {
    if !cfg!(target_os = "macos") {
        return Ok(Applied::default());
    }
    let prefix = wc.prefix.clone();
    let wine = wc.wine.clone();
    let dxmt_owned = dxmt_dir.map(Path::to_path_buf);
    let found = if enabled {
        irori_core::task::spawn_blocking(move || {
            translation_with_dxmt(&wine, dxmt_owned.as_deref())
        })
        .await
        .ok()
        .flatten()
    } else {
        None
    };
    let registry_set = tokio::fs::read_to_string(prefix.join("system.reg"))
        .await
        .is_ok_and(|text| ngx_path_in(&text));
    let Some(found) = found else {
        let removed = blocking({
            let prefix = prefix.clone();
            move || remove_files(&prefix)
        })
        .await?;
        if let Some(record) = removed {
            if record.registry && registry_set {
                set_registry(app, settings, wc, false, ctx).await?;
            }
            let _ = tokio::fs::remove_file(record_path(&prefix)).await;
        }
        return Ok(planned_with(None, enabled));
    };
    let mut record = blocking({
        let (prefix, found) = (prefix.clone(), found.clone());
        move || install_files(&prefix, &found)
    })
    .await?;
    if !registry_set {
        record.registry = true;
        json_store::write(&record_path(&prefix), &record)?;
        set_registry(app, settings, wc, true, ctx).await?;
    }
    Ok(planned_with(Some(&found), true))
}

#[cfg(test)]
mod tests;
