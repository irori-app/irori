//! Consolidates the 7 always-compiled shared UI crates' `locales/*.json`
//! catalogs into one shared Zstandard-compressed sorted key table
//! (`OUT_DIR/locales/keys.zst`) and 19 per-locale value tables
//! (`OUT_DIR/locales/<code>.vals.zst`). Satellite `feature-*` crates compile
//! and embed their own co-located `locales/*.json` catalogs via their own
//! `build.rs` using `locale_build.rs` so optional Cargo features never pull
//! unused translations into the binary.

include!("locale_build.rs");

/// Always-compiled shared locale directories paired with their mandatory
/// key namespace prefix.
const LOCALE_DIRS: &[(&str, Option<&str>)] = &[
    ("locales", Some("ui.")),
    ("../irori/locales", Some("shell.")),
    ("../feature-library/locales", Some("library.")),
    ("../feature-game/locales", Some("game.")),
    ("../feature-settings/locales", Some("settings.")),
    ("../feature-manage/locales", Some("manage.")),
    ("../feature-bigpicture/locales", Some("bigpicture.")),
];

const BUNDLE_MAGIC: &[u8; 4] = b"IRB1";

const FONT_FILES: &[&str] = &[
    "../../assets/fonts/Manrope-Regular.ttf",
    "../../assets/fonts/Manrope-Medium.ttf",
    "../../assets/fonts/Manrope-SemiBold.ttf",
    "../../assets/fonts/Manrope-Bold.ttf",
    "../../assets/fonts/Manrope-ExtraBold.ttf",
    "../../assets/fonts/NotoSansMono-Regular.ttf",
    "../../assets/fonts/NotoSansMono-SemiBold.ttf",
];

const THEME_FILES: &[&str] = &[
    "../../assets/themes/irori.json",
    "../../assets/themes/catppuccin.json",
    "../../assets/themes/tokyonight.json",
    "../../assets/themes/gruvbox.json",
    "../../assets/themes/everforest.json",
    "../../assets/themes/solarized.json",
    "../../assets/themes/ayu.json",
];

const BRAND_FILES: &[&str] = &[
    "../../assets/brand/irori-mark.svg",
    "../../assets/brand/irori-wordmark.svg",
    "../../assets/brand/settings-sunset.svg",
    "../../packaging/app.irori.Irori-symbolic.svg",
    "../feature-wine/src/wine/layers.svg",
];

const STORE_LOGO_FILES: &[&str] = &[
    "../../assets/brand/stores/steam.svg",
    "../../assets/brand/stores/epicgames.svg",
    "../../assets/brand/stores/gogdotcom.svg",
    "../../assets/brand/stores/itchdotio.svg",
    "../../assets/brand/stores/gamejolt.svg",
    "../../assets/brand/stores/playstation.svg",
    "../../assets/brand/stores/battledotnet.svg",
    "../../assets/brand/stores/ea.svg",
    "../../assets/brand/stores/ubisoft.svg",
    "../../assets/brand/stores/rockstargames.svg",
    "../../assets/brand/stores/retroarch.svg",
    "../../assets/brand/stores/dolphin.svg",
    "../../assets/brand/stores/lutris.svg",
    "../../assets/brand/stores/heroicgameslauncher.svg",
    "../../assets/brand/stores/bottles.svg",
    "../../assets/brand/stores/faugus.svg",
    "../../assets/brand/stores/playnite.svg",
    "../../assets/brand/stores/romm.svg",
    "../../assets/brand/stores/thunderstore.svg",
    "../../assets/brand/stores/gamebanana.svg",
    "../../assets/brand/stores/nexusmods.svg",
    "../../assets/brand/stores/scummvm.svg",
    "../../assets/brand/stores/nuuvem.svg",
    "../../assets/brand/stores/gamersgate.svg",
    "../../assets/brand/stores/gmg.svg",
    "../../assets/brand/stores/fanatical.svg",
    "../../assets/brand/stores/humblebundle.svg",
    "../../assets/brand/stores/indiegala.svg",
    "../../assets/brand/stores/taptap.svg",
    "../../assets/brand/stores/zoomplatform.svg",
    "../../assets/brand/stores/steamgriddb.svg",
    "../../assets/brand/stores/launchbox.svg",
    "../../assets/brand/stores/igdb.svg",
    "../../assets/brand/stores/screenscraper.svg",
];

