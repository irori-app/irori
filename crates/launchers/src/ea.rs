//! EA app: installed games from each game folder's `__Installer/installerdata.xml`.
//!
//! The EA app (and Origin before it) writes a manifest into every game it
//! installs: its content ids (offer ids), its title per locale and its
//! runtime launchers (the game's programs, often written as
//! `[HKEY_…\Install Dir]Game\Launcher.exe`). Games live in one folder per
//! game under the library folders in [`GAME_DIRS`].
//!
//! Games launch through the client with
//! `origin2://game/launch?offerIds=<ids>&autoDownload=1`.
//!
//! Only installed games can be listed. The EA app keeps what an account
//! owns in its encrypted installation state (`ProgramData/EA Desktop/<hash>/IS`,
//! a key derived from the machine) and behind EA's own private GraphQL
//! service, which takes the EA app's client identity and the user's token.
//! EA publishes no API or readable file for other programs, so Irori neither
//! decrypts that file nor calls that service; the Stores page says so.

use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use quick_xml::events::Event;
use quick_xml::{Reader, XmlVersion};

use crate::{
    InstalledGame, LaunchSpec, Launcher, Registry, ScanReport, drive_c, folder_name,
    join_path_case_insensitive, registry, resolve_windows_path, retain_present,
};

/// Registry key holding EA game entries (`Install Dir`).
const EA_GAMES_KEY: &str = r"SOFTWARE\EA Games";
/// Windows Uninstall key holding EA titles installed to custom locations.
const UNINSTALL_KEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";

/// Library folders holding one folder per game, relative to `drive_c` (or
/// `C:\`): the EA app's default, then Origin's.
pub const GAME_DIRS: &[&str] = &["Program Files/EA Games", "Program Files (x86)/Origin Games"];

/// The manifest inside a game's folder.
pub const INSTALLER_DATA: &str = "__Installer/installerdata.xml";

/// The locale whose title Irori prefers when the manifest has several.
const PREFERRED_LOCALE: &str = "en_US";

/// How the EA app launches a game with these content ids.
pub fn launch_spec(content_ids: &[String]) -> LaunchSpec {
    LaunchSpec::Uri(format!(
        "origin2://game/launch?offerIds={}&autoDownload=1",
        content_ids.join(",")
    ))
}

