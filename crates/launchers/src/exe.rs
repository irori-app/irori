//! Case-insensitive Windows path resolution and fallback launcher binary lookup.

use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::{Launcher, Registry, battlenet, drive_c, registry, taptap};

/// The launcher's program on `drive` (`drive_c`, or `C:\` on Windows), matching
/// existing path components case-insensitively like Windows and falling back to
/// versioned or alternate layouts when the default binary is missing.
pub(crate) fn exe_in_drive(launcher: Launcher, drive: &Path) -> PathBuf {
    let canonical = join_path_case_insensitive(drive, launcher.exe_path());
    if canonical.is_file() {
        return canonical;
    }
    let fallback = match launcher {
        Launcher::EaApp => find_versioned_ea_exe(&join_path_case_insensitive(
            drive,
            "Program Files/Electronic Arts/EA Desktop",
        )),
        Launcher::BattleNet => battlenet::launcher_exe(drive).or_else(|| {
            let p = join_path_case_insensitive(drive, "Program Files/Battle.net/Battle.net.exe");
            p.is_file().then_some(p)
        }),
        Launcher::Ubisoft => {
            let p = join_path_case_insensitive(
                drive,
                "Program Files/Ubisoft/Ubisoft Game Launcher/UbisoftConnect.exe",
            );
            p.is_file().then_some(p)
        }
        Launcher::Rockstar => {
            let p = join_path_case_insensitive(
                drive,
                "Program Files (x86)/Rockstar Games/Launcher/Launcher.exe",
            );
            p.is_file().then_some(p)
        }
        Launcher::TapTap => {
            let p = join_path_case_insensitive(drive, "Program Files (x86)/TapTap/TapTap.exe");
            p.is_file().then_some(p)
        }
    };
    fallback.unwrap_or(canonical)
}

/// The launcher's program inside the Wine prefix at `prefix`, falling back to
/// `system.reg` when the default and drive-level locations are absent.
pub(crate) fn exe_in_prefix(launcher: Launcher, prefix: &Path) -> PathBuf {
    let drive = drive_c(prefix);
    let found = exe_in_drive(launcher, &drive);
    if found.is_file() {
        return found;
    }
    find_exe_from_registry(launcher, prefix, &drive).unwrap_or(found)
}

/// Maps a Windows path on drive C (`C:\Games\X` or `C:/Games/X`) into `drive`,
/// matching each component case-insensitively the way Windows does. Returns
/// `None` for other drives, relative paths and paths that climb with `..`.
pub fn resolve_in_drive(drive: &Path, windows_path: &str) -> Option<PathBuf> {
    let rest = windows_path
        .strip_prefix("C:")
        .or_else(|| windows_path.strip_prefix("c:"))?;
    join_windows_relative(drive, rest)
}

/// Maps a Windows path on any drive (`C:\...`, `D:\...`, `Z:\...`) into a host
/// path. Drive `C:` resolves inside `drive`; other letters resolve through
/// `<prefix>/dosdevices/<letter>:` (or `/` for `Z:` on Unix if the symlink is
/// absent), or directly on Windows when `prefix` is `None`.
pub fn resolve_windows_path(
    prefix: Option<&Path>,
    drive: &Path,
    windows_path: &str,
) -> Option<PathBuf> {
    let trimmed = windows_path.trim().trim_matches('"');
    let bytes = trimmed.as_bytes();
    if bytes.len() < 2 || !bytes[0].is_ascii_alphabetic() || bytes[1] != b':' {
        return None;
    }
    let letter = (bytes[0] as char).to_ascii_lowercase();
    let rest = trimmed.get(2..)?;
    if letter == 'c' {
        return join_windows_relative(drive, rest);
    }
    if let Some(root) = prefix {
        let dos_link = root.join("dosdevices").join(format!("{letter}:"));
        let base = if dos_link.exists() {
            dos_link
        } else if cfg!(unix) && letter == 'z' {
            PathBuf::from("/")
        } else {
            return None;
        };
        return join_windows_relative(&base, rest);
    }
    #[cfg(windows)]
    {
        let drive_root = PathBuf::from(format!("{}:\\", letter.to_ascii_uppercase()));
        join_windows_relative(&drive_root, rest)
    }
    #[cfg(not(windows))]
    {
        None
    }
}

