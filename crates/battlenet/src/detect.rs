// SPDX-License-Identifier: GPL-3.0-or-later
//! Cross-platform local Battle.net installation discovery.
//!
//! Discovers existing installations across:
//! - Windows: `C:\ProgramData\Battle.net\Agent\product.db` and `.build.info` folders;
//! - macOS: `/Users/Shared/Battle.net/Agent/product.db`, `.build.info`, and `.app` bundles;
//! - Linux: `.build.info` / `.product.db` adoption and `product.db` inside Wine/Proton prefixes.

use std::path::{Path, PathBuf};

use irori_tact::bpsv::Table;
use serde::{Deserialize, Serialize};

use crate::classic;
use crate::compat;
use crate::error::{Error, Result, TargetPlatform};
use crate::product_config::{find_case_insensitive, mac_bundle_executable};
use crate::product_db::{self, ProductInstall};
use crate::wow;

/// Standard `.build.info` table filename at the root of a Battle.net game folder.
pub const BUILD_INFO_FILE: &str = ".build.info";

/// Standard per-folder `.product.db` protobuf filename.
pub const LOCAL_PRODUCT_DB_FILE: &str = ".product.db";

/// Relative path of Battle.net Agent's database below `ProgramData` (Windows)
/// or `drive_c/ProgramData` (Wine/Proton).
pub const AGENT_PRODUCT_DB_REL: &str = "Battle.net/Agent/product.db";

/// Default macOS shared path for Battle.net Agent's `product.db`.
pub const MACOS_SHARED_DIR: &str = "/Users/Shared";

/// Maximum parent directories walked upward by [`locate_install_dir`].
const MAX_LOCATE_PARENTS: usize = 2;

/// Non-game Battle.net infrastructure product codes skipped during discovery.
const INFRA_PRODUCTS: &[&str] = &["agent", "bna", "battle.net"];

/// How a local Battle.net installation was discovered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DetectionSource {
    /// Discovered in Battle.net Agent's `product.db` (`ProgramData` or `/Users/Shared`).
    AgentProductDb,
    /// Discovered via `.build.info` at the installation root.
    BuildInfo,
    /// Discovered via per-folder `.product.db`.
    LocalProductDb,
    /// Discovered via a macOS `.app` bundle inside the folder.
    MacAppBundle,
    /// Discovered via classic pre-CASC game files (e.g. `Diablo II.exe` + `d2data.mpq`).
    ClassicFiles,
    /// Discovered via a World of Warcraft variant subfolder (`_retail_`, `_classic_`, etc.).
    WowSubfolder,
}

/// Metadata for a discovered local Battle.net installation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetectedInstall {
    pub product_code: String,
    pub uid: String,
    pub title: String,
    pub install_dir: PathBuf,
    pub version: String,
    pub build_key: String,
    pub cdn_key: String,
    pub tags: String,
    pub region: String,
    pub platform: TargetPlatform,
    pub source: DetectionSource,
    /// Resolved executable or macOS `.app` binary when detectable on disk.
    pub executable: Option<PathBuf>,
}

/// Inspect a single directory for Battle.net installations via `.build.info`
/// (with `.product.db` fallback for unnamed rows or containerless installs).
pub fn detect_install_dir(dir: &Path) -> Result<Vec<DetectedInstall>> {
    let build_info_path = dir.join(BUILD_INFO_FILE);
    if build_info_path.is_file() {
        let text = std::fs::read_to_string(&build_info_path)
            .map_err(|e| Error::io(&build_info_path, e))?;
        let local_code = read_local_product_code(dir);
        let mut installs = parse_build_info_installs(dir, &text, local_code.as_deref())?;
        if installs
            .iter()
            .any(|i| wow::is_wow_product(&i.product_code))
        {
            wow::merge_wow_subfolders(dir, &mut installs);
        }
        return Ok(installs);
    }

    let local_db_path = dir.join(LOCAL_PRODUCT_DB_FILE);
    if local_db_path.is_file() {
        let bytes = product_db::read_bounded_file(&local_db_path)?;
        let record = product_db::decode_local_record(&bytes)?;
        if let Some(found) = install_from_record(
            record,
            dir.to_path_buf(),
            infer_platform_from_dir(dir),
            DetectionSource::LocalProductDb,
        ) {
            let mut installs = vec![found];
            if installs
                .iter()
                .any(|i| wow::is_wow_product(&i.product_code))
            {
                wow::merge_wow_subfolders(dir, &mut installs);
            }
            return Ok(installs);
        }
    }

    let wow_subfolders = wow::detect_subfolders(dir, None);
    if !wow_subfolders.is_empty() {
        return Ok(wow_subfolders);
    }

    if let Some(found) = detect_classic_dir(dir) {
        return Ok(vec![found]);
    }

    Ok(Vec::new())
}