/// The game an `installerdata.xml` describes; `install_dir` is the game's
/// folder as a Windows path.
pub fn parse_installer_data(bytes: &[u8], install_dir: PathBuf) -> anyhow::Result<InstalledGame> {
    let text = decode_text(bytes);
    let mut reader = Reader::from_str(&text);
    let mut stack: Vec<String> = Vec::new();
    let mut current_locale: Option<String> = None;
    let mut text_buf = String::new();

    let mut content_ids: Vec<String> = Vec::new();
    let mut titles: Vec<(Option<String>, String)> = Vec::new();
    // (file path, is trial) per runtime launcher.
    let mut launchers: Vec<(String, bool)> = Vec::new();
    let mut launcher_path = String::new();
    let mut launcher_trial = false;

    loop {
        let event = reader
            .read_event()
            .context("The EA game's installerdata.xml isn't valid XML")?;
        match event {
            Event::Start(e) => {
                let name = e.local_name().as_ref().to_string();
                if name == "gameTitle" {
                    current_locale = e.try_get_attribute("locale").ok().flatten().and_then(|a| {
                        a.normalized_value(XmlVersion::Implicit1_0)
                            .ok()
                            .map(|v| v.into_owned())
                    });
                }
                if name == "launcher" {
                    launcher_path.clear();
                    launcher_trial = false;
                }
                stack.push(name);
                text_buf.clear();
            }
            Event::Text(t) => text_buf.push_str(&t.xml10_content()),
            Event::CData(t) => text_buf.push_str(t.as_ref()),
            Event::GeneralRef(r) => {
                if let Ok(Some(c)) = r.resolve_char_ref() {
                    text_buf.push(c);
                } else {
                    let entity = format!("&{};", r.xml10_content());
                    if let Ok(resolved) = quick_xml::escape::unescape(&entity) {
                        text_buf.push_str(&resolved);
                    }
                }
            }
            Event::End(_) => {
                let name = stack.pop().unwrap_or_default();
                let parent = stack.last().map(String::as_str).unwrap_or("");
                let value = text_buf.trim().to_string();
                match (parent, name.as_str()) {
                    ("contentIDs", "contentID")
                        if !value.is_empty() && !content_ids.contains(&value) =>
                    {
                        content_ids.push(value);
                    }
                    ("gameTitles", "gameTitle") if !value.is_empty() => {
                        titles.push((current_locale.take(), value));
                    }
                    ("launcher", "filePath") => launcher_path = value,
                    ("launcher", "trial") => launcher_trial = value == "1",
                    (_, "launcher") if !launcher_path.is_empty() => {
                        launchers.push((std::mem::take(&mut launcher_path), launcher_trial));
                    }
                    _ => {}
                }
                text_buf.clear();
            }
            Event::Eof => break,
            _ => {}
        }
    }

    if content_ids.is_empty() {
        bail!("The EA game's installerdata.xml lists no content ids");
    }
    let title = titles
        .iter()
        .find(|(locale, _)| {
            locale
                .as_deref()
                .is_some_and(|l| l.eq_ignore_ascii_case(PREFERRED_LOCALE))
        })
        .or_else(|| titles.first())
        .map(|(_, t)| t.clone())
        .or_else(|| folder_name(&install_dir.to_string_lossy()).map(str::to_string))
        .unwrap_or_else(|| content_ids[0].clone());
    let executable = launchers
        .iter()
        .find(|(_, trial)| !trial)
        .or_else(|| launchers.first())
        .map(|(path, _)| strip_registry_placeholder(path));

    Ok(InstalledGame {
        launcher: Launcher::EaApp,
        id: content_ids[0].clone(),
        title,
        install_dir,
        executable,
        launch: launch_spec(&content_ids),
    })
}

