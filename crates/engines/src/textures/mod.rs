//! HD texture pack discovery (`archive.org`), safe disk-checked streaming
//! installation (`.zip`, `.7z`, or local folder), automatic emulator INI flag
//! activation, and 1-click removal for PCSX2, PPSSPP, Dolphin, DuckStation,
//! and Azahar.

pub mod archive_org;
pub mod install;

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use serde::{Deserialize, Serialize};

use crate::cheats::{atomic_write_text, detect_serial};
use crate::cheevos::{
    Roots, azahar_root, dolphin_config, dolphin_user_root, duckstation_root, pcsx2_root,
    ppsspp_root, set_ini,
};
use crate::discovery::Installation;

/// Emulators supported by Irori's HD texture pack manager.
pub const SUPPORTED_ENGINES: [&str; 5] = ["pcsx2", "ppsspp", "dolphin", "duckstation", "azahar"];

/// Marker written inside an Irori-managed texture pack folder so installed packs
/// can be listed and uninstalled cleanly in 1 click.
pub const MARKER_FILE: &str = ".irori-texture-pack.json";

/// Whether `engine_id` supports HD texture pack management.
pub fn is_supported_engine(engine_id: &str) -> bool {
    SUPPORTED_ENGINES
        .iter()
        .any(|id| id.eq_ignore_ascii_case(engine_id))
}

/// Metadata stored inside `.irori-texture-pack.json` for an installed pack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledTexturePack {
    pub id: String,
    pub name: String,
    pub size_bytes: u64,
    pub sha1: Option<String>,
    pub source: String,
    pub installed_dir: PathBuf,
}

/// A downloadable texture pack discovered on `archive.org` or curated lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteTexturePack {
    pub id: String,
    pub name: String,
    pub archive_name: String,
    pub download_url: String,
    pub size_bytes: u64,
    pub sha1: Option<String>,
    pub source: String,
}

/// Progress phase during a texture pack download or extraction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TextureStage {
    CheckingSpace,
    Downloading,
    Verifying,
    Extracting,
    EnablingIni,
}

/// Live progress update reported while installing a texture pack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextureInstallProgress {
    pub stage: TextureStage,
    pub downloaded: u64,
    pub total: Option<u64>,
}

/// Full per-game texture pack status returned to Desktop and Big Picture UIs.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TexturePackStatus {
    pub engine_id: String,
    pub serial: Option<String>,
    pub target_dir: Option<PathBuf>,
    pub ini_enabled: bool,
    pub installed: Option<InstalledTexturePack>,
    pub available: Vec<RemoteTexturePack>,
}

/// Input context describing the emulated game being managed.
#[derive(Debug, Clone)]
pub struct GameTextureContext {
    pub engine_id: String,
    pub rom_path: Option<PathBuf>,
    pub serial: Option<String>,
    pub system: Option<String>,
}

/// Resolved texture directory and native INI setting for one emulator.
#[derive(Debug, Clone)]
pub struct EmulatorTextureTarget {
    pub textures_root: PathBuf,
    pub game_dir: PathBuf,
    pub ini_path: PathBuf,
    pub ini_section: &'static str,
    pub ini_key: &'static str,
    pub ini_value: &'static str,
}