fn detect_classic_dir(dir: &Path) -> Option<DetectedInstall> {
    let d2 = classic::find("d2")?;
    let version = d2.version_in(dir)?;
    let executable = classic::file_in(dir, classic::PROGRAM);
    let has_expansion = classic::expansion_of(d2.product)
        .and_then(|exp| exp.version_in(dir))
        .is_some();
    let title = compat::lookup(d2.product)
        .map(|c| c.title.to_owned())
        .unwrap_or_else(|| d2.title.to_owned());
    let tags = if has_expansion {
        "Windows classic d2lod".to_owned()
    } else {
        "Windows classic".to_owned()
    };
    Some(DetectedInstall {
        product_code: d2.product.to_owned(),
        uid: compat::install_uid(d2.product),
        title,
        install_dir: dir.to_path_buf(),
        version,
        build_key: String::new(),
        cdn_key: String::new(),
        tags,
        region: String::new(),
        platform: TargetPlatform::Windows,
        source: DetectionSource::ClassicFiles,
        executable,
    })
}

/// Like [`detect_install_dir`], but walks up to 2 parent folders so choosing
/// `_retail_` or `x86_64` still locates the installation root.
pub fn locate_install_dir(dir: &Path) -> Result<Vec<DetectedInstall>> {
    for ancestor in dir.ancestors().take(MAX_LOCATE_PARENTS + 1) {
        let found = detect_install_dir(ancestor)?;
        if !found.is_empty() {
            return Ok(found);
        }
    }
    Ok(Vec::new())
}

/// Scan Windows `ProgramData` (e.g. `C:\ProgramData`) for
/// `Battle.net\Agent\product.db`.
pub fn scan_windows_program_data(program_data: &Path) -> Result<Vec<DetectedInstall>> {
    let db_path = find_case_insensitive(program_data, Path::new(AGENT_PRODUCT_DB_REL));
    if !db_path.is_file() {
        return Ok(Vec::new());
    }
    scan_agent_product_db(
        &db_path,
        |raw_path| PathBuf::from(raw_path),
        TargetPlatform::Windows,
    )
}

/// Scan macOS shared directory (e.g. `/Users/Shared`) for
/// `Battle.net/Agent/product.db` and resolve `.app` bundle executables.
pub fn scan_macos_shared(shared_dir: &Path) -> Result<Vec<DetectedInstall>> {
    let db_path = find_case_insensitive(shared_dir, Path::new(AGENT_PRODUCT_DB_REL));
    if !db_path.is_file() {
        return Ok(Vec::new());
    }
    scan_agent_product_db(
        &db_path,
        |raw_path| PathBuf::from(raw_path),
        TargetPlatform::MacOs,
    )
}

/// Scan a Wine or Proton prefix (`<prefix>/drive_c/ProgramData/Battle.net/Agent/product.db`
/// or Proton `<prefix>/pfx/drive_c/ProgramData/Battle.net/Agent/product.db`),
/// translating Windows drive paths (`C:/...`, `Z:/...`) into host filesystem paths.
pub fn scan_wine_prefix(prefix: &Path) -> Result<Vec<DetectedInstall>> {
    let effective = wine_prefix_root(prefix);
    let drive_c = effective.join("drive_c");
    let program_data = find_case_insensitive(&drive_c, Path::new("ProgramData"));
    let db_path = find_case_insensitive(&program_data, Path::new(AGENT_PRODUCT_DB_REL));
    let mut installs = if db_path.is_file() {
        scan_agent_product_db(
            &db_path,
            |raw_path| resolve_wine_path(prefix, raw_path),
            TargetPlatform::Windows,
        )?
    } else {
        Vec::new()
    };
    append_classic_in_roots(&drive_c, &mut installs);
    append_wow_in_roots(&drive_c, &mut installs);
    Ok(installs)
}