/// Manifests are UTF-8, but old Origin ones may be UTF-16 with a byte-order mark.
pub(crate) fn decode_text(bytes: &[u8]) -> String {
    let utf16 = |bytes: &[u8], from: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|c| from(*c)).collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xff, 0xfe, rest @ ..] => utf16(rest, u16::from_le_bytes),
        [0xfe, 0xff, rest @ ..] => utf16(rest, u16::from_be_bytes),
        [0xef, 0xbb, 0xbf, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

/// `[HKEY_…\Install Dir]Game\x.exe` → `Game\x.exe`: the registry value is the
/// game's own folder, which Irori already knows.
fn strip_registry_placeholder(path: &str) -> String {
    match path.strip_prefix('[').and_then(|rest| rest.split_once(']')) {
        Some((_, relative)) => relative.trim_start_matches(['\\', '/']).to_string(),
        None => path.to_string(),
    }
}

/// The EA app games installed in the Wine prefix at `prefix`.
pub fn scan_prefix(prefix: &Path) -> ScanReport {
    let mut warnings = Vec::new();
    let registry = registry::load_machine(prefix, &mut warnings);
    let mut report = scan_with_registry(Some(prefix), &drive_c(prefix), &registry);
    report.warnings.splice(0..0, warnings);
    report
}

/// The EA app games installed on `drive` (`drive_c`, or `C:\`).
pub fn scan_drive(drive: &Path) -> ScanReport {
    scan_with_registry(None, drive, &Registry::new())
}

/// The EA app games installed on `drive`, also checking `registry` for games
/// installed outside the two default directories.
pub(crate) fn scan_drive_with_registry(drive: &Path, registry: &Registry) -> ScanReport {
    scan_with_registry(None, drive, registry)
}

/// Scans the default EA/Origin directories and any custom folders listed in
/// `registry` (resolving non-`C:` Wine drives through `prefix/dosdevices/`).
pub(crate) fn scan_with_registry(
    prefix: Option<&Path>,
    drive: &Path,
    registry: &Registry,
) -> ScanReport {
    let mut report = ScanReport::default();
    let mut scan_game_folder = |folder_path: &Path, windows_dir: &str| {
        let manifest = join_path_case_insensitive(folder_path, INSTALLER_DATA);
        if !manifest.is_file() {
            return;
        }
        let result = std::fs::read(&manifest)
            .with_context(|| format!("Couldn't read {}", manifest.display()))
            .and_then(|bytes| parse_installer_data(&bytes, PathBuf::from(windows_dir)))
            .with_context(|| format!("Skipped the EA game in {windows_dir}"));
        match result {
            Ok(game) if report.games.iter().any(|g| g.id == game.id) => {}
            Ok(game) => report.games.push(game),
            Err(e) => report.warnings.push(format!("{e:#}")),
        }
    };

    for dir in GAME_DIRS {
        let base = join_path_case_insensitive(drive, dir);
        let Ok(entries) = std::fs::read_dir(&base) else {
            continue;
        };
        let mut folders: Vec<_> = entries.flatten().map(|e| e.file_name()).collect();
        folders.sort();
        for folder in folders {
            let windows_dir = format!(
                "C:\\{}\\{}",
                dir.replace('/', "\\"),
                folder.to_string_lossy()
            );
            scan_game_folder(&base.join(&folder), &windows_dir);
        }
    }

    for windows_dir in registry_install_dirs(registry) {
        let trimmed = windows_dir.trim_end_matches(['\\', '/']);
        if let Some(resolved) = resolve_windows_path(prefix, drive, trimmed)
            && resolved.is_dir()
        {
            scan_game_folder(&resolved, trimmed);
        }
    }

    retain_present(drive, &mut report);
    report
}

fn registry_install_dirs(registry: &Registry) -> Vec<String> {
    let mut dirs = Vec::new();
    let mut push = |raw: &str| {
        let dir = raw.trim().trim_matches('"').trim_end_matches(['\\', '/']);
        if !dir.is_empty() && !dirs.iter().any(|d: &String| d.eq_ignore_ascii_case(dir)) {
            dirs.push(dir.to_string());
        }
    };
    for sub in registry.machine_subkeys(EA_GAMES_KEY) {
        if let Some(dir) = registry.machine_string(&format!(r"{EA_GAMES_KEY}\{sub}"), "Install Dir")
        {
            push(dir);
        }
    }
    for sub in registry.machine_subkeys(UNINSTALL_KEY) {
        let key = format!(r"{UNINSTALL_KEY}\{sub}");
        let is_ea = registry
            .machine_string(&key, "Publisher")
            .is_some_and(|p| p.to_ascii_lowercase().contains("electronic arts"));
        if is_ea && let Some(dir) = registry.machine_string(&key, "InstallLocation") {
            push(dir);
        }
    }
    dirs
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) const SAMPLE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<DiPManifest version="4.0">
  <buildMetaData>
    <featureFlags autoUpdateEnabled="1"/>
  </buildMetaData>
  <contentIDs>
    <contentID>71171</contentID>
    <contentID>1026023</contentID>
    <contentID>71171</contentID>
  </contentIDs>
  <gameTitles>
    <gameTitle locale="de_DE">Mass Effect™ Legendary Edition (DE)</gameTitle>
    <gameTitle locale="en_US">Mass Effect™ Legendary Edition &amp; More</gameTitle>
  </gameTitles>
  <runtime>
    <launcher uid="trial">
      <filePath>[HKEY_LOCAL_MACHINE\SOFTWARE\BioWare\Mass Effect Legendary Edition\Install Dir]Game\Trial.exe</filePath>
      <trial>1</trial>
    </launcher>
    <launcher uid="full">
      <filePath>[HKEY_LOCAL_MACHINE\SOFTWARE\BioWare\Mass Effect Legendary Edition\Install Dir]Game\Launcher\MassEffectLauncher.exe</filePath>
      <parameters></parameters>
      <name locale="en_US">Mass Effect Legendary Edition</name>
      <trial>0</trial>
    </launcher>
  </runtime>
</DiPManifest>
"#;

    #[test]
    fn parses_ids_title_and_launcher() {
        let dir = PathBuf::from(r"C:\Program Files\EA Games\Mass Effect Legendary Edition");
        let game = parse_installer_data(SAMPLE.as_bytes(), dir.clone()).expect("parse");
        assert_eq!(game.app_name(), "ea:71171");
        assert_eq!(game.title, "Mass Effect™ Legendary Edition & More");
        assert_eq!(game.install_dir, dir);
        assert_eq!(
            game.executable.as_deref(),
            Some(r"Game\Launcher\MassEffectLauncher.exe")
        );
        assert_eq!(
            game.launch,
            LaunchSpec::Uri("origin2://game/launch?offerIds=71171,1026023&autoDownload=1".into())
        );
    }

    #[test]
    fn reads_utf16_and_falls_back_to_the_folder_name() {
        let xml =
            "<DiPManifest><contentIDs><contentID>OFB-EAST:1</contentID></contentIDs></DiPManifest>";
        let mut bytes = vec![0xff, 0xfe];
        bytes.extend(xml.encode_utf16().flat_map(u16::to_le_bytes));
        let game = parse_installer_data(
            &bytes,
            PathBuf::from(r"C:\Program Files\EA Games\Old Game\"),
        )
        .expect("parse");
        assert_eq!(game.id, "OFB-EAST:1");
        assert_eq!(game.title, "Old Game");
        assert_eq!(game.executable, None);
    }

    #[test]
    fn rejects_manifests_without_ids_or_broken_xml() {
        assert!(parse_installer_data(b"<DiPManifest/>", PathBuf::new()).is_err());
        assert!(parse_installer_data(b"<a><contentIDs></b>", PathBuf::new()).is_err());
    }

    #[test]
    fn scans_custom_folders_from_registry_and_deduplicates() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let prefix = tmp.path().join("pfx");
        let drive = drive_c(&prefix);

        let custom = drive.join("Games/CustomEA/Mass Effect LE");
        std::fs::create_dir_all(custom.join("__Installer")).expect("mkdir");
        std::fs::write(custom.join(INSTALLER_DATA), SAMPLE.as_bytes()).expect("write");

        let reg = r#"WINE REGISTRY Version 2
[Software\\Wow6432Node\\EA Games\\Mass Effect LE] 1
"Install Dir"="C:\\Games\\CustomEA\\Mass Effect LE\\"

[Software\\Wow6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\EAApp] 1
"Publisher"="Electronic Arts"
"InstallLocation"="C:\\Program Files\\Electronic Arts\\EA Desktop"
"#;
        std::fs::write(prefix.join(registry::SYSTEM_REG), reg).expect("write reg");

        let report = scan_prefix(&prefix);
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        assert_eq!(report.games.len(), 1);
        assert_eq!(report.games[0].app_name(), "ea:71171");
        assert_eq!(
            report.games[0].install_dir,
            PathBuf::from(r"C:\Games\CustomEA\Mass Effect LE")
        );
    }

    #[cfg(unix)]
    #[test]
    fn scans_ea_games_on_secondary_drive_via_dosdevices() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let prefix = tmp.path().join("pfx");
        std::fs::create_dir_all(drive_c(&prefix)).expect("mkdir");
        let ssd = tmp.path().join("ssd");
        let game_dir = ssd.join("Library/Mass Effect LE");
        std::fs::create_dir_all(game_dir.join("__Installer")).expect("mkdir");
        std::fs::write(game_dir.join(INSTALLER_DATA), SAMPLE.as_bytes()).expect("write");

        std::fs::create_dir_all(prefix.join("dosdevices")).expect("mkdir");
        std::os::unix::fs::symlink(&ssd, prefix.join("dosdevices/d:")).expect("symlink");

        let reg = r#"WINE REGISTRY Version 2
[Software\\Wow6432Node\\EA Games\\Mass Effect LE] 1
"Install Dir"="D:\\Library\\Mass Effect LE\\"
"#;
        std::fs::write(prefix.join(registry::SYSTEM_REG), reg).expect("write reg");

        let report = scan_prefix(&prefix);
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        assert_eq!(report.games.len(), 1);
        assert_eq!(report.games[0].app_name(), "ea:71171");
        assert_eq!(
            report.games[0].install_dir,
            PathBuf::from(r"D:\Library\Mass Effect LE")
        );
    }
}
