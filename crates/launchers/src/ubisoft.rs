//! Ubisoft Connect: products from the client's configuration cache, installs
//! from the registry.
//!
//! The cache file `configurations` is a protobuf-encoded list of records, each
//! holding an install id, a launch id and a YAML document describing the
//! product. Products that can be started have a `root.start_game` section;
//! their name is `root.name`, which is sometimes a key (`l1`) into
//! `localizations.default`. The launcher records an install as
//! `HKEY_LOCAL_MACHINE\SOFTWARE\Ubisoft\Launcher\Installs\<install id>` with
//! `InstallDir`; some products name another registry value in their YAML
//! (`working_directory.register`).
//!
//! Games launch through the client with `uplay://launch/<launch id>/0`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::Context;
use prost::Message;

use crate::yaml::{self, Node};
use crate::{
    InstalledGame, LaunchSpec, Launcher, OwnedArt, OwnedGame, Registry, ScanReport, drive_c,
    folder_name, join_path_case_insensitive, registry, retain_present,
};

/// Base URL for artwork assets referenced by Ubisoft Connect's `configurations`
/// cache.
pub const ASSET_URL_BASE: &str =
    "https://ubistatic3-a.akamaihd.net/orbit/uplay_launcher_3_0/assets/";

/// Where the client keeps its configuration cache, relative to `drive_c` (or
/// `C:\`): the install folder, then, for newer clients, each user's local
/// app data (`users/<name>/AppData/Local/…`).
pub const CONFIGURATIONS: &str =
    "Program Files (x86)/Ubisoft/Ubisoft Game Launcher/cache/configuration/configurations";
/// The per-user cache location, relative to a user's folder under `users/`.
pub const USER_CONFIGURATIONS: &str =
    "AppData/Local/Ubisoft Game Launcher/cache/configuration/configurations";

/// The registry key holding one subkey per installed product.
pub const INSTALLS_KEY: &str = r"SOFTWARE\Ubisoft\Launcher\Installs";
/// Windows Uninstall key prefix where Ubisoft Connect records game titles (`Uplay Install <id>`).
const UNINSTALL_KEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";

/// Names in the cache that are placeholders rather than titles.
const PLACEHOLDER_NAMES: &[&str] = &[
    "",
    "name",
    "gamename",
    "l1",
    "l2",
    "thumbimage",
    "ubisoft game",
];

/// One record of the configuration cache.
#[derive(Clone, PartialEq, prost::Message)]
struct Record {
    #[prost(uint32, tag = "1")]
    install_id: u32,
    #[prost(uint32, tag = "2")]
    launch_id: u32,
    #[prost(bytes = "vec", tag = "3")]
    configuration: Vec<u8>,
}

/// A product the client can start, from the configuration cache.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Product {
    /// The id the registry files the install under.
    pub install_id: u32,
    /// The id `uplay://launch/` takes; the install id when the record has none.
    pub launch_id: u32,
    pub name: String,
    /// The first executable's registry value path for its working folder.
    pub install_dir_register: Option<String>,
    /// The first executable's path relative to the install folder.
    pub executable: Option<String>,
    /// The first executable's registry value path for its full path.
    pub executable_register: Option<String>,
    /// True when the YAML marks this entry as a DLC/ULC rather than a base game.
    pub is_dlc: bool,
    /// True when the YAML binds this entry to another store (Steam, Epic…).
    pub is_third_party: bool,
    /// Product ids listed under `root.addons`, filtered out of standalone owned games.
    pub addon_ids: Vec<u32>,
    /// Artwork URLs resolved from the configuration metadata.
    pub art: OwnedArt,
}

