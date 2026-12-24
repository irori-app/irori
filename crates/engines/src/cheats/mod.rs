//! Native per-game emulation cheats, 60 FPS patches, and widescreen patches
//! across PCSX2, RPCS3, Dolphin, DuckStation, PPSSPP, and RetroArch.
//!
//! All file edits use atomic temp-file + rename writes and preserve unrelated
//! emulator settings.

pub mod dolphin;
pub mod duckstation;
pub mod pcsx2;
pub mod ppsspp;
pub mod retroarch;
pub mod rpcs3;

use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_depot::hash::{Algorithm, Hasher};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

use crate::cheevos::Roots;
use crate::discovery::Installation;

/// Emulators supported by Irori's native cheats & patches manager.
pub const SUPPORTED_ENGINES: [&str; 6] = [
    "pcsx2",
    "rpcs3",
    "dolphin",
    "duckstation",
    "ppsspp",
    "retroarch",
];

/// Whether an engine supports native cheats & patches management.
pub fn is_supported_engine(engine_id: &str) -> bool {
    SUPPORTED_ENGINES
        .iter()
        .any(|id| id.eq_ignore_ascii_case(engine_id))
}

/// Whether an engine supports 1-click official patch database updates.
pub fn supports_official_update(engine_id: &str) -> bool {
    engine_id.eq_ignore_ascii_case("pcsx2") || engine_id.eq_ignore_ascii_case("rpcs3")
}

/// RetroAchievements hardcore compatibility state for one cheat or patch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RaCompatibility {
    Compatible,
    DisablesHardcore,
    Unknown,
}

/// Functional category used to highlight 60 FPS and Widescreen enhancements.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CheatCategory {
    Fps60,
    Widescreen,
    Patch,
    Cheat,
}

/// One toggleable cheat or patch entry in an emulator's native format.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheatEntry {
    pub id: String,
    pub name: String,
    pub group: Option<String>,
    pub category: CheatCategory,
    pub enabled: bool,
    pub ra_compat: RaCompatibility,
}

/// Input context describing the emulated game being inspected or edited.
#[derive(Debug, Clone)]
pub struct GameCheatContext {
    pub engine_id: String,
    pub rom_path: Option<PathBuf>,
    pub serial: Option<String>,
    pub title: String,
    pub system: Option<String>,
    pub ra_hardcore: bool,
}

/// Result returned when listing or mutating cheats for a game.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheatListResult {
    pub engine_id: String,
    pub serial: Option<String>,
    pub entries: Vec<CheatEntry>,
    pub can_update_official: bool,
    pub can_add_custom_gecko: bool,
    pub config_path: Option<PathBuf>,
}

/// Result returned after updating an emulator's official patch archive/database.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PatchUpdateReport {
    pub engine_id: String,
    pub bytes: u64,
    pub sha256: String,
    pub backup_path: Option<PathBuf>,
}

/// Classify a cheat or patch by name and optional group so 60 FPS and
/// Widescreen enhancements surface prominently at the top of the list.
pub fn classify_category(name: &str, group: Option<&str>) -> CheatCategory {
    let hay = match group {
        Some(g) => format!("{} {}", name.to_ascii_lowercase(), g.to_ascii_lowercase()),
        None => name.to_ascii_lowercase(),
    };
    if hay.contains("60 fps")
        || hay.contains("60fps")
        || hay.contains("120 fps")
        || hay.contains("120fps")
        || hay.contains("framerate")
        || hay.contains("frame rate")
        || hay.contains("fps unlock")
        || hay.contains("vblank")
    {
        return CheatCategory::Fps60;
    }
    if hay.contains("widescreen")
        || hay.contains("16:9")
        || hay.contains("21:9")
        || hay.contains("ultrawide")
        || hay.contains("aspect ratio")
        || hay.contains("no-interlacing")
        || hay.contains("no interlacing")
    {
        return CheatCategory::Widescreen;
    }
    if hay.contains("patch")
        || hay.contains("fix")
        || hay.contains("skip intro")
        || hay.contains("disable bloom")
        || hay.contains("disable blur")
        || hay.contains("motion blur")
        || hay.contains("lod")
        || hay.contains("progressive")
    {
        return CheatCategory::Patch;
    }
    CheatCategory::Cheat
}