/// Resolve the emulator's texture replacement folder and INI toggle location.
pub fn resolve_target(
    ctx: &GameTextureContext,
    install: &Installation,
    roots: &Roots,
) -> Result<(String, EmulatorTextureTarget)> {
    let engine = ctx.engine_id.to_ascii_lowercase();
    let serial = ctx
        .serial
        .clone()
        .or_else(|| detect_serial(ctx.rom_path.as_deref(), ctx.system.as_deref()))
        .context("could not detect game serial or title ID for texture pack folder")?;
    let folder_id = normalize_folder_serial(&engine, &serial);

    if folder_id.is_empty() || Path::new(&folder_id).file_name() != Some(folder_id.as_ref()) {
        bail!("invalid texture pack game folder");
    }
    let target = match engine.as_str() {
        "pcsx2" => {
            let root = pcsx2_root(install, roots);
            let textures_root = root.join("textures");
            EmulatorTextureTarget {
                game_dir: textures_root.join(&folder_id),
                textures_root,
                ini_path: root.join("inis").join("PCSX2.ini"),
                ini_section: "EmuCore/GS",
                ini_key: "LoadTextureReplacements",
                ini_value: "true",
            }
        }
        "ppsspp" => {
            let root = ppsspp_root(install, roots);
            let textures_root = root.join("PSP").join("TEXTURES");
            EmulatorTextureTarget {
                game_dir: textures_root.join(&folder_id),
                textures_root,
                ini_path: root.join("PSP").join("SYSTEM").join("ppsspp.ini"),
                ini_section: "Graphics",
                ini_key: "ReplaceTextures",
                ini_value: "True",
            }
        }
        "dolphin" => {
            let user_root = dolphin_user_root(install, roots);
            let textures_root = user_root.join("Load").join("Textures");
            EmulatorTextureTarget {
                game_dir: textures_root.join(&folder_id),
                textures_root,
                ini_path: dolphin_config(install, roots).join("GFX.ini"),
                ini_section: "Settings",
                ini_key: "HiresTextures",
                ini_value: "True",
            }
        }
        "duckstation" => {
            let root = duckstation_root(install, roots);
            let textures_root = root.join("textures");
            EmulatorTextureTarget {
                game_dir: textures_root.join(&folder_id),
                textures_root,
                ini_path: root.join("settings.ini"),
                ini_section: "TextureReplacements",
                ini_key: "LoadTextureReplacements",
                ini_value: "true",
            }
        }
        "azahar" => {
            let root = azahar_root(install, roots);
            let textures_root = root.join("load").join("textures");
            EmulatorTextureTarget {
                game_dir: textures_root.join(&folder_id),
                textures_root,
                ini_path: root.join("config").join("qt-config.ini"),
                ini_section: "Utility",
                ini_key: "use_custom_textures",
                ini_value: "true",
            }
        }
        other => bail!("texture packs are not supported for emulator '{other}'"),
    };
    Ok((folder_id, target))
}

fn normalize_folder_serial(engine: &str, serial: &str) -> String {
    let trimmed = serial.trim().to_ascii_uppercase();
    match engine {
        "ppsspp" | "dolphin" | "azahar" => trimmed.replace('-', ""),
        _ => trimmed,
    }
}

/// Enable custom texture loading in the emulator's native INI file atomically.
pub fn enable_emulator_ini(target: &EmulatorTextureTarget) -> Result<()> {
    let existing = match std::fs::read_to_string(&target.ini_path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e).with_context(|| format!("reading {}", target.ini_path.display())),
    };
    let updated = set_ini(
        &existing,
        target.ini_section,
        &[(target.ini_key, target.ini_value.to_owned())],
    );
    atomic_write_text(&target.ini_path, &updated)
}

/// Check whether custom texture loading is currently enabled in the INI file.
pub fn is_ini_enabled(target: &EmulatorTextureTarget) -> bool {
    let Ok(text) = std::fs::read_to_string(&target.ini_path) else {
        return false;
    };
    let want_sec = format!("[{}]", target.ini_section);
    let mut in_sec = false;
    for raw in text.lines() {
        let line = raw.trim();
        if line.starts_with('[') && line.ends_with(']') {
            in_sec = line.eq_ignore_ascii_case(&want_sec);
            continue;
        }
        if in_sec
            && let Some((k, v)) = line.split_once('=')
            && k.trim().eq_ignore_ascii_case(target.ini_key)
        {
            return v.trim().eq_ignore_ascii_case("true") || v.trim() == "1";
        }
    }
    false
}

/// Read the `.irori-texture-pack.json` marker inside `game_dir` if present.
pub fn read_installed_marker(game_dir: &Path) -> Option<InstalledTexturePack> {
    let marker = game_dir.join(MARKER_FILE);
    let text = std::fs::read_to_string(&marker).ok()?;
    serde_json::from_str(&text).ok()
}