/// Products the client can start, from the bytes of a `configurations` file.
/// Records that don't decode become warnings.
pub fn parse_configurations(bytes: &[u8]) -> (Vec<Product>, Vec<String>) {
    let mut products: Vec<Product> = Vec::new();
    let mut warnings = Vec::new();
    let mut pos = 0;
    while pos < bytes.len() {
        let Some(tag) = read_varint(bytes, &mut pos) else {
            warnings.push(truncated());
            break;
        };
        let (field, wire_type) = (tag >> 3, tag & 7);
        let body = match wire_type {
            0 => read_varint(bytes, &mut pos).map(|_| None),
            1 => skip(bytes, &mut pos, 8).map(|_| None),
            2 => read_varint(bytes, &mut pos)
                .and_then(|len| usize::try_from(len).ok())
                .and_then(|len| skip(bytes, &mut pos, len))
                .map(Some),
            5 => skip(bytes, &mut pos, 4).map(|_| None),
            _ => {
                warnings.push(
                    "Ubisoft Connect's configuration cache has data Irori doesn't understand; \
                     some games may be missing."
                        .to_string(),
                );
                break;
            }
        };
        let Some(body) = body else {
            warnings.push(truncated());
            break;
        };
        let Some(body) = body.filter(|_| field == 1) else {
            continue;
        };
        match Record::decode(body) {
            Ok(record) => {
                if let Some(product) = product_from_record(&record)
                    && !products.iter().any(|p| p.install_id == product.install_id)
                {
                    products.push(product);
                }
            }
            Err(e) => warnings.push(format!(
                "Skipped an unreadable entry in Ubisoft Connect's configuration cache: {e}"
            )),
        }
    }
    (products, warnings)
}

fn truncated() -> String {
    "Ubisoft Connect's configuration cache ends early; some games may be missing.".to_string()
}

fn read_varint(bytes: &[u8], pos: &mut usize) -> Option<u64> {
    let mut value = 0u64;
    for shift in (0..64).step_by(7) {
        let byte = *bytes.get(*pos)?;
        *pos += 1;
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

fn skip<'a>(bytes: &'a [u8], pos: &mut usize, len: usize) -> Option<&'a [u8]> {
    let end = pos.checked_add(len)?;
    let slice = bytes.get(*pos..end)?;
    *pos = end;
    Some(slice)
}

fn product_from_record(record: &Record) -> Option<Product> {
    if record.install_id == 0 {
        return None;
    }
    let text = String::from_utf8_lossy(&record.configuration);
    if !text.contains("start_game") {
        return None;
    }
    let doc = yaml::parse(&text);
    let root = doc.get("root")?;
    root.get("start_game")?;
    let exe = root
        .path(&["start_game", "online", "executables"])
        .or_else(|| root.path(&["start_game", "offline", "executables"]))
        .and_then(Node::first);
    let text_at = |node: Option<&Node>, keys: &[&str]| {
        node.and_then(|n| n.path(keys))
            .and_then(Node::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    Some(Product {
        install_id: record.install_id,
        launch_id: if record.launch_id == 0 {
            record.install_id
        } else {
            record.launch_id
        },
        name: product_name(&doc, root).unwrap_or_else(|| record.install_id.to_string()),
        install_dir_register: text_at(exe, &["working_directory", "register"]),
        executable: text_at(exe, &["path", "relative"]),
        executable_register: text_at(exe, &["path", "register"]),
        is_dlc: is_truthy(root.get("is_ulc")) || is_truthy(root.get("is_dlc")),
        is_third_party: has_third_party_platform(root.get("third_party_platform")),
        addon_ids: parse_addon_ids(root.get("addons")),
        art: product_art(&doc, root),
    })
}

fn is_truthy(node: Option<&Node>) -> bool {
    node.and_then(Node::as_str).is_some_and(|v| {
        let v = v.trim();
        v.eq_ignore_ascii_case("yes") || v.eq_ignore_ascii_case("true") || v == "1"
    })
}

fn has_third_party_platform(node: Option<&Node>) -> bool {
    match node {
        None | Some(Node::Null) => false,
        Some(Node::Scalar(s)) => {
            let s = s.trim();
            !s.is_empty()
                && !s.eq_ignore_ascii_case("none")
                && !s.eq_ignore_ascii_case("null")
                && !s.eq_ignore_ascii_case("false")
                && !s.eq_ignore_ascii_case("no")
        }
        Some(Node::Map(entries)) => !entries.is_empty(),
        Some(Node::Seq(items)) => !items.is_empty(),
    }
}

fn parse_addon_ids(node: Option<&Node>) -> Vec<u32> {
    node.and_then(Node::as_seq)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    item.get("id")
                        .and_then(Node::as_str)
                        .or_else(|| item.as_str())
                        .and_then(|s| s.trim().parse::<u32>().ok())
                })
                .collect()
        })
        .unwrap_or_default()
}