fn wine_prefix_root(prefix: &Path) -> PathBuf {
    if prefix.join("drive_c").is_dir() {
        prefix.to_path_buf()
    } else if prefix.join("pfx").join("drive_c").is_dir() {
        prefix.join("pfx")
    } else {
        prefix.to_path_buf()
    }
}

fn append_classic_in_roots(drive_root: &Path, installs: &mut Vec<DetectedInstall>) {
    let Some(d2) = classic::find("d2") else {
        return;
    };
    for rel in [
        format!("Program Files (x86)/{}", d2.folder),
        format!("Program Files/{}", d2.folder),
    ] {
        let candidate = find_case_insensitive(drive_root, Path::new(&rel));
        if candidate.is_dir()
            && let Some(found) = detect_classic_dir(&candidate)
            && !installs.iter().any(|existing| {
                existing.product_code == found.product_code
                    && existing.install_dir == found.install_dir
            })
        {
            installs.push(found);
        }
    }
}

fn append_wow_in_roots(drive_root: &Path, installs: &mut Vec<DetectedInstall>) {
    for rel in [
        "Program Files (x86)/World of Warcraft",
        "Program Files/World of Warcraft",
    ] {
        let candidate = find_case_insensitive(drive_root, Path::new(rel));
        if !candidate.is_dir() {
            continue;
        }
        let Ok(found) = detect_install_dir(&candidate) else {
            continue;
        };
        for item in found {
            if !installs.iter().any(|existing| {
                existing
                    .product_code
                    .eq_ignore_ascii_case(&item.product_code)
                    && existing.install_dir == item.install_dir
            }) {
                installs.push(item);
            }
        }
    }
}

fn expand_agent_wow_roots(installs: &mut Vec<DetectedInstall>) {
    let mut wow_roots: Vec<PathBuf> = Vec::new();
    for item in installs.iter() {
        if wow::is_wow_product(&item.product_code)
            && item.install_dir.is_dir()
            && !wow_roots.contains(&item.install_dir)
        {
            wow_roots.push(item.install_dir.clone());
        }
    }
    for root in wow_roots {
        let build_info_path = root.join(BUILD_INFO_FILE);
        if build_info_path.is_file()
            && let Ok(text) = std::fs::read_to_string(&build_info_path)
            && let Ok(rows) = parse_build_info_installs(&root, &text, None)
        {
            for row in rows {
                if !wow::is_wow_product(&row.product_code)
                    || row.executable.is_none()
                    || installs.iter().any(|existing| {
                        existing
                            .product_code
                            .eq_ignore_ascii_case(&row.product_code)
                    })
                {
                    continue;
                }
                installs.push(row);
            }
        }
        wow::merge_wow_subfolders(&root, installs);
    }
}

/// Scan a specific Battle.net Agent `product.db` file with a caller-supplied
/// install-path resolver.
pub fn scan_agent_product_db(
    db_path: &Path,
    resolve_path: impl Fn(&str) -> PathBuf,
    default_platform: TargetPlatform,
) -> Result<Vec<DetectedInstall>> {
    let bytes = product_db::read_bounded_file(db_path)?;
    let db = product_db::decode_agent_db(&bytes)?;
    let mut installs = Vec::new();
    for record in db.product_installs {
        let raw_dir = record
            .settings
            .as_ref()
            .map(|s| s.install_path.trim())
            .unwrap_or_default();
        if raw_dir.is_empty() {
            continue;
        }
        let install_dir = resolve_path(raw_dir);
        if let Some(found) = install_from_record(
            record,
            install_dir,
            default_platform,
            DetectionSource::AgentProductDb,
        ) && !installs.iter().any(|existing: &DetectedInstall| {
            existing.product_code == found.product_code && existing.install_dir == found.install_dir
        }) {
            installs.push(found);
        }
    }
    expand_agent_wow_roots(&mut installs);
    Ok(installs)
}