fn join_windows_relative(base: &Path, rest: &str) -> Option<PathBuf> {
    let mut path = base.to_path_buf();
    for part in rest.split(['\\', '/']) {
        match part {
            "" | "." => continue,
            ".." => return None,
            _ => {}
        }
        // A component like `C:` or `/` would replace the whole path on join.
        if !matches!(
            Path::new(part).components().next(),
            Some(Component::Normal(_))
        ) {
            return None;
        }
        path = join_case_insensitive(&path, part);
    }
    Some(path)
}

pub(crate) fn join_path_case_insensitive(base: &Path, relative: &str) -> PathBuf {
    let mut path = base.to_path_buf();
    for part in relative.split(['/', '\\']).filter(|p| !p.is_empty()) {
        path = join_case_insensitive(&path, part);
    }
    path
}

fn join_case_insensitive(dir: &Path, name: &str) -> PathBuf {
    let exact = dir.join(name);
    if exact.exists() {
        return exact;
    }
    let found = fs::read_dir(dir).ok().and_then(|entries| {
        entries
            .flatten()
            .map(|e| e.file_name())
            .find(|n| n.to_string_lossy().eq_ignore_ascii_case(name))
    });
    match found {
        Some(n) => dir.join(n),
        None => exact,
    }
}

fn parse_version_segments(name: &str) -> Vec<u64> {
    name.split('.')
        .map(|part| part.parse::<u64>().unwrap_or(0))
        .collect()
}

/// Finds the highest-versioned `EA Desktop/<version>/EA Desktop/EADesktop.exe`
/// under `ea_desktop_root`.
fn find_versioned_ea_exe(ea_desktop_root: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(ea_desktop_root).ok()?;
    let mut candidates: Vec<(Vec<u64>, String, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        if !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let exe = join_path_case_insensitive(&entry.path(), "EA Desktop/EADesktop.exe");
        if exe.is_file() {
            candidates.push((parse_version_segments(&name), name, exe));
        }
    }
    candidates.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    candidates.pop().map(|(_, _, path)| path)
}