/// Sort entries so 60 FPS and Widescreen patches always appear first.
pub(crate) fn sort_entries(entries: &mut [CheatEntry]) {
    entries.sort_by(|a, b| {
        a.category.cmp(&b.category).then_with(|| {
            a.name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase())
        })
    });
}

/// Compute lowercase hex SHA-256 of `bytes` using `irori-depot`'s shared hasher.
pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Hasher::new(Algorithm::Sha256, 32);
    h.update(bytes);
    hex::encode(h.finish())
}

/// Atomically write UTF-8 text to `path` via a sibling temporary file + rename.
pub(crate) fn atomic_write_text(path: &Path, text: &str) -> Result<()> {
    atomic_write_bytes(path, text.as_bytes())
}

/// Atomically write raw bytes to `path` via a sibling temporary file + rename.
pub(crate) fn atomic_write_bytes(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .context("target path has no parent directory")?;
    std::fs::create_dir_all(parent)
        .with_context(|| format!("creating directory {}", parent.display()))?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("irori-file");
    let tmp = parent.join(format!(".{name}.irori-tmp-{}", uuid::Uuid::new_v4()));
    {
        let mut f = std::fs::File::create(&tmp)
            .with_context(|| format!("creating temp file {}", tmp.display()))?;
        f.write_all(bytes)
            .with_context(|| format!("writing temp file {}", tmp.display()))?;
        f.sync_all()
            .with_context(|| format!("syncing temp file {}", tmp.display()))?;
    }
    std::fs::rename(&tmp, path).with_context(|| {
        std::fs::remove_file(&tmp).ok();
        format!("renaming {} -> {}", tmp.display(), path.display())
    })
}

/// Best-effort extraction of a game serial / Title ID from a ROM path or
/// Dolphin disc header (GameCube / Wii 6-byte ASCII header).
pub fn detect_serial(rom_path: Option<&Path>, system: Option<&str>) -> Option<String> {
    let path = rom_path?;
    if let Some(sys) = system
        && matches!(sys, "gc" | "gamecube" | "wii")
        && let Some(id) = read_dolphin_header_id(path)
    {
        return Some(id);
    }
    let hay = path.to_string_lossy();
    static PS_SERIAL: OnceLock<Option<Regex>> = OnceLock::new();
    let ps_re = PS_SERIAL
        .get_or_init(|| Regex::new(r"(?i)\b([A-Z]{4}[-_]?\d{5})\b").ok())
        .as_ref();
    if let Some(re) = ps_re
        && let Some(m) = re.find(&hay)
    {
        return Some(normalize_serial(m.as_str(), system));
    }
    static NINTENDO_ID: OnceLock<Option<Regex>> = OnceLock::new();
    let n_re = NINTENDO_ID
        .get_or_init(|| Regex::new(r"\b([A-Z0-9]{6})\b").ok())
        .as_ref();
    if let Some(sys) = system
        && matches!(sys, "gc" | "gamecube" | "wii")
        && let Some(re) = n_re
        && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
        && let Some(m) = re.find(stem)
        && m.as_str().chars().any(|c| c.is_ascii_digit())
    {
        return Some(m.as_str().to_ascii_uppercase());
    }
    None
}

fn normalize_serial(raw: &str, system: Option<&str>) -> String {
    let upper = raw.to_ascii_uppercase().replace('_', "-");
    if matches!(system, Some("psp" | "ps3")) {
        upper.replace('-', "")
    } else if !upper.contains('-') && upper.len() == 9 {
        let mut chars = upper.chars();
        let prefix: String = chars.by_ref().take(4).collect();
        let suffix: String = chars.collect();
        format!("{prefix}-{suffix}")
    } else {
        upper
    }
}