fn product_art(doc: &Node, root: &Node) -> OwnedArt {
    OwnedArt {
        cover: resolve_asset(doc, root, "thumb_image"),
        background: resolve_asset(doc, root, "background_image"),
        logo: resolve_asset(doc, root, "logo_image"),
        icon: resolve_asset(doc, root, "icon_image"),
    }
}

fn resolve_asset(doc: &Node, root: &Node, key: &str) -> Option<String> {
    let raw = root.get(key).and_then(Node::as_str)?.trim();
    if raw.is_empty() {
        return None;
    }
    let resolved = doc
        .path(&["localizations", "default", raw])
        .and_then(Node::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(raw);
    if is_placeholder(resolved) {
        return None;
    }
    if resolved.starts_with("https://") || resolved.starts_with("http://") {
        return Some(resolved.to_string());
    }
    if !resolved.contains('.') || resolved.contains(char::is_whitespace) {
        return None;
    }
    Some(format!(
        "{ASSET_URL_BASE}{}",
        resolved.trim_start_matches('/')
    ))
}

/// `root.name`, resolved through `localizations.default` when it is a key,
/// else the installer's game identifier.
fn product_name(doc: &Node, root: &Node) -> Option<String> {
    let name = root.get("name").and_then(Node::as_str).unwrap_or("").trim();
    let localized = |key: &str| {
        doc.path(&["localizations", "default", key])
            .and_then(Node::as_str)
            .map(str::trim)
            .filter(|s| !is_placeholder(s))
    };
    if !is_placeholder(name) {
        return Some(name.to_string());
    }
    localized(name)
        .or_else(|| {
            root.path(&["installer", "game_identifier"])
                .and_then(Node::as_str)
                .map(str::trim)
                .filter(|s| !is_placeholder(s))
        })
        .map(str::to_string)
}

fn is_placeholder(name: &str) -> bool {
    PLACEHOLDER_NAMES
        .iter()
        .any(|p| p.eq_ignore_ascii_case(name))
}

/// How Ubisoft Connect launches a product.
pub fn launch_spec(launch_id: u32) -> LaunchSpec {
    LaunchSpec::Uri(format!("uplay://launch/{launch_id}/0"))
}

/// How Ubisoft Connect opens its install dialog for a product.
pub fn install_spec(install_id: u32) -> LaunchSpec {
    LaunchSpec::Uri(format!("uplay://install/{install_id}"))
}

/// How Ubisoft Connect opens its uninstall dialog for a product.
pub fn uninstall_spec(install_id: u32) -> LaunchSpec {
    LaunchSpec::Uri(format!("uplay://uninstall/{install_id}"))
}

/// Owned base games from the configuration cache (excluding DLCs/ULCs, entries
/// listed in another product's `addons`, and copies bound to another store).
pub fn owned_games(products: &[Product]) -> Vec<OwnedGame> {
    let addon_ids: HashSet<u32> = products
        .iter()
        .flat_map(|p| p.addon_ids.iter().copied())
        .collect();
    products
        .iter()
        .filter(|p| !p.is_dlc && !p.is_third_party && !addon_ids.contains(&p.install_id))
        .map(|product| OwnedGame {
            launcher: Launcher::Ubisoft,
            id: product.install_id.to_string(),
            title: product.name.clone(),
            art: product.art.clone(),
            install: Some(install_spec(product.install_id)),
            uninstall: Some(uninstall_spec(product.install_id)),
        })
        .collect()
}

/// The products the registry (`HKEY_LOCAL_MACHINE`) records as installed.
pub fn installed_games(products: &[Product], registry: &Registry) -> Vec<InstalledGame> {
    products
        .iter()
        .filter_map(|product| {
            let install_dir = install_dir(product, registry)?;
            let executable = product.executable.clone().or_else(|| {
                product
                    .executable_register
                    .as_deref()
                    .and_then(|path| registry.machine_value_path(path))
                    .map(str::to_string)
            });
            Some(InstalledGame {
                launcher: Launcher::Ubisoft,
                id: product.install_id.to_string(),
                title: product.name.clone(),
                install_dir: PathBuf::from(install_dir),
                executable,
                launch: launch_spec(product.launch_id),
            })
        })
        .collect()
}

fn install_dir<'r>(product: &Product, registry: &'r Registry) -> Option<&'r str> {
    let by_id = |id: u32| registry.machine_string(&format!(r"{INSTALLS_KEY}\{id}"), "InstallDir");
    by_id(product.install_id)
        .or_else(|| (product.launch_id != product.install_id).then(|| by_id(product.launch_id))?)
        .or_else(|| {
            product
                .install_dir_register
                .as_deref()
                .and_then(|path| registry.machine_value_path(path))
        })
        .filter(|dir| !dir.trim().is_empty())
}