/// Inspect installed texture pack status and optionally discover matching
/// remote packs on `archive.org`.
pub async fn status(
    ctx: &GameTextureContext,
    emu_install: &Installation,
    roots: &Roots,
    cache_dir: &Path,
    client: &reqwest::Client,
    fetch_remote: bool,
) -> Result<TexturePackStatus> {
    let engine = ctx.engine_id.to_ascii_lowercase();
    let Ok((serial, target)) = resolve_target(ctx, emu_install, roots) else {
        return Ok(TexturePackStatus {
            engine_id: engine,
            serial: None,
            target_dir: None,
            ini_enabled: false,
            installed: None,
            available: Vec::new(),
        });
    };
    let installed = read_installed_marker(&target.game_dir);
    let ini_enabled = is_ini_enabled(&target);
    let mut available = archive_org::curated_packs(&engine, &serial);
    if fetch_remote
        && let Ok(remote) = archive_org::discover_packs(&engine, &serial, cache_dir, client).await
    {
        for p in remote {
            if !available.iter().any(|existing| existing.id == p.id) {
                available.push(p);
            }
        }
    }
    Ok(TexturePackStatus {
        engine_id: engine,
        serial: Some(serial),
        target_dir: Some(target.game_dir),
        ini_enabled,
        installed,
        available,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::discovery::Origin;
    use crate::host::Os;
    use irori_core::cmd_spec::CancellationToken;

    fn test_roots(dir: &Path) -> Roots {
        Roots {
            os: Os::Linux,
            home: dir.to_path_buf(),
            xdg_config: dir.join("config"),
            documents: dir.join("docs"),
            retroarch_home: dir.join("retroarch"),
            engine_homes: dir.join("engine_homes"),
        }
    }

    fn ext_install(dir: &Path, engine: &str) -> Installation {
        Installation {
            engine: engine.into(),
            origin: Origin::ExternalPortable,
            program: dir.join(engine),
            dir: Some(dir.to_path_buf()),
            version: None,
            flatpak: None,
            size: 0,
        }
    }

    #[test]
    fn resolves_and_enables_ini_for_all_five_emulators() {
        let tmp = tempfile::tempdir().unwrap();
        let roots = test_roots(tmp.path());
        for (engine, serial) in [
            ("pcsx2", "SLUS-20062"),
            ("ppsspp", "ULUS10041"),
            ("dolphin", "GALE01"),
            ("duckstation", "SLUS-00594"),
            ("azahar", "0004000000033500"),
        ] {
            let emu_dir = tmp.path().join(engine);
            let inst = ext_install(&emu_dir, engine);
            let ctx = GameTextureContext {
                engine_id: engine.into(),
                rom_path: None,
                serial: Some(serial.into()),
                system: None,
            };
            let (_, target) = resolve_target(&ctx, &inst, &roots).unwrap();
            assert!(!is_ini_enabled(&target));
            enable_emulator_ini(&target).unwrap();
            assert!(is_ini_enabled(&target), "{engine} INI flag not enabled");
        }
    }

    #[test]
    fn local_folder_and_zip_install_marker_and_uninstall_round_trip() {
        let tmp = tempfile::tempdir().unwrap();
        let roots = test_roots(tmp.path());
        let inst = ext_install(&tmp.path().join("pcsx2"), "pcsx2");
        let ctx = GameTextureContext {
            engine_id: "pcsx2".into(),
            rom_path: None,
            serial: Some("SLUS-20062".into()),
            system: Some("ps2".into()),
        };
        let src_dir = tmp.path().join("sample_pack");
        std::fs::create_dir_all(src_dir.join("SLUS-20062/replacements")).unwrap();
        std::fs::write(
            src_dir.join("SLUS-20062/replacements/tex01.png"),
            b"PNGDATA",
        )
        .unwrap();

        let cancel = CancellationToken::new();
        let installed =
            install::install_local_pack(&ctx, &inst, &roots, &src_dir, &cancel).unwrap();
        assert_eq!(installed.name, "sample_pack");
        assert!(
            installed
                .installed_dir
                .join("replacements/tex01.png")
                .is_file()
        );
        assert!(installed.installed_dir.join(MARKER_FILE).is_file());

        let (_, target) = resolve_target(&ctx, &inst, &roots).unwrap();
        assert!(is_ini_enabled(&target));

        install::remove_installed_pack(&ctx, &inst, &roots).unwrap();
        assert!(!installed.installed_dir.exists());
    }

    fn texture_fixture(
        tmp: &Path,
    ) -> (
        Roots,
        Installation,
        GameTextureContext,
        EmulatorTextureTarget,
        PathBuf,
    ) {
        let roots = test_roots(tmp);
        let inst = ext_install(&tmp.join("pcsx2"), "pcsx2");
        let ctx = GameTextureContext {
            engine_id: "pcsx2".into(),
            rom_path: None,
            serial: Some("SLUS-20062".into()),
            system: Some("ps2".into()),
        };
        let (_, target) = resolve_target(&ctx, &inst, &roots).unwrap();
        let src = tmp.join("fixture");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("texture.png"), b"first").unwrap();
        (roots, inst, ctx, target, src)
    }

    #[test]
    fn replacement_restores_previous_textures_if_ini_fails() {
        let tmp = tempfile::tempdir().unwrap();
        let (roots, inst, ctx, target, src) = texture_fixture(tmp.path());
        let cancel = CancellationToken::new();
        install::install_local_pack(&ctx, &inst, &roots, &src, &cancel).unwrap();
        let marker = std::fs::read(target.game_dir.join(MARKER_FILE)).unwrap();
        std::fs::write(src.join("texture.png"), b"second").unwrap();
        std::fs::remove_file(&target.ini_path).unwrap();
        std::fs::create_dir(&target.ini_path).unwrap();
        assert!(install::install_local_pack(&ctx, &inst, &roots, &src, &cancel).is_err());
        assert_eq!(
            std::fs::read(target.game_dir.join("texture.png")).unwrap(),
            b"first"
        );
        assert_eq!(
            std::fs::read(target.game_dir.join(MARKER_FILE)).unwrap(),
            marker
        );
        std::fs::remove_dir(&target.ini_path).unwrap();
        install::install_local_pack(&ctx, &inst, &roots, &src, &cancel).unwrap();
        assert_eq!(
            std::fs::read(target.game_dir.join("texture.png")).unwrap(),
            b"second"
        );
        assert!(is_ini_enabled(&target));
    }

    #[test]
    fn replacement_preserves_unmanaged_textures() {
        let tmp = tempfile::tempdir().unwrap();
        let (roots, inst, ctx, target, src) = texture_fixture(tmp.path());
        std::fs::create_dir_all(&target.game_dir).unwrap();
        std::fs::write(target.game_dir.join("manual.png"), b"mine").unwrap();
        let result =
            install::install_local_pack(&ctx, &inst, &roots, &src, &CancellationToken::new());
        assert!(result.is_err());
        assert_eq!(
            std::fs::read(target.game_dir.join("manual.png")).unwrap(),
            b"mine"
        );
        assert!(!target.game_dir.join(MARKER_FILE).exists());
    }

    #[test]
    fn cancelled_and_empty_packages_cannot_erase_textures() {
        let tmp = tempfile::tempdir().unwrap();
        let (roots, inst, ctx, target, src) = texture_fixture(tmp.path());
        let cancel = CancellationToken::new();
        install::install_local_pack(&ctx, &inst, &roots, &src, &cancel).unwrap();
        let stopped = CancellationToken::new();
        stopped.cancel();
        assert!(install::install_local_pack(&ctx, &inst, &roots, &src, &stopped).is_err());
        std::fs::remove_file(src.join("texture.png")).unwrap();
        assert!(install::install_local_pack(&ctx, &inst, &roots, &src, &cancel).is_err());
        assert_eq!(
            std::fs::read(target.game_dir.join("texture.png")).unwrap(),
            b"first"
        );
        assert!(is_ini_enabled(&target));
    }
}