const SYSTEM_LOGO_IDS: &[&str] = &[
    "32x",
    "3do",
    "3ds",
    "amiga",
    "amstradcpc",
    "apple2gs",
    "arcade",
    "atari2600",
    "atari5200",
    "atari7800",
    "atari800",
    "atarist",
    "c64",
    "cdi",
    "coleco",
    "doom",
    "dos",
    "dreamcast",
    "dreamm",
    "gameandwatch",
    "gamecube",
    "gamegear",
    "gb",
    "gba",
    "gbc",
    "genesis",
    "if",
    "intellivision",
    "jaguar",
    "lynx",
    "model3",
    "msx",
    "n64",
    "naomi",
    "nds",
    "neogeocd",
    "nes",
    "ngp",
    "odyssey2",
    "pc98",
    "pce",
    "pcecd",
    "pcfx",
    "pokemini",
    "ps2",
    "ps3",
    "ps4",
    "ps5",
    "psp",
    "psvita",
    "psx",
    "rpgmaker",
    "saturn",
    "scummvm",
    "segacd",
    "sg1000",
    "sms",
    "snes",
    "switch",
    "switch2",
    "vectrex",
    "virtualboy",
    "vsmile",
    "wii",
    "wiiu",
    "win3x",
    "win9x",
    "wonderswan",
    "x68000",
    "xbox",
    "xbox360",
    "zxspectrum",
];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    compress_locales()?;
    compress_assets()
}

fn compress_assets() -> Result<(), Box<dyn std::error::Error>> {
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").ok_or("OUT_DIR not set")?);
    let dst_dir = out_dir.join("assets");
    fs::create_dir_all(&dst_dir)?;
    let level = if env::var("PROFILE").as_deref() == Ok("release") {
        19
    } else {
        3
    };

    write_bundle(&dst_dir.join("fonts.zst"), FONT_FILES, level)?;
    write_bundle(&dst_dir.join("themes.zst"), THEME_FILES, level)?;
    write_bundle(&dst_dir.join("brand.zst"), BRAND_FILES, level)?;
    write_bundle(&dst_dir.join("store_logos.zst"), STORE_LOGO_FILES, level)?;

    fs::write(
        out_dir.join("system_logo_ids.rs"),
        format!("{SYSTEM_LOGO_IDS:?}"),
    )?;
    let system_paths: Vec<String> = SYSTEM_LOGO_IDS
        .iter()
        .map(|id| format!("../../assets/brand/systems/{id}.svg"))
        .collect();
    let system_refs: Vec<&str> = system_paths.iter().map(String::as_str).collect();
    write_bundle(&dst_dir.join("system_logos.zst"), &system_refs, level)?;

    Ok(())
}

fn write_bundle(dst: &Path, files: &[&str], level: i32) -> Result<(), Box<dyn std::error::Error>> {
    let mut payload = Vec::new();
    payload.extend_from_slice(BUNDLE_MAGIC);
    let count = u32::try_from(files.len())?;
    payload.extend_from_slice(&count.to_le_bytes());
    for &path in files {
        println!("cargo:rerun-if-changed={path}");
        let bytes = fs::read(path).map_err(|e| format!("reading {path}: {e}"))?;
        let len = u32::try_from(bytes.len())?;
        payload.extend_from_slice(&len.to_le_bytes());
        payload.extend_from_slice(&bytes);
    }
    write_compressed(dst, &payload, level)
}

fn compress_locales() -> Result<(), Box<dyn std::error::Error>> {
    compile_locale_dirs(
        LOCALE_DIRS,
        |data, level| Ok(zstd::bulk::compress(data, level)?),
        |data, prefix, level| {
            let mut compressor = zstd::bulk::Compressor::new(level)?;
            Ok(compressor.compress_with_prefix(data, prefix)?)
        },
    )
}

fn write_compressed(
    dst: &Path,
    payload: &[u8],
    level: i32,
) -> Result<(), Box<dyn std::error::Error>> {
    let compressed = zstd::bulk::compress(payload, level)?;
    write_if_changed(dst, &compressed)
}