fn find_exe_from_registry(launcher: Launcher, prefix: &Path, drive: &Path) -> Option<PathBuf> {
    let reg_path = prefix.join(registry::SYSTEM_REG);
    let reg = reg_path
        .is_file()
        .then(|| Registry::load(&reg_path).ok())
        .flatten();
    let resolve_exe = |raw: &str, exe_name: &str| {
        let dir = resolve_windows_path(Some(prefix), drive, raw)?;
        let exe = join_path_case_insensitive(&dir, exe_name);
        exe.is_file().then_some(exe)
    };
    if launcher == Launcher::TapTap {
        if let Some(ref reg) = reg {
            if let Some(exe) = reg
                .machine_string(taptap::HKLM_TAPTAP_KEY, "InstallPath")
                .and_then(|raw| resolve_exe(raw, "TapTap.exe"))
            {
                return Some(exe);
            }
            if let Some(exe) = reg
                .machine_string(taptap::HKLM_UNINSTALL_KEY, "DisplayIcon")
                .and_then(taptap::extract_command_exe)
                .and_then(|raw| resolve_windows_path(Some(prefix), drive, &raw))
                .filter(|p| p.is_file())
            {
                return Some(exe);
            }
            if let Some(exe) = reg
                .machine_string(taptap::HKLM_UNINSTALL_KEY, "InstallLocation")
                .and_then(|raw| resolve_exe(raw, "TapTap.exe"))
            {
                return Some(exe);
            }
        }
        let user_path = prefix.join(registry::USER_REG);
        return user_path
            .is_file()
            .then(|| Registry::load(&user_path).ok())
            .flatten()
            .and_then(|user_reg| taptap::exe_from_user_reg(&user_reg))
            .and_then(|raw| resolve_windows_path(Some(prefix), drive, &raw))
            .filter(|p| p.is_file());
    }
    let reg = reg?;
    match launcher {
        Launcher::EaApp => {
            for val in ["ClientPath", "DesktopAppPath"] {
                if let Some(raw) = reg.machine_string(r"SOFTWARE\Electronic Arts\EA Desktop", val)
                    && let Some(path) = resolve_windows_path(Some(prefix), drive, raw)
                {
                    if path.is_file() {
                        return Some(path);
                    }
                    if let Some(found) = path
                        .parent()
                        .and_then(Path::parent)
                        .and_then(find_versioned_ea_exe)
                    {
                        return Some(found);
                    }
                }
            }
            if let Some(raw) =
                reg.machine_string(r"SOFTWARE\Electronic Arts\EA Desktop", "InstallLocation")
                && let Some(dir) = resolve_windows_path(Some(prefix), drive, raw)
            {
                let direct = join_path_case_insensitive(&dir, "EA Desktop/EADesktop.exe");
                if direct.is_file() {
                    return Some(direct);
                }
                if let Some(found) = find_versioned_ea_exe(&dir) {
                    return Some(found);
                }
                let flat = join_path_case_insensitive(&dir, "EADesktop.exe");
                if flat.is_file() {
                    return Some(flat);
                }
            }
            None
        }
        Launcher::Ubisoft => reg
            .machine_string(r"SOFTWARE\Ubisoft\Launcher", "InstallDir")
            .and_then(|raw| resolve_exe(raw, "UbisoftConnect.exe"))
            .or_else(|| {
                reg.machine_string(
                    r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Uplay",
                    "InstallLocation",
                )
                .and_then(|raw| resolve_exe(raw, "UbisoftConnect.exe"))
            }),
        Launcher::Rockstar => reg
            .machine_string(r"SOFTWARE\Rockstar Games\Launcher", "InstallFolder")
            .and_then(|raw| resolve_exe(raw, "Launcher.exe")),
        Launcher::BattleNet => reg
            .machine_string(
                r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Battle.net",
                "InstallLocation",
            )
            .and_then(|raw| resolve_exe(raw, "Battle.net.exe")),
        Launcher::TapTap => None,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use prost::Message as _;

    use super::*;

    fn write(path: &Path, bytes: &[u8]) {
        fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        fs::write(path, bytes).expect("write");
    }

    #[test]
    fn ea_app_resolves_versioned_directory_and_prefers_highest_numeric_version() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let base = tmp
            .path()
            .join("drive_c/Program Files/Electronic Arts/EA Desktop");
        // Reproduce Wine's broken junction artifact alongside versioned folders.
        #[cfg(unix)]
        fs::create_dir_all(base.join("EA Desktop?")).expect("mkdir");
        fs::create_dir_all(base.join("EA Desktop_broken")).expect("mkdir");
        let older = base.join("13.99.0.1/EA Desktop/EADesktop.exe");
        let newer = base.join("13.841.1.6356/EA Desktop/EADesktop.exe");
        write(&older, b"MZ");
        write(&newer, b"MZ");

        let resolved = Launcher::EaApp.exe_in_prefix(tmp.path());
        assert_eq!(
            resolved.canonicalize().expect("canonicalize"),
            newer.canonicalize().expect("canonicalize")
        );

        // Canonical path still wins when present.
        let canonical = base.join("EA Desktop/EADesktop.exe");
        write(&canonical, b"MZ");
        let resolved = Launcher::EaApp.exe_in_prefix(tmp.path());
        assert_eq!(
            resolved.canonicalize().expect("canonicalize"),
            canonical.canonicalize().expect("canonicalize")
        );
    }

    #[test]
    fn battlenet_ubisoft_and_rockstar_resolve_custom_install_locations() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let prefix = tmp.path();
        let drive = drive_c(prefix);

        let bnet_exe = drive.join("Custom/BNet/Battle.net.exe");
        write(&bnet_exe, b"MZ");
        let db = battlenet::proto::Database {
            product_installs: vec![battlenet::tests::install(
                "battle.net",
                "bna",
                r"C:\Custom\BNet",
                true,
                true,
            )],
        };
        write(&drive.join(battlenet::PRODUCT_DB), &db.encode_to_vec());
        assert_eq!(
            Launcher::BattleNet
                .exe_in_prefix(prefix)
                .canonicalize()
                .expect("bnet"),
            bnet_exe.canonicalize().expect("bnet")
        );

        let ubi_exe = drive.join("Custom/Ubi/UbisoftConnect.exe");
        let rgl_exe = drive.join("Custom/RGL/Launcher.exe");
        write(&ubi_exe, b"MZ");
        write(&rgl_exe, b"MZ");
        let reg = r#"WINE REGISTRY Version 2
[Software\\Wow6432Node\\Ubisoft\\Launcher] 1
"InstallDir"="C:\\Custom\\Ubi\\"

[Software\\Wow6432Node\\Rockstar Games\\Launcher] 1
"InstallFolder"="C:\\Custom\\RGL"
"#;
        write(&prefix.join(registry::SYSTEM_REG), reg.as_bytes());
        assert_eq!(
            Launcher::Ubisoft
                .exe_in_prefix(prefix)
                .canonicalize()
                .expect("ubi"),
            ubi_exe.canonicalize().expect("ubi")
        );
        assert_eq!(
            Launcher::Rockstar
                .exe_in_prefix(prefix)
                .canonicalize()
                .expect("rgl"),
            rgl_exe.canonicalize().expect("rgl")
        );

        let tap_exe = drive.join("Custom Dir/TapTap/TapTap.exe");
        write(&tap_exe, b"MZ");
        let tap_sys = "WINE REGISTRY Version 2\n[Software\\\\TapTap] 1\n\"InstallPath\"=\"C:\\\\Custom Dir\\\\TapTap\"\n";
        write(&prefix.join(registry::SYSTEM_REG), tap_sys.as_bytes());
        assert_eq!(
            Launcher::TapTap
                .exe_in_prefix(prefix)
                .canonicalize()
                .expect("taptap system.reg"),
            tap_exe.canonicalize().expect("taptap system.reg")
        );

        // Unquoted DisplayIcon containing spaces and `,0` icon index resolves cleanly.
        let tap_uninstall = "WINE REGISTRY Version 2\n\
            [Software\\\\Microsoft\\\\Windows\\\\CurrentVersion\\\\Uninstall\\\\TapTap] 1\n\
            \"DisplayIcon\"=\"C:\\\\Custom Dir\\\\TapTap\\\\TapTap.exe,0\"\n";
        write(&prefix.join(registry::SYSTEM_REG), tap_uninstall.as_bytes());
        assert_eq!(
            Launcher::TapTap
                .exe_in_prefix(prefix)
                .canonicalize()
                .expect("taptap unquoted DisplayIcon"),
            tap_exe.canonicalize().expect("taptap unquoted DisplayIcon")
        );

        // Also resolves TapTap.exe from user.reg when system.reg has no entry.
        fs::remove_file(prefix.join(registry::SYSTEM_REG)).expect("rm system.reg");
        let tap_user = "WINE REGISTRY Version 2\n\
            [Software\\\\Classes\\\\taptap\\\\shell\\\\open\\\\command] 1\n\
            @=\"\\\"C:\\\\Custom Dir\\\\TapTap\\\\TapTap.exe\\\" \\\"--\\\" \\\"%1\\\"\"\n";
        write(&prefix.join(registry::USER_REG), tap_user.as_bytes());
        assert_eq!(
            Launcher::TapTap
                .exe_in_prefix(prefix)
                .canonicalize()
                .expect("taptap user.reg"),
            tap_exe.canonicalize().expect("taptap user.reg")
        );
    }

    #[cfg(unix)]
    #[test]
    fn resolve_windows_path_supports_dosdevices_and_rejects_traversal() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let prefix = tmp.path().join("pfx");
        let drive = drive_c(&prefix);
        let external = tmp.path().join("ssd");
        let game = external.join("EA Games/MyGame");
        fs::create_dir_all(&game).expect("mkdir");
        fs::create_dir_all(prefix.join("dosdevices")).expect("mkdir");
        std::os::unix::fs::symlink(&external, prefix.join("dosdevices/d:")).expect("symlink");

        let resolved =
            resolve_windows_path(Some(&prefix), &drive, r"D:\ea games\MyGame").expect("resolve D:");
        assert_eq!(
            resolved.canonicalize().expect("canon"),
            game.canonicalize().expect("canon")
        );
        assert_eq!(
            resolve_windows_path(Some(&prefix), &drive, r"D:\ea games\..\..\etc"),
            None
        );
        assert_eq!(
            resolve_windows_path(Some(&prefix), &drive, r"E:\Missing\Game"),
            None
        );
    }
}