fn read_dolphin_header_id(path: &Path) -> Option<String> {
    let mut f = std::fs::File::open(path).ok()?;
    let mut buf = [0u8; 6];
    std::io::Read::read_exact(&mut f, &mut buf).ok()?;
    if buf
        .iter()
        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
    {
        std::str::from_utf8(&buf).ok().map(str::to_owned)
    } else {
        None
    }
}

/// List available cheats and patches for a game in its emulator's native store.
pub fn list_cheats(
    ctx: &GameCheatContext,
    install: &Installation,
    roots: &Roots,
) -> Result<CheatListResult> {
    let mut res = match ctx.engine_id.to_ascii_lowercase().as_str() {
        "pcsx2" => pcsx2::list(ctx, install, roots)?,
        "rpcs3" => rpcs3::list(ctx, install, roots)?,
        "dolphin" => dolphin::list(ctx, install, roots)?,
        "duckstation" => duckstation::list(ctx, install, roots)?,
        "ppsspp" => ppsspp::list(ctx, install, roots)?,
        "retroarch" => retroarch::list(ctx, install, roots)?,
        other => bail!("cheats are not supported for emulator '{other}'"),
    };
    sort_entries(&mut res.entries);
    Ok(res)
}

/// Toggle one cheat or patch entry and return the refreshed list.
pub fn toggle_cheat(
    ctx: &GameCheatContext,
    install: &Installation,
    roots: &Roots,
    cheat_id: &str,
    enabled: bool,
) -> Result<CheatListResult> {
    match ctx.engine_id.to_ascii_lowercase().as_str() {
        "pcsx2" => pcsx2::toggle(ctx, install, roots, cheat_id, enabled)?,
        "rpcs3" => rpcs3::toggle(ctx, install, roots, cheat_id, enabled)?,
        "dolphin" => dolphin::toggle(ctx, install, roots, cheat_id, enabled)?,
        "duckstation" => duckstation::toggle(ctx, install, roots, cheat_id, enabled)?,
        "ppsspp" => ppsspp::toggle(ctx, install, roots, cheat_id, enabled)?,
        "retroarch" => retroarch::toggle(ctx, install, roots, cheat_id, enabled)?,
        other => bail!("cheats are not supported for emulator '{other}'"),
    }
    list_cheats(ctx, install, roots)
}

/// Add and enable a custom Gecko code for a Dolphin game.
pub fn add_custom_gecko(
    ctx: &GameCheatContext,
    install: &Installation,
    roots: &Roots,
    name: &str,
    code: &str,
) -> Result<CheatListResult> {
    if !ctx.engine_id.eq_ignore_ascii_case("dolphin") {
        bail!("custom Gecko codes are only supported for Dolphin");
    }
    dolphin::add_custom_gecko(ctx, install, roots, name, code)?;
    list_cheats(ctx, install, roots)
}