/// The Ubisoft Connect games installed in the Wine prefix at `prefix`.
pub fn scan_prefix(prefix: &Path) -> ScanReport {
    let mut warnings = Vec::new();
    let registry = registry::load_machine(prefix, &mut warnings);
    let mut report = scan_drive(&drive_c(prefix), &registry);
    report.warnings.splice(0..0, warnings);
    report
}

/// The Ubisoft Connect games installed on `drive` (`drive_c`, or `C:\`), with
/// `registry` holding `HKEY_LOCAL_MACHINE`.
pub fn scan_drive(drive: &Path, registry: &Registry) -> ScanReport {
    let mut report = ScanReport::default();
    if let Some(path) = newest_configurations(drive) {
        match std::fs::read(&path).with_context(|| format!("Couldn't read {}", path.display())) {
            Ok(bytes) => {
                let (products, warnings) = parse_configurations(&bytes);
                report.warnings.extend(warnings);
                report.games = installed_games(&products, registry);
                report.owned = owned_games(&products);
            }
            Err(e) => report.warnings.push(format!("{e:#}")),
        }
    }
    // Ubisoft Connect 175.4+ replaced plaintext `configurations` with encrypted
    // `configurations.vdat`, so always scan `Launcher\Installs\<id>` as well.
    for sub in registry.machine_subkeys(INSTALLS_KEY) {
        let Ok(install_id) = sub.trim().parse::<u32>() else {
            continue;
        };
        let id = install_id.to_string();
        if report.games.iter().any(|g| g.id == id) {
            continue;
        }
        let Some(install_dir) = registry
            .machine_string(&format!(r"{INSTALLS_KEY}\{sub}"), "InstallDir")
            .map(str::trim)
            .filter(|dir| !dir.is_empty())
        else {
            continue;
        };
        let title = registry
            .machine_string(
                &format!(r"{UNINSTALL_KEY}\Uplay Install {install_id}"),
                "DisplayName",
            )
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .or_else(|| folder_name(install_dir))
            .unwrap_or(&id)
            .to_string();
        report.games.push(InstalledGame {
            launcher: Launcher::Ubisoft,
            id,
            title,
            install_dir: PathBuf::from(install_dir),
            executable: None,
            launch: launch_spec(install_id),
        });
    }
    retain_present(drive, &mut report);
    report
}