/// Discover Battle.net installations in standard host OS locations.
///
/// Missing directories are ignored cleanly; unreadable databases are logged via `tracing::warn!`.
pub fn discover_host_installs() -> Vec<DetectedInstall> {
    #[cfg(target_os = "windows")]
    {
        let program_data = std::env::var_os("PROGRAMDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"));
        match scan_windows_program_data(&program_data) {
            Ok(found) => found,
            Err(err) => {
                tracing::warn!("failed scanning Windows Battle.net product.db: {err}");
                Vec::new()
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        match scan_macos_shared(Path::new(MACOS_SHARED_DIR)) {
            Ok(found) => found,
            Err(err) => {
                tracing::warn!("failed scanning macOS Battle.net product.db: {err}");
                Vec::new()
            }
        }
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        Vec::new()
    }
}

/// Find macOS `.app` bundles directly inside `dir` (or one subfolder deep, e.g. `_retail_`),
/// returning `(bundle_path, resolved_macho_executable)`.
pub fn find_mac_app_bundles(dir: &Path) -> Vec<(PathBuf, Option<PathBuf>)> {
    let mut bundles = Vec::new();
    collect_app_bundles(dir, 1, &mut bundles);
    bundles
}

fn collect_app_bundles(dir: &Path, depth_left: usize, out: &mut Vec<(PathBuf, Option<PathBuf>)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
        {
            let exe = mac_bundle_executable(&path);
            out.push((path, exe));
        } else if depth_left > 0 {
            collect_app_bundles(&path, depth_left - 1, out);
        }
    }
}

fn parse_build_info_installs(
    dir: &Path,
    text: &str,
    local_product_code: Option<&str>,
) -> Result<Vec<DetectedInstall>> {
    let table = Table::parse(text)?;
    let mut installs = Vec::new();
    for row in table.rows() {
        let mut product_code = row.get("Product").unwrap_or_default().trim().to_owned();
        let cdn_path = row.get("CDN Path").unwrap_or_default().trim();
        if product_code.is_empty() {
            product_code = local_product_code
                .map(str::to_owned)
                .or_else(|| cdn_family(cdn_path).map(str::to_owned))
                .unwrap_or_default();
        }
        if product_code.is_empty() || is_infra_product(&product_code) {
            continue;
        }
        let tags = row.get("Tags").unwrap_or_default().to_owned();
        let platform =
            infer_platform_from_tags(&tags).unwrap_or_else(|| infer_platform_from_dir(dir));
        let executable = if wow::is_wow_product(&product_code) {
            wow::find_variant_executable(dir, &product_code, platform)
        } else if platform == TargetPlatform::MacOs {
            find_mac_app_bundles(dir)
                .into_iter()
                .find_map(|(bundle, exe)| exe.or(Some(bundle)))
        } else {
            None
        };
        let title = compat::lookup(&product_code)
            .map(|c| c.title.to_owned())
            .or_else(|| dir.file_name().and_then(|n| n.to_str()).map(str::to_owned))
            .unwrap_or_else(|| product_code.clone());
        let uid = compat::install_uid(&product_code);
        let candidate = DetectedInstall {
            product_code: product_code.clone(),
            uid,
            title,
            install_dir: dir.to_path_buf(),
            version: row.get("Version").unwrap_or_default().to_owned(),
            build_key: row.get("Build Key").unwrap_or_default().to_owned(),
            cdn_key: row.get("CDN Key").unwrap_or_default().to_owned(),
            tags,
            region: row.get("Branch").unwrap_or_default().to_owned(),
            platform,
            source: DetectionSource::BuildInfo,
            executable,
        };
        let active = row.get("Active") == Some("1");
        if let Some(pos) = installs
            .iter()
            .position(|existing: &DetectedInstall| existing.product_code == product_code)
        {
            if active && let Some(slot) = installs.get_mut(pos) {
                *slot = candidate;
            }
        } else {
            installs.push(candidate);
        }
    }
    Ok(installs)
}