/// Download and atomically install the latest official patch bundle for PCSX2
/// or RPCS3, saving a `.previous` backup and returning its SHA-256.
pub async fn update_official_patches(
    engine_id: &str,
    install: &Installation,
    roots: &Roots,
    client: &reqwest::Client,
) -> Result<PatchUpdateReport> {
    match engine_id.to_ascii_lowercase().as_str() {
        "pcsx2" => pcsx2::update_official_patches(install, roots, client).await,
        "rpcs3" => rpcs3::update_official_patches(install, roots, client).await,
        other => bail!("official patch updates are not supported for '{other}'"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::discovery::Origin;
    use crate::host::Os;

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

    fn ext_install(dir: &Path) -> Installation {
        Installation {
            engine: "test".into(),
            origin: Origin::ExternalPortable,
            program: dir.join("emu"),
            dir: Some(dir.to_path_buf()),
            version: None,
            flatpak: None,
            size: 0,
        }
    }

    #[test]
    fn classifies_60fps_widescreen_patch_and_cheat() {
        assert_eq!(
            classify_category("60 FPS Patch", None),
            CheatCategory::Fps60
        );
        assert_eq!(
            classify_category("Widescreen 16:9", None),
            CheatCategory::Widescreen
        );
        assert_eq!(
            classify_category("Disable Motion Blur", None),
            CheatCategory::Patch
        );
        assert_eq!(
            classify_category("Infinite Health", None),
            CheatCategory::Cheat
        );
    }

    #[test]
    fn detects_serials_from_filenames_and_dolphin_headers() {
        assert_eq!(
            detect_serial(Some(Path::new("/roms/ps2/SLUS-20062.iso")), Some("ps2")).as_deref(),
            Some("SLUS-20062")
        );
        assert_eq!(
            detect_serial(Some(Path::new("/roms/psp/ULUS-10041.cso")), Some("psp")).as_deref(),
            Some("ULUS10041")
        );
        let tmp = tempfile::tempdir().unwrap();
        let iso = tmp.path().join("melee.iso");
        std::fs::write(&iso, b"GALE01\0\0\0\0").unwrap();
        assert_eq!(
            detect_serial(Some(&iso), Some("gc")).as_deref(),
            Some("GALE01")
        );
    }

    #[test]
    fn dolphin_gecko_round_trip_and_ra_allowlist() {
        let tmp = tempfile::tempdir().unwrap();
        let roots = test_roots(tmp.path());
        let install = ext_install(tmp.path());
        let ctx = GameCheatContext {
            engine_id: "dolphin".into(),
            rom_path: None,
            serial: Some("GALE01".into()),
            title: "Melee".into(),
            system: Some("gc".into()),
            ra_hardcore: true,
        };
        let res = add_custom_gecko(
            &ctx,
            &install,
            &roots,
            "Widescreen 16:9",
            "04123456 3F800000",
        )
        .unwrap();
        assert_eq!(res.entries.len(), 1);
        assert!(res.entries[0].enabled);
        assert_eq!(res.entries[0].category, CheatCategory::Widescreen);
        assert_eq!(res.entries[0].ra_compat, RaCompatibility::Compatible);

        let toggled = toggle_cheat(&ctx, &install, &roots, &res.entries[0].id, false).unwrap();
        assert!(!toggled.entries[0].enabled);
    }

    #[test]
    fn ppsspp_toggles_cwcheat_and_enables_global_flag() {
        let tmp = tempfile::tempdir().unwrap();
        let roots = test_roots(tmp.path());
        let install = ext_install(tmp.path());
        let cheat_file = tmp.path().join("memstick/PSP/Cheats/ULUS10041.ini");
        std::fs::create_dir_all(cheat_file.parent().unwrap()).unwrap();
        std::fs::write(
            &cheat_file,
            "_S ULUS-10041\n_G Liberty City Stories\n_C0 60 FPS\n_L 0x20100000 0x00000001\n",
        )
        .unwrap();
        let ctx = GameCheatContext {
            engine_id: "ppsspp".into(),
            rom_path: None,
            serial: Some("ULUS10041".into()),
            title: "LCS".into(),
            system: Some("psp".into()),
            ra_hardcore: false,
        };
        let list = list_cheats(&ctx, &install, &roots).unwrap();
        assert_eq!(list.entries.len(), 1);
        assert!(!list.entries[0].enabled);
        assert_eq!(list.entries[0].category, CheatCategory::Fps60);

        let updated = toggle_cheat(&ctx, &install, &roots, &list.entries[0].id, true).unwrap();
        assert!(updated.entries[0].enabled);
        let ini =
            std::fs::read_to_string(tmp.path().join("memstick/PSP/SYSTEM/ppsspp.ini")).unwrap();
        assert!(ini.contains("EnableCheats = True"));
    }

    #[test]
    fn retroarch_toggles_cht_and_flags_ra_hardcore() {
        let tmp = tempfile::tempdir().unwrap();
        let roots = test_roots(tmp.path());
        let install = ext_install(tmp.path());
        let cht = roots
            .retroarch_home
            .join("cheats/SNES/Super Mario World.cht");
        std::fs::create_dir_all(cht.parent().unwrap()).unwrap();
        std::fs::write(
            &cht,
            "cheats = 1\ncheat0_desc = \"Infinite Lives\"\ncheat0_code = \"7E0DBE99\"\ncheat0_enable = false\n",
        )
        .unwrap();
        let ctx = GameCheatContext {
            engine_id: "retroarch".into(),
            rom_path: Some(PathBuf::from("/roms/snes/Super Mario World.sfc")),
            serial: None,
            title: "Super Mario World".into(),
            system: Some("snes".into()),
            ra_hardcore: true,
        };
        let list = list_cheats(&ctx, &install, &roots).unwrap();
        assert_eq!(list.entries.len(), 1);
        assert_eq!(list.entries[0].ra_compat, RaCompatibility::DisablesHardcore);
        let toggled = toggle_cheat(&ctx, &install, &roots, &list.entries[0].id, true).unwrap();
        assert!(toggled.entries[0].enabled);
    }

    #[test]
    fn pcsx2_and_rpcs3_and_duckstation_round_trip() {
        let tmp = tempfile::tempdir().unwrap();
        let roots = test_roots(tmp.path());
        let install = ext_install(tmp.path());

        // PCSX2 user pnach + gamesettings INI
        let pnach = tmp.path().join("cheats/SLUS-20062_12345678.pnach");
        std::fs::create_dir_all(pnach.parent().unwrap()).unwrap();
        std::fs::write(
            &pnach,
            "[60 FPS Patch]\nauthor=test\npatch=1,EE,00100000,word,00000001\n",
        )
        .unwrap();
        let pcsx2_ctx = GameCheatContext {
            engine_id: "pcsx2".into(),
            rom_path: None,
            serial: Some("SLUS-20062".into()),
            title: "Game".into(),
            system: Some("ps2".into()),
            ra_hardcore: false,
        };
        let p_list = list_cheats(&pcsx2_ctx, &install, &roots).unwrap();
        assert_eq!(p_list.entries.len(), 1);
        let p_on = toggle_cheat(&pcsx2_ctx, &install, &roots, &p_list.entries[0].id, true).unwrap();
        assert!(p_on.entries[0].enabled);

        // RPCS3 patch.yml + patch_config.yml
        let rpcs3_patches = tmp.path().join("patches/patch.yml");
        std::fs::create_dir_all(rpcs3_patches.parent().unwrap()).unwrap();
        std::fs::write(
            &rpcs3_patches,
            "PPU-abcdef0123456789:\n  \"60 FPS Unlock\":\n    Games:\n      \"Demon's Souls\":\n        BLUS30443: [ All ]\n",
        )
        .unwrap();
        let rpcs3_ctx = GameCheatContext {
            engine_id: "rpcs3".into(),
            rom_path: None,
            serial: Some("BLUS30443".into()),
            title: "Demon's Souls".into(),
            system: Some("ps3".into()),
            ra_hardcore: false,
        };
        let r_list = list_cheats(&rpcs3_ctx, &install, &roots).unwrap();
        assert_eq!(r_list.entries.len(), 1);
        let r_on = toggle_cheat(&rpcs3_ctx, &install, &roots, &r_list.entries[0].id, true).unwrap();
        assert!(r_on.entries[0].enabled);

        // DuckStation .cht + gamesettings INI
        let ds_cht = tmp.path().join("cheats/SLUS-00594.cht");
        std::fs::create_dir_all(ds_cht.parent().unwrap()).unwrap();
        std::fs::write(
            &ds_cht,
            "[Widescreen 16:9]\nType = Gameshark\n80010000 0001\n",
        )
        .unwrap();
        let ds_ctx = GameCheatContext {
            engine_id: "duckstation".into(),
            rom_path: None,
            serial: Some("SLUS-00594".into()),
            title: "MGS".into(),
            system: Some("ps1".into()),
            ra_hardcore: false,
        };
        let d_list = list_cheats(&ds_ctx, &install, &roots).unwrap();
        assert_eq!(d_list.entries.len(), 1);
        let d_on = toggle_cheat(&ds_ctx, &install, &roots, &d_list.entries[0].id, true).unwrap();
        assert!(d_on.entries[0].enabled);
    }
}