/// The most recently written configuration cache, since an updated client
/// moves it to the user's folder and leaves the old one behind.
fn newest_configurations(drive: &Path) -> Option<PathBuf> {
    let mut candidates = vec![join_path_case_insensitive(drive, CONFIGURATIONS)];
    let users_dir = join_path_case_insensitive(drive, "users");
    if let Ok(users) = std::fs::read_dir(users_dir) {
        candidates.extend(
            users
                .flatten()
                .map(|u| join_path_case_insensitive(&u.path(), USER_CONFIGURATIONS)),
        );
    }
    candidates
        .into_iter()
        .filter_map(|p| {
            let meta = std::fs::metadata(&p).ok().filter(|m| m.is_file())?;
            Some((meta.modified().unwrap_or(SystemTime::UNIX_EPOCH), p))
        })
        .max_by_key(|(modified, _)| *modified)
        .map(|(_, p)| p)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::RegValue;

    pub(crate) const FAR_CRY_YAML: &str = "version: 2.0\n\
root:\n\
\tname: l1\n\
\tspace_id: 0a1b2c3d\n\
\tinstaller:\n\
\t\tgame_identifier: Far Cry 5\n\
\tstart_game:\n\
\t\tonline:\n\
\t\t\texecutables:\n\
\t\t\t- path:\n\
\t\t\t\t\t\trelative: bin\\FarCry5.exe\n\
\t\t\t\t\tworking_directory:\n\
\t\t\t\t\t\tregister: HKEY_LOCAL_MACHINE\\SOFTWARE\\Ubisoft\\Launcher\\Installs\\635\\InstallDir\n\
localizations:\n\
\tdefault:\n\
\t\tl1: \"Far Cry® 5\"\n";

    const ORIGINS_YAML: &str = "root:\n  name: Assassin's Creed® Origins\n  start_game:\n    online:\n      executables:\n        - path:\n            register: HKEY_LOCAL_MACHINE\\SOFTWARE\\Ubisoft\\Origins\\ExePath\n          working_directory:\n            register: HKEY_LOCAL_MACHINE\\SOFTWARE\\Ubisoft\\Origins\\GameDir\n";

    const DLC_YAML: &str = "root:\n  name: Season Pass\n  is_dlc: yes\n";

    fn record(install_id: u32, launch_id: u32, yaml: &str) -> Vec<u8> {
        Record {
            install_id,
            launch_id,
            configuration: yaml.as_bytes().to_vec(),
        }
        .encode_to_vec()
    }

    /// A `configurations` file: each record as a length-delimited field 1.
    pub(crate) fn configurations(records: &[Vec<u8>]) -> Vec<u8> {
        let mut out = Vec::new();
        for r in records {
            prost::encoding::encode_key(1, prost::encoding::WireType::LengthDelimited, &mut out);
            prost::encoding::encode_varint(r.len() as u64, &mut out);
            out.extend_from_slice(r);
        }
        out
    }

    pub(crate) fn sample_configurations() -> Vec<u8> {
        configurations(&[
            record(635, 0, FAR_CRY_YAML),
            record(3539, 4923, ORIGINS_YAML),
            record(700, 0, DLC_YAML),
            record(
                800,
                0,
                "root:\n  name: Not Installed\n  start_game:\n    online: {}\n",
            ),
        ])
    }

    #[test]
    fn parses_records_with_start_game() {
        let (products, warnings) = parse_configurations(&sample_configurations());
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(products.len(), 3);

        let far_cry = &products[0];
        assert_eq!(far_cry.install_id, 635);
        assert_eq!(far_cry.launch_id, 635);
        assert_eq!(far_cry.name, "Far Cry® 5");
        assert_eq!(far_cry.executable.as_deref(), Some(r"bin\FarCry5.exe"));
        assert_eq!(
            far_cry.install_dir_register.as_deref(),
            Some(r"HKEY_LOCAL_MACHINE\SOFTWARE\Ubisoft\Launcher\Installs\635\InstallDir")
        );

        let origins = &products[1];
        assert_eq!(origins.launch_id, 4923);
        assert_eq!(origins.name, "Assassin's Creed® Origins");
        assert_eq!(origins.executable, None);

        assert_eq!(products[2].name, "Not Installed");
    }

    #[test]
    fn falls_back_to_the_game_identifier_and_the_id() {
        let yaml = "root:\n  name: GAMENAME\n  installer:\n    game_identifier: Rayman Legends\n  start_game:\n    online: {}\n";
        let (products, _) = parse_configurations(&configurations(&[
            record(1, 0, yaml),
            record(2, 0, "root:\n  start_game: {}\n"),
        ]));
        assert_eq!(products[0].name, "Rayman Legends");
        assert_eq!(products[1].name, "2");
    }

    #[test]
    fn keeps_good_records_when_the_file_is_damaged() {
        let mut bytes = sample_configurations();
        // A record whose body isn't a valid message, then a truncated one.
        bytes.extend_from_slice(&[0x0a, 0x02, 0x08, 0xff]);
        bytes.extend_from_slice(&[0x0a, 0x40, 0x08]);
        let (products, warnings) = parse_configurations(&bytes);
        assert_eq!(products.len(), 3);
        assert_eq!(warnings.len(), 2, "{warnings:?}");
    }

    #[test]
    fn installed_games_come_from_the_registry() {
        let (products, _) = parse_configurations(&sample_configurations());
        let mut registry = Registry::parse(
            "WINE REGISTRY Version 2\n\
             [Software\\\\Wow6432Node\\\\Ubisoft\\\\Launcher\\\\Installs\\\\635] 1\n\
             \"InstallDir\"=\"C:/Program Files (x86)/Ubisoft/Ubisoft Game Launcher/games/Far Cry 5/\"\n",
        );
        registry.insert(
            r"Software\Ubisoft\Origins",
            "GameDir",
            RegValue::String(r"D:\Games\AC Origins".into()),
        );
        registry.insert(
            r"Software\Ubisoft\Origins",
            "ExePath",
            RegValue::String(r"D:\Games\AC Origins\ACOrigins.exe".into()),
        );
        let games = installed_games(&products, &registry);
        assert_eq!(games.len(), 2);

        assert_eq!(games[0].app_name(), "ubisoft:635");
        assert_eq!(
            games[0].install_dir,
            PathBuf::from("C:/Program Files (x86)/Ubisoft/Ubisoft Game Launcher/games/Far Cry 5/")
        );
        assert_eq!(games[0].executable.as_deref(), Some(r"bin\FarCry5.exe"));
        assert_eq!(
            games[0].launch,
            LaunchSpec::Uri("uplay://launch/635/0".into())
        );

        assert_eq!(games[1].id, "3539");
        assert_eq!(games[1].install_dir, PathBuf::from(r"D:\Games\AC Origins"));
        assert_eq!(
            games[1].executable.as_deref(),
            Some(r"D:\Games\AC Origins\ACOrigins.exe")
        );
        assert_eq!(games[1].launch.launcher_args(), ["uplay://launch/4923/0"]);
    }

    #[test]
    fn owned_games_filter_dlcs_addons_and_third_party_copies_and_resolve_art() {
        let base_yaml = "\
version: 2.0
root:
  name: l1
  thumb_image: l2
  background_image: bg_505.jpg
  logo_image: l3
  icon_image: icon_505.ico
  addons:
    - id: 506
  start_game:
    online: {}
localizations:
  default:
    l1: \"Watch Dogs 2\"
    l2: \"cover_505.jpg\"
    l3: \"logo_505.png\"
";
        let addon_yaml = "root:\n  name: Watch Dogs 2 DLC\n  start_game:\n    online: {}\n";
        let ulc_yaml = "root:\n  name: Deluxe Pack\n  is_ulc: yes\n  start_game:\n    online: {}\n";
        let steam_yaml = "\
root:
  name: Far Cry 6 (Steam)
  third_party_platform:
    name: Steam
  start_game:
    online: {}
";
        let bytes = configurations(&[
            record(505, 505, base_yaml),
            record(506, 506, addon_yaml),
            record(507, 507, ulc_yaml),
            record(508, 508, steam_yaml),
        ]);
        let (products, warnings) = parse_configurations(&bytes);
        assert!(warnings.is_empty(), "{warnings:?}");
        let owned = owned_games(&products);
        assert_eq!(owned.len(), 1);

        let wd2 = &owned[0];
        assert_eq!(wd2.app_name(), "ubisoft:505");
        assert_eq!(wd2.title, "Watch Dogs 2");
        assert_eq!(
            wd2.art.cover.as_deref(),
            Some("https://ubistatic3-a.akamaihd.net/orbit/uplay_launcher_3_0/assets/cover_505.jpg")
        );
        assert_eq!(
            wd2.art.background.as_deref(),
            Some("https://ubistatic3-a.akamaihd.net/orbit/uplay_launcher_3_0/assets/bg_505.jpg")
        );
        assert_eq!(
            wd2.art.logo.as_deref(),
            Some("https://ubistatic3-a.akamaihd.net/orbit/uplay_launcher_3_0/assets/logo_505.png")
        );
        assert_eq!(
            wd2.art.icon.as_deref(),
            Some("https://ubistatic3-a.akamaihd.net/orbit/uplay_launcher_3_0/assets/icon_505.ico")
        );
        assert_eq!(
            wd2.install,
            Some(LaunchSpec::Uri("uplay://install/505".into()))
        );
        assert_eq!(
            wd2.uninstall,
            Some(LaunchSpec::Uri("uplay://uninstall/505".into()))
        );
    }

    #[test]
    fn scans_installed_games_from_registry_when_configurations_is_missing() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let drive = tmp.path();
        // Simulate Ubisoft Connect 175.4+: only encrypted configurations.vdat exists.
        let vdat = drive.join(
            "users/steamuser/AppData/Local/Ubisoft Game Launcher/cache/configuration/configurations.vdat",
        );
        std::fs::create_dir_all(vdat.parent().expect("parent")).expect("mkdir");
        std::fs::write(&vdat, b"encrypted-vdat").expect("write");

        let sc_dir = drive.join(
            "Program Files (x86)/Ubisoft/Ubisoft Game Launcher/games/Tom Clancy's Splinter Cell",
        );
        let fc_dir =
            drive.join("Program Files (x86)/Ubisoft/Ubisoft Game Launcher/games/Far Cry 5");
        std::fs::create_dir_all(&sc_dir).expect("mkdir");
        std::fs::create_dir_all(&fc_dir).expect("mkdir");

        let reg = Registry::parse(
            "WINE REGISTRY Version 2\n\
             [Software\\\\Wow6432Node\\\\Ubisoft\\\\Launcher\\\\Installs\\\\109] 1\n\
             \"InstallDir\"=\"C:/Program Files (x86)/Ubisoft/Ubisoft Game Launcher/games/Tom Clancy's Splinter Cell/\"\n\
             [Software\\\\Wow6432Node\\\\Microsoft\\\\Windows\\\\CurrentVersion\\\\Uninstall\\\\Uplay Install 109] 1\n\
             \"DisplayName\"=\"Tom Clancy's Splinter Cell®\"\n\
             [Software\\\\Wow6432Node\\\\Ubisoft\\\\Launcher\\\\Installs\\\\635] 1\n\
             \"InstallDir\"=\"C:/Program Files (x86)/Ubisoft/Ubisoft Game Launcher/games/Far Cry 5/\"\n\
             [Software\\\\Wow6432Node\\\\Ubisoft\\\\Launcher\\\\Installs\\\\999] 1\n\
             \"InstallDir\"=\"C:/Program Files (x86)/Ubisoft/Ubisoft Game Launcher/games/Deleted Game/\"\n",
        );

        let report = scan_drive(drive, &reg);
        assert_eq!(report.games.len(), 2, "{:?}", report.games);
        assert_eq!(report.games[0].app_name(), "ubisoft:109");
        assert_eq!(report.games[0].title, "Tom Clancy's Splinter Cell®");
        assert_eq!(
            report.games[0].launch,
            LaunchSpec::Uri("uplay://launch/109/0".into())
        );
        assert_eq!(report.games[1].app_name(), "ubisoft:635");
        assert_eq!(report.games[1].title, "Far Cry 5");
        // Deleted folder filtered out with a warning by retain_present.
        assert_eq!(report.warnings.len(), 1, "{:?}", report.warnings);
        assert!(report.warnings[0].contains("Deleted Game"));
    }
}