fn install_from_record(
    record: ProductInstall,
    install_dir: PathBuf,
    default_platform: TargetPlatform,
    source: DetectionSource,
) -> Option<DetectedInstall> {
    let code = record.product_code.trim();
    if code.is_empty() || is_infra_product(code) {
        return None;
    }
    let base = record
        .cached_product_state
        .and_then(|s| s.base_product_state)
        .unwrap_or_default();
    if !base.installed || !base.playable {
        return None;
    }
    let uid = if record.uid.trim().is_empty() {
        compat::install_uid(code)
    } else {
        record.uid.trim().to_owned()
    };
    let title = compat::lookup(code)
        .or_else(|| compat::lookup(&uid))
        .map(|c| c.title.to_owned())
        .or_else(|| {
            install_dir
                .file_name()
                .and_then(|n| n.to_str())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| code.to_owned());
    let platform = infer_platform_from_tags(&base.active_tag_string).unwrap_or(default_platform);
    let executable = if wow::is_wow_product(code) && install_dir.is_dir() {
        wow::find_variant_executable(&install_dir, code, platform)
    } else if platform == TargetPlatform::MacOs && install_dir.is_dir() {
        find_mac_app_bundles(&install_dir)
            .into_iter()
            .find_map(|(bundle, exe)| exe.or(Some(bundle)))
    } else {
        None
    };
    let build_key = if !base.installed_build_key.is_empty() {
        base.installed_build_key
    } else {
        base.active_build_key
    };
    Some(DetectedInstall {
        product_code: code.to_owned(),
        uid,
        title,
        install_dir,
        version: base.current_version_str,
        build_key,
        cdn_key: String::new(),
        tags: base.active_tag_string,
        region: record.settings.map(|s| s.play_region).unwrap_or_default(),
        platform,
        source,
        executable,
    })
}

fn read_local_product_code(dir: &Path) -> Option<String> {
    let path = dir.join(LOCAL_PRODUCT_DB_FILE);
    let bytes = product_db::read_bounded_file(&path).ok()?;
    let record = product_db::decode_local_record(&bytes).ok()?;
    let code = record.product_code.trim();
    if !code.is_empty() {
        return Some(code.to_owned());
    }
    let uid = record.uid.trim();
    (!uid.is_empty()).then(|| uid.to_owned())
}

fn resolve_wine_path(prefix: &Path, raw: &str) -> PathBuf {
    let effective = wine_prefix_root(prefix);
    let normalized = raw.replace('\\', "/");
    let mut chars = normalized.chars();
    let drive = chars.next();
    let colon = chars.next();
    if let (Some(letter), Some(':')) = (drive, colon)
        && letter.is_ascii_alphabetic()
    {
        let rest = chars.as_str().trim_start_matches('/');
        if letter.eq_ignore_ascii_case(&'z') {
            return PathBuf::from(format!("/{rest}"));
        }
        if letter.eq_ignore_ascii_case(&'c') {
            return find_case_insensitive(&effective.join("drive_c"), Path::new(rest));
        }
        let dos_drive = effective
            .join("dosdevices")
            .join(format!("{}:", letter.to_ascii_lowercase()));
        return find_case_insensitive(&dos_drive, Path::new(rest));
    }
    PathBuf::from(normalized)
}

fn infer_platform_from_tags(tags: &str) -> Option<TargetPlatform> {
    for token in tags.split([' ', ':']) {
        let plain = token.trim_end_matches('?');
        if plain.eq_ignore_ascii_case("OSX") || plain.eq_ignore_ascii_case("Mac") {
            return Some(TargetPlatform::MacOs);
        }
        if plain.eq_ignore_ascii_case("Windows") || plain.eq_ignore_ascii_case("Win") {
            return Some(TargetPlatform::Windows);
        }
    }
    None
}

fn infer_platform_from_dir(dir: &Path) -> TargetPlatform {
    if !find_mac_app_bundles(dir).is_empty() {
        TargetPlatform::MacOs
    } else {
        TargetPlatform::Windows
    }
}

fn cdn_family(cdn_path: &str) -> Option<&str> {
    cdn_path.rsplit('/').next().filter(|s| !s.is_empty())
}

fn is_infra_product(code: &str) -> bool {
    INFRA_PRODUCTS.iter().any(|p| p.eq_ignore_ascii_case(code))
}

#[cfg(test)]
mod tests {
    use prost::Message as _;

    use super::*;
    use crate::product_db::{AgentDatabase, BaseProductState, CachedProductState, UserSettings};

    fn make_record(uid: &str, code: &str, path: &str, tags: &str) -> ProductInstall {
        ProductInstall {
            uid: uid.into(),
            product_code: code.into(),
            settings: Some(UserSettings {
                install_path: path.into(),
                play_region: "us".into(),
                language_setting_type: 0,
                selected_text_language: String::new(),
                selected_speech_language: String::new(),
                languages: Vec::new(),
                branch: String::new(),
            }),
            cached_product_state: Some(CachedProductState {
                base_product_state: Some(BaseProductState {
                    installed: true,
                    playable: true,
                    update_complete: true,
                    current_version_str: "1.2.3".into(),
                    active_build_key: "aaaa".into(),
                    installed_build_key: "aaaa".into(),
                    active_tag_string: tags.into(),
                }),
            }),
        }
    }

    #[test]
    fn scans_windows_program_data_product_db() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let agent_dir = tmp.path().join("Battle.net/Agent");
        std::fs::create_dir_all(&agent_dir).expect("mkdir");
        let db = AgentDatabase {
            product_installs: vec![
                make_record(
                    "battle.net",
                    "bna",
                    r"C:\Program Files (x86)\Battle.net",
                    "",
                ),
                make_record(
                    "prometheus",
                    "pro",
                    r"C:\Games\Overwatch",
                    "Windows x86_64 enUS",
                ),
            ],
        };
        std::fs::write(agent_dir.join("product.db"), db.encode_to_vec()).expect("write");

        let found = scan_windows_program_data(tmp.path()).expect("scan");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].product_code, "pro");
        assert_eq!(found[0].title, "Overwatch 2");
        assert_eq!(found[0].platform, TargetPlatform::Windows);
        assert_eq!(found[0].source, DetectionSource::AgentProductDb);
    }

    #[test]
    fn scans_macos_shared_and_resolves_app_bundle() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let agent_dir = tmp.path().join("Battle.net/Agent");
        let game_dir = tmp.path().join("Games/World of Warcraft");
        let app_macos = game_dir.join("_retail_/World of Warcraft.app/Contents/MacOS");
        std::fs::create_dir_all(&agent_dir).expect("mkdir agent");
        std::fs::create_dir_all(&app_macos).expect("mkdir app");
        let exe = app_macos.join("World of Warcraft");
        std::fs::write(&exe, b"macho").expect("exe");

        let db = AgentDatabase {
            product_installs: vec![make_record(
                "wow",
                "wow",
                game_dir.to_str().expect("utf8 path"),
                "OSX arm64 enUS",
            )],
        };
        std::fs::write(agent_dir.join("product.db"), db.encode_to_vec()).expect("write");

        let found = scan_macos_shared(tmp.path()).expect("scan macos");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].product_code, "wow");
        assert_eq!(found[0].platform, TargetPlatform::MacOs);
        assert_eq!(found[0].executable.as_deref(), Some(exe.as_path()));
    }

    #[test]
    fn scans_linux_wine_prefix_and_adopts_build_info() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let prefix = tmp.path().join("prefix");
        let agent_dir = prefix.join("drive_c/ProgramData/Battle.net/Agent");
        let d3_dir = prefix.join("drive_c/Games/Diablo III");
        std::fs::create_dir_all(&agent_dir).expect("mkdir agent");
        std::fs::create_dir_all(&d3_dir).expect("mkdir d3");

        let db = AgentDatabase {
            product_installs: vec![make_record(
                "diablo3",
                "d3",
                r"C:\Games\Diablo III",
                "Windows x86_64 enUS",
            )],
        };
        std::fs::write(agent_dir.join("product.db"), db.encode_to_vec()).expect("write");

        let prefix_found = scan_wine_prefix(&prefix).expect("scan wine");
        assert_eq!(prefix_found.len(), 1);
        assert_eq!(prefix_found[0].product_code, "d3");
        assert_eq!(prefix_found[0].install_dir, d3_dir);

        // Also test `.build.info` adoption from a nested subfolder.
        let nested = d3_dir.join("x64");
        std::fs::create_dir_all(&nested).expect("mkdir nested");
        std::fs::write(
            d3_dir.join(BUILD_INFO_FILE),
            "Branch!STRING:0|Active!DEC:1|Build Key!HEX:16|CDN Key!HEX:16|CDN Path!STRING:0|Tags!STRING:0|Version!STRING:0|Product!STRING:0\nus|1|aaaa|bbbb|tpr/d3|Windows enUS|2.7.7|d3\n",
        )
        .expect("write build.info");

        let adopted = locate_install_dir(&nested).expect("locate");
        assert_eq!(adopted.len(), 1);
        assert_eq!(adopted[0].install_dir, d3_dir);
        assert_eq!(adopted[0].version, "2.7.7");
        assert_eq!(adopted[0].source, DetectionSource::BuildInfo);
    }

    #[test]
    fn detects_classic_diablo_ii_in_dir_and_wine_prefix() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let prefix = tmp.path().join("prefix");
        let d2_dir = prefix.join("drive_c/Program Files (x86)/Diablo II");
        std::fs::create_dir_all(&d2_dir).expect("mkdir d2");
        std::fs::write(d2_dir.join("D2DATA.MPQ"), b"data").expect("d2data");
        std::fs::write(d2_dir.join("Diablo II.exe"), b"exe").expect("exe");
        let mut game_exe = b"MZ......".to_vec();
        game_exe.extend(0xfeef_04bd_u32.to_le_bytes());
        for half in [0u16, 1, 14, 1, 71, 3] {
            game_exe.extend(half.to_le_bytes());
        }
        std::fs::write(d2_dir.join("Game.exe"), game_exe).expect("game.exe");

        let found = detect_install_dir(&d2_dir).expect("detect d2");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].product_code, "d2");
        assert_eq!(found[0].title, "Diablo II");
        assert_eq!(found[0].version, "1.14.3.71");
        assert_eq!(found[0].source, DetectionSource::ClassicFiles);
        assert_eq!(
            found[0].executable.as_deref(),
            Some(d2_dir.join("Diablo II.exe").as_path())
        );
        assert!(!found[0].tags.contains("d2lod"));

        std::fs::write(d2_dir.join("d2exp.mpq"), b"exp").expect("d2exp");
        let wine_found = scan_wine_prefix(&prefix).expect("scan wine");
        assert_eq!(wine_found.len(), 1);
        assert_eq!(wine_found[0].product_code, "d2");
        assert!(wine_found[0].tags.contains("d2lod"));
    }

    #[test]
    fn scans_proton_pfx_drive_c_layout() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let proton_prefix = tmp.path().join("compatdata/12345");
        let agent_dir = proton_prefix.join("pfx/drive_c/ProgramData/Battle.net/Agent");
        let fenris_dir = proton_prefix.join("pfx/drive_c/Games/Diablo IV");
        std::fs::create_dir_all(&agent_dir).expect("mkdir agent");
        std::fs::create_dir_all(&fenris_dir).expect("mkdir fenris");

        let db = AgentDatabase {
            product_installs: vec![make_record(
                "fenris",
                "fenris",
                r"C:\Games\Diablo IV",
                "Windows x86_64 enUS",
            )],
        };
        std::fs::write(agent_dir.join("product.db"), db.encode_to_vec()).expect("write");

        let found = scan_wine_prefix(&proton_prefix).expect("scan proton prefix");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].product_code, "fenris");
        assert_eq!(found[0].install_dir, fenris_dir);
    }
}
