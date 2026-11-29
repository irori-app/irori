//! Windows setup programs: Inno Setup and NSIS installers and MSI packages.
//!
//! Shared across itch.io installs and direct/web downloads so a setup program
//! can be detected reliably (without mistaking bundled uninstallers or
//! redistributables for game installers) and executed either silently (for
//! automated store installs) or interactively (for user-driven web downloads)
//! directly on Windows or inside a Wine prefix.

use std::fs::File;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use irori_core::process::CommandSpec;

/// A setup program Irori knows how to run silently.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Setup {
    Inno,
    Nsis,
    Msi,
}

/// How much of a file is searched for an installer's marks: Inno Setup and
/// NSIS write theirs near the start of the program.
const SNIFF_BYTES: u64 = 8 << 20;

/// Whether `name` looks like a bundled uninstaller or runtime redistributable
/// (such as `unins000.exe`, `vcredist_x64.exe`, `vc_redist.x64.exe`, or
/// `DXSETUP.exe`) that must never be mistaken for a game installer.
pub fn is_ignored_name(name: &str) -> bool {
    let base = name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(name)
        .to_ascii_lowercase();
    base.starts_with("unins")
        || base.contains("uninstall")
        || base.contains("vcredist")
        || base.contains("vc_redist")
        || base.contains("dxsetup")
        || base.contains("dxwebsetup")
}

/// The setup program `path` (named `name`) is, if any.
///
/// Uninstallers and runtime redistributables (`unins*.exe`, `vcredist*`,
/// `vc_redist*`, `dxsetup*`) always return `None` even when they are built
/// with Inno Setup or NSIS.
pub fn detect(path: &Path, name: &str) -> Option<Setup> {
    if is_ignored_name(name)
        || path
            .file_name()
            .and_then(|f| f.to_str())
            .is_some_and(is_ignored_name)
    {
        return None;
    }
    let lower = name.to_ascii_lowercase();
    let mut head = Vec::new();
    File::open(path)
        .ok()?
        .take(SNIFF_BYTES)
        .read_to_end(&mut head)
        .ok()?;
    classify(&lower, &head)
}

fn classify(name: &str, head: &[u8]) -> Option<Setup> {
    if is_ignored_name(name) {
        return None;
    }
    // An MSI is an OLE compound file.
    if name.ends_with(".msi") && head.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
        return Some(Setup::Msi);
    }
    if !name.ends_with(".exe") || !head.starts_with(b"MZ") {
        return None;
    }
    let has = |needle: &[u8]| head.windows(needle.len()).any(|w| w == needle);
    if has(b"Inno Setup") {
        Some(Setup::Inno)
    } else if has(b"NullsoftInst") || has(b"Nullsoft.NSIS") {
        Some(Setup::Nsis)
    } else {
        None
    }
}

/// `path` as the setup program sees it: under Wine, on drive `Z:`, which
/// Wine maps to `/`.
pub fn windows_path(path: &Path, native: bool) -> String {
    let text = path.to_string_lossy().replace('/', "\\");
    if native { text } else { format!("Z:{text}") }
}

/// The command line that installs `setup` (at `file`) into `dir`, writing its
/// log to `log`. `native` says Windows runs it, not Wine. When `silent` is
/// `true`, unattended flags (`/VERYSILENT`, `/SUPPRESSMSGBOXES`, `/S`, `/qn`)
/// are included for automated store installs; when `false`, the installer runs
/// interactively with `/DIR=` (or `/D=`) and `/LOG=` pre-filled.
pub fn command(
    setup: Setup,
    file: &Path,
    dir: &Path,
    log: &Path,
    native: bool,
    silent: bool,
) -> Vec<String> {
    let file_arg = |p: &Path| {
        if native {
            p.to_string_lossy().into_owned()
        } else {
            windows_path(p, false)
        }
    };
    match setup {
        Setup::Inno => {
            let mut args = vec![file.to_string_lossy().into_owned()];
            if silent {
                args.extend([
                    "/VERYSILENT".into(),
                    "/SUPPRESSMSGBOXES".into(),
                    "/NOICONS".into(),
                    "/SP-".into(),
                ]);
            }
            args.extend([
                "/NORESTART".into(),
                format!("/DIR={}", windows_path(dir, native)),
                format!("/LOG={}", windows_path(log, native)),
            ]);
            args
        }
        // NSIS takes the folder last and unquoted, spaces and all.
        Setup::Nsis => {
            let mut args = vec![file.to_string_lossy().into_owned()];
            if silent {
                args.push("/S".into());
            }
            args.push(format!("/D={}", windows_path(dir, native)));
            args
        }
        // Most packages install under TARGETDIR or INSTALLDIR; both are
        // given, so either kind lands in the install folder.
        Setup::Msi => {
            let mut args = vec!["msiexec".into(), "/i".into(), file_arg(file)];
            if silent {
                args.push("/qn".into());
            }
            args.extend([
                "/norestart".into(),
                "/l*v".into(),
                windows_path(log, native),
                format!("TARGETDIR={}", windows_path(dir, native)),
                format!("INSTALLDIR={}", windows_path(dir, native)),
            ]);
            args
        }
    }
}

/// A [`CommandSpec`] that installs `setup` (at `file`) into `dir`, writing its
/// log to `log`.
///
/// On native Windows, NSIS requires `/D=<path>` to be the final argument with
/// no surrounding quotes even when `<path>` contains spaces, so it is attached
/// via [`CommandSpec::raw_arg`].
pub fn command_spec(
    setup: Setup,
    file: &Path,
    dir: &Path,
    log: &Path,
    native: bool,
    silent: bool,
) -> CommandSpec {
    match setup {
        Setup::Nsis if native => {
            let mut spec = CommandSpec::new(file);
            if silent {
                spec = spec.arg("/S");
            }
            spec.raw_arg(format!("/D={}", windows_path(dir, true)))
        }
        _ => {
            let argv = command(setup, file, dir, log, native, silent);
            let mut iter = argv.into_iter();
            let program = iter.next().unwrap_or_default();
            CommandSpec::new(program).args(iter)
        }
    }
}

/// Decode a setup log file that may be UTF-8, UTF-16LE, or UTF-16BE.
pub fn decode_setup_log(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        let units: Vec<u16> = rest
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        let units: Vec<u16> = rest
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    if bytes.len() >= 4 && bytes[1] == 0 && bytes[3] == 0 {
        let units: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    String::from_utf8_lossy(bytes).into_owned()
}

/// Extract the destination directory recorded in an Inno Setup `/LOG=` file
/// (useful when the user picked a custom folder in the interactive wizard)
/// and translate it into a host path.
pub fn parse_inno_install_dir(
    log_text: &str,
    native: bool,
    wine_prefix: Option<&Path>,
) -> Option<PathBuf> {
    let mut explicit: Option<String> = None;
    let mut dest_parents: Vec<String> = Vec::new();
    let mut created_dir: Option<String> = None;

    for raw_line in log_text.lines() {
        let msg = strip_inno_timestamp(raw_line);
        if msg.is_empty() {
            continue;
        }
        if let Some(dir) = strip_prefix_ci(msg, "Directory for uninstall files:")
            .or_else(|| strip_prefix_ci(msg, "User chose directory:"))
            .or_else(|| strip_prefix_ci(msg, "Target directory:"))
            .or_else(|| strip_prefix_ci(msg, "Installation directory:"))
        {
            let cleaned = clean_logged_path(dir);
            if !cleaned.is_empty() && !is_ignored_inno_path(&cleaned) {
                explicit = Some(cleaned);
            }
            continue;
        }
        if let Some(file) = strip_prefix_ci(msg, "Original Uninstall EXE filename:")
            .or_else(|| strip_prefix_ci(msg, "Uninstaller filename:"))
            .or_else(|| strip_prefix_ci(msg, "Uninstall filename:"))
        {
            let cleaned = clean_logged_path(file);
            if let Some(parent) = windows_parent_dir(&cleaned)
                && !is_ignored_inno_path(parent)
                && explicit.is_none()
            {
                explicit = Some(parent.to_string());
            }
            continue;
        }
        if let Some(file) = strip_prefix_ci(msg, "Dest filename:") {
            let cleaned = clean_logged_path(file);
            if !cleaned.is_empty()
                && !cleaned.to_ascii_lowercase().ends_with(".lnk")
                && !is_ignored_inno_path(&cleaned)
                && let Some(parent) = windows_parent_dir(&cleaned)
                && !is_ignored_inno_path(parent)
            {
                dest_parents.push(parent.to_string());
            }
            continue;
        }
        if created_dir.is_none()
            && let Some(dir) = strip_prefix_ci(msg, "Creating directory:")
        {
            let cleaned = clean_logged_path(dir);
            if !cleaned.is_empty() && !is_ignored_inno_path(&cleaned) {
                created_dir = Some(cleaned);
            }
        }
    }

    let chosen = explicit
        .or_else(|| common_windows_dir(&dest_parents))
        .or(created_dir)?;
    from_windows_path(&chosen, native, wine_prefix)
}

fn strip_inno_timestamp(line: &str) -> &str {
    let trimmed = line.trim();
    // Standard Inno log lines begin with `YYYY-MM-DD HH:MM:SS.mmm   `.
    let bytes = trimmed.as_bytes();
    if bytes.len() > 23
        && bytes.get(4) == Some(&b'-')
        && bytes.get(7) == Some(&b'-')
        && bytes.get(10) == Some(&b' ')
        && bytes.get(13) == Some(&b':')
        && bytes.get(16) == Some(&b':')
        && let Some(rest) = trimmed.get(23..)
    {
        return rest.trim_start();
    }
    trimmed
}

fn strip_prefix_ci<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.as_bytes().get(..prefix.len())?;
    if !head.eq_ignore_ascii_case(prefix.as_bytes()) {
        return None;
    }
    text.get(prefix.len()..)
}

fn clean_logged_path(raw: &str) -> String {
    raw.trim()
        .trim_matches('"')
        .trim_end_matches(['\\', '/'])
        .to_string()
}

fn is_ignored_inno_path(path: &str) -> bool {
    let lower = path.replace('/', "\\").to_ascii_lowercase();
    lower.contains("\\temp\\")
        || lower.ends_with("\\temp")
        || lower.contains("\\tmp\\")
        || lower.contains("\\start menu\\")
        || lower.ends_with("\\start menu")
        || lower.contains("\\desktop\\")
        || lower.ends_with("\\desktop")
        || lower.contains("\\windows\\system32")
        || lower.contains("\\windows\\syswow64")
        || lower.contains("\\windows\\fonts")
        || lower.contains("\\programdata\\")
        || lower.ends_with("\\programdata")
        || lower.contains("\\appdata\\roaming\\")
        || lower.ends_with("\\appdata\\roaming")
        || lower.contains("\\common files\\")
        || lower.contains("\\public\\documents\\")
}

fn windows_parent_dir(path: &str) -> Option<&str> {
    let idx = path.rfind(['\\', '/'])?;
    let parent = &path[..idx];
    // Reject bare drive roots like `C:` or `Z:`.
    if parent.len() <= 2 && parent.ends_with(':') {
        return None;
    }
    (!parent.is_empty()).then_some(parent)
}

fn common_windows_dir(dirs: &[String]) -> Option<String> {
    if dirs.is_empty() {
        return None;
    }
    // Group by root drive (or Unix root) so auxiliary files written to another
    // drive (e.g. C:\ProgramData) never collapse the game drive's common path.
    let mut groups: Vec<(String, Vec<&String>)> = Vec::new();
    for dir in dirs {
        let key = dir
            .split(['\\', '/'])
            .find(|s| !s.is_empty())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        if let Some((_, list)) = groups.iter_mut().find(|(k, _)| k == &key) {
            list.push(dir);
        } else {
            groups.push((key, vec![dir]));
        }
    }
    groups.sort_by_key(|(_, list)| std::cmp::Reverse(list.len()));
    for (_, group) in groups {
        if let Some(dir) = common_windows_dir_single_group(&group) {
            return Some(dir);
        }
    }
    None
}

fn common_windows_dir_single_group(dirs: &[&String]) -> Option<String> {
    let first = dirs.first()?;
    let sep = if first.contains('\\') { '\\' } else { '/' };
    let first_parts: Vec<&str> = first.split(['\\', '/']).filter(|s| !s.is_empty()).collect();
    let mut prefix_len = first_parts.len();
    for dir in &dirs[1..] {
        let parts: Vec<&str> = dir.split(['\\', '/']).filter(|s| !s.is_empty()).collect();
        let shared = first_parts
            .iter()
            .zip(parts.iter())
            .take_while(|(a, b)| a.eq_ignore_ascii_case(b))
            .count();
        prefix_len = prefix_len.min(shared);
    }
    // Need at least drive + one folder (e.g. `Z:\Games`), not bare `Z:`.
    if prefix_len < 2 {
        return None;
    }
    let joined = first_parts[..prefix_len].join(&sep.to_string());
    if first.starts_with('/') && !joined.starts_with('/') {
        Some(format!("/{joined}"))
    } else {
        Some(joined)
    }
}

fn resolve_wine_drive(prefix: &Path, drive: char) -> Option<PathBuf> {
    // Wine `dosdevices/<letter>:` symlinks only exist on Unix hosts; on Windows,
    // `Path::join("c:")` would be parsed as a host drive prefix instead of a child name.
    #[cfg(not(unix))]
    {
        let _ = (prefix, drive);
        None
    }
    #[cfg(unix)]
    {
        let link_name = format!("{drive}:");
        for dosdevices in [
            prefix.join("pfx").join("dosdevices"),
            prefix.join("dosdevices"),
        ] {
            let link = dosdevices.join(&link_name);
            if let Ok(resolved) = std::fs::canonicalize(&link)
                && resolved.is_dir()
            {
                return Some(resolved);
            }
            if let Ok(target) = std::fs::read_link(&link) {
                let candidate = if target.is_absolute() {
                    target
                } else {
                    dosdevices.join(target)
                };
                if candidate.is_dir() {
                    return Some(candidate);
                }
            }
        }
        None
    }
}

/// Translate a Windows path reported by an installer (`Z:\mnt\games\Foo`,
/// `C:\Games\Foo`, `S:\Games\Foo`, etc.) back into a host [`PathBuf`].
pub fn from_windows_path(raw: &str, native: bool, wine_prefix: Option<&Path>) -> Option<PathBuf> {
    let trimmed = raw
        .trim()
        .trim_matches('"')
        .strip_prefix(r"\\?\")
        .unwrap_or_else(|| raw.trim().trim_matches('"'));
    if trimmed.is_empty() {
        return None;
    }
    if native {
        return Some(PathBuf::from(trimmed));
    }
    if trimmed.starts_with('/') {
        return Some(PathBuf::from(trimmed));
    }
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let drive = (bytes[0] as char).to_ascii_lowercase();
        let rest = trimmed
            .get(2..)?
            .trim_start_matches(['\\', '/'])
            .replace('\\', "/");
        if let Some(prefix) = wine_prefix
            && let Some(root) = resolve_wine_drive(prefix, drive)
        {
            return Some(if rest.is_empty() {
                root
            } else {
                root.join(rest)
            });
        }
        if drive == 'z' {
            return Some(PathBuf::from(format!("/{rest}")));
        }
        if drive == 'c'
            && let Some(prefix) = wine_prefix
        {
            let pfx_drive_c = prefix.join("pfx").join("drive_c");
            let drive_c = if pfx_drive_c.is_dir() {
                pfx_drive_c
            } else {
                prefix.join("drive_c")
            };
            return Some(if rest.is_empty() {
                drive_c
            } else {
                drive_c.join(rest)
            });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use super::*;

    #[test]
    fn setup_programs_are_told_by_their_marks() {
        let inno = [
            b"MZ\x90\x00".as_slice(),
            b"...Inno Setup Setup Data (6.2.0)",
        ]
        .concat();
        assert_eq!(classify("setup.exe", &inno), Some(Setup::Inno));
        let nsis = [b"MZ".as_slice(), b"\x00\x00NullsoftInst"].concat();
        assert_eq!(classify("game-setup.exe", &nsis), Some(Setup::Nsis));
        let nsis_alt = [b"MZ".as_slice(), b"\x00Nullsoft.NSIS"].concat();
        assert_eq!(classify("installer.exe", &nsis_alt), Some(Setup::Nsis));
        assert_eq!(classify("game.exe", b"MZ just a game"), None);
        assert_eq!(classify("readme.txt", b"Inno Setup"), None);
        assert_eq!(
            classify("game.msi", &[0xD0, 0xCF, 0x11, 0xE0, 0xA1]),
            Some(Setup::Msi)
        );
        assert_eq!(classify("game.msi", b"not ole"), None);
    }

    #[test]
    fn ignores_uninstallers_and_redistributables() {
        let inno = [
            b"MZ\x90\x00".as_slice(),
            b"...Inno Setup Setup Data (6.2.0)",
        ]
        .concat();
        let nsis = [b"MZ".as_slice(), b"\x00\x00NullsoftInst"].concat();
        let tmp = tempfile::tempdir().unwrap();

        for name in [
            "unins000.exe",
            "unins001.exe",
            "Uninstall.exe",
            "game_uninstall.exe",
            "vcredist_x64.exe",
            "VC_redist.x64.exe",
            "DXSETUP.exe",
            "dxwebsetup.exe",
        ] {
            assert_eq!(classify(&name.to_ascii_lowercase(), &inno), None, "{name}");
            assert_eq!(classify(&name.to_ascii_lowercase(), &nsis), None, "{name}");
            let path = tmp.path().join(name);
            std::fs::write(&path, &inno).unwrap();
            assert_eq!(detect(&path, name), None, "{name}");
        }

        // A real game installer next to them is still detected.
        let setup_path = tmp.path().join("setup_game.exe");
        std::fs::write(&setup_path, &inno).unwrap();
        assert_eq!(detect(&setup_path, "setup_game.exe"), Some(Setup::Inno));
    }

    #[test]
    fn silent_and_interactive_command_lines() {
        let (file, dir, log) = (
            Path::new("/g/.itch-download/7/setup.exe"),
            Path::new("/g/My Game"),
            Path::new("/g/.itch-download/7/setup.log"),
        );
        let inno_silent = command(Setup::Inno, file, dir, log, false, true);
        assert_eq!(inno_silent[0], "/g/.itch-download/7/setup.exe");
        assert!(inno_silent.contains(&r"/DIR=Z:\g\My Game".to_string()));
        assert!(inno_silent.contains(&r"/LOG=Z:\g\.itch-download\7\setup.log".to_string()));
        assert!(inno_silent.contains(&"/VERYSILENT".to_string()));
        assert!(inno_silent.contains(&"/SUPPRESSMSGBOXES".to_string()));

        let inno_interactive = command(Setup::Inno, file, dir, log, false, false);
        assert_eq!(inno_interactive[0], "/g/.itch-download/7/setup.exe");
        assert!(inno_interactive.contains(&r"/DIR=Z:\g\My Game".to_string()));
        assert!(inno_interactive.contains(&r"/LOG=Z:\g\.itch-download\7\setup.log".to_string()));
        assert!(!inno_interactive.contains(&"/VERYSILENT".to_string()));
        assert!(!inno_interactive.contains(&"/SUPPRESSMSGBOXES".to_string()));
        assert!(!inno_interactive.contains(&"/NOICONS".to_string()));
        assert!(!inno_interactive.contains(&"/SP-".to_string()));

        let nsis_silent = command(Setup::Nsis, file, dir, log, false, true);
        assert!(nsis_silent.contains(&"/S".to_string()));
        assert_eq!(nsis_silent.last().unwrap(), r"/D=Z:\g\My Game");

        let nsis_interactive = command(Setup::Nsis, file, dir, log, false, false);
        assert!(!nsis_interactive.contains(&"/S".to_string()));
        assert_eq!(nsis_interactive.last().unwrap(), r"/D=Z:\g\My Game");

        let msi_silent = command(
            Setup::Msi,
            Path::new("/g/x/game.msi"),
            dir,
            log,
            false,
            true,
        );
        assert_eq!(&msi_silent[..3], ["msiexec", "/i", r"Z:\g\x\game.msi"]);
        assert!(msi_silent.contains(&"/qn".to_string()));
        assert!(msi_silent.contains(&r"TARGETDIR=Z:\g\My Game".to_string()));

        let msi_interactive = command(
            Setup::Msi,
            Path::new("/g/x/game.msi"),
            dir,
            log,
            false,
            false,
        );
        assert!(!msi_interactive.contains(&"/qn".to_string()));
        assert!(msi_interactive.contains(&r"TARGETDIR=Z:\g\My Game".to_string()));
        assert!(msi_interactive.contains(&r"INSTALLDIR=Z:\g\My Game".to_string()));

        let native = command(
            Setup::Nsis,
            Path::new(r"C:\dl\setup.exe"),
            Path::new(r"C:\Games\My Game"),
            log,
            true,
            true,
        );
        assert_eq!(native.last().unwrap(), r"/D=C:\Games\My Game");
    }

    #[test]
    fn native_nsis_command_spec_uses_raw_arg_for_dir_with_spaces() {
        let spec = command_spec(
            Setup::Nsis,
            Path::new(r"C:\dl\setup.exe"),
            Path::new(r"C:\Games\My Cool Game"),
            Path::new(r"C:\dl\setup.log"),
            true,
            true,
        );
        assert_eq!(spec.program, Path::new(r"C:\dl\setup.exe"));
        assert_eq!(spec.args, vec![OsString::from("/S")]);
        assert_eq!(
            spec.raw_args,
            vec![OsString::from(r"/D=C:\Games\My Cool Game")]
        );

        let interactive = command_spec(
            Setup::Nsis,
            Path::new(r"C:\dl\setup.exe"),
            Path::new(r"C:\Games\My Cool Game"),
            Path::new(r"C:\dl\setup.log"),
            true,
            false,
        );
        assert!(interactive.args.is_empty());
        assert_eq!(
            interactive.raw_args,
            vec![OsString::from(r"/D=C:\Games\My Cool Game")]
        );

        // Under Wine, `/D=` stays in regular args (passed to Wine's argv).
        let wine_spec = command_spec(
            Setup::Nsis,
            Path::new("/dl/setup.exe"),
            Path::new("/Games/My Cool Game"),
            Path::new("/dl/setup.log"),
            false,
            true,
        );
        assert!(wine_spec.raw_args.is_empty());
        assert_eq!(
            wine_spec.args,
            vec![
                OsString::from("/S"),
                OsString::from(r"/D=Z:\Games\My Cool Game"),
            ]
        );
    }

    #[test]
    fn parses_inno_setup_install_dir_from_log() {
        let log = "\
2026-11-28 19:01:02.100   Log opened. (Time zone: UTC-03:00)\n\
2026-11-28 19:01:03.200   Creating directory: Z:\\mnt\\games\\Custom Folder\n\
2026-11-28 19:01:03.250   Dest filename: Z:\\mnt\\games\\Custom Folder\\bin\\game.exe\n\
2026-11-28 19:01:03.300   Dest filename: Z:\\mnt\\games\\Custom Folder\\data\\assets.pak\n\
2026-11-28 19:01:03.400   Dest filename: C:\\users\\steamuser\\Desktop\\Game.lnk\n\
2026-11-28 19:01:04.000   Directory for uninstall files: Z:\\mnt\\games\\Custom Folder\n\
";
        assert_eq!(
            parse_inno_install_dir(log, false, None),
            Some(PathBuf::from("/mnt/games/Custom Folder"))
        );

        // Without the uninstall-dir line, common parent of `Dest filename:` entries wins.
        let dest_only = "\
2026-11-28 19:01:03.250   Dest filename: Z:\\mnt\\games\\My Repack\\bin\\game.exe\n\
2026-11-28 19:01:03.300   Dest filename: Z:\\mnt\\games\\My Repack\\data\\pak0.bin\n\
2026-11-28 19:01:03.350   Dest filename: C:\\users\\u\\Temp\\is-123.tmp\\helper.dll\n\
";
        assert_eq!(
            parse_inno_install_dir(dest_only, false, None),
            Some(PathBuf::from("/mnt/games/My Repack"))
        );

        // Drive C inside a Wine prefix resolves into `<prefix>/drive_c`.
        let tmp = tempfile::tempdir().unwrap();
        let prefix = tmp.path().join("pfx-root");
        std::fs::create_dir_all(prefix.join("pfx/drive_c")).unwrap();
        let wine_c = "2026-11-28 19:01:03.250   Dest filename: C:\\Games\\CoolGame\\play.exe\n";
        assert_eq!(
            parse_inno_install_dir(wine_c, false, Some(&prefix)),
            Some(prefix.join("pfx/drive_c/Games/CoolGame"))
        );

        // Native Windows preserves the Windows path as-is.
        let native_log =
            "2026-11-28 19:01:04.000   Directory for uninstall files: D:\\Games\\Chosen Dir\n";
        assert_eq!(
            parse_inno_install_dir(native_log, true, None),
            Some(PathBuf::from(r"D:\Games\Chosen Dir"))
        );

        // UTF-16LE BOM logs decode cleanly.
        let mut utf16 = vec![0xFF, 0xFE];
        for unit in native_log.encode_utf16() {
            utf16.extend_from_slice(&unit.to_le_bytes());
        }
        assert_eq!(
            parse_inno_install_dir(&decode_setup_log(&utf16), true, None),
            Some(PathBuf::from(r"D:\Games\Chosen Dir"))
        );
    }

    #[test]
    fn inno_log_parser_handles_non_ascii_multibyte_lines_and_multidrive_dests() {
        // Non-ASCII lines where byte indices 14, 19, 23, and 30 fall inside UTF-8 chars
        // must never panic.
        let non_ascii = "\
2026-11-28 19:01:02.1é   Локализованная строка\n\
Распаковка файлов игры в целевую папку...\n\
正在安装游戏文件到目标目录中...\n\
Instalação em andamento com acentuação\n\
2026-11-28 19:01:03.250   Dest filename: Z:\\mnt\\games\\Jogo\\bin\\game.exe\n\
2026-11-28 19:01:03.300   Dest filename: Z:\\mnt\\games\\Jogo\\data\\pack.bin\n\
2026-11-28 19:01:03.350   Dest filename: C:\\ProgramData\\Jogo\\config.ini\n\
2026-11-28 19:01:03.400   Dest filename: C:\\users\\steamuser\\AppData\\Roaming\\Jogo\\prefs.cfg\n\
2026-11-28 19:01:03.450   Dest filename: D:\\Extras\\readme.txt\n\
";
        assert_eq!(
            parse_inno_install_dir(non_ascii, false, None),
            Some(PathBuf::from("/mnt/games/Jogo"))
        );
    }

    #[cfg(unix)]
    #[test]
    fn resolves_proton_s_drive_and_custom_wine_dosdevices_drives() {
        use std::os::unix::fs::symlink;

        let tmp = tempfile::tempdir().unwrap();
        let prefix = tmp.path().join("pfx-root");
        let drive_c = prefix.join("pfx/drive_c");
        let dosdevices = prefix.join("pfx/dosdevices");
        let external = tmp.path().join("external-nvme");
        std::fs::create_dir_all(&drive_c).unwrap();
        std::fs::create_dir_all(&dosdevices).unwrap();
        std::fs::create_dir_all(&external).unwrap();
        symlink("../drive_c", dosdevices.join("s:")).unwrap();
        symlink(&external, dosdevices.join("d:")).unwrap();

        let s_log =
            "2026-11-28 19:01:04.000   Directory for uninstall files: S:\\Games\\FitRepack\n";
        assert_eq!(
            parse_inno_install_dir(s_log, false, Some(&prefix)),
            Some(
                std::fs::canonicalize(&drive_c)
                    .unwrap()
                    .join("Games/FitRepack")
            )
        );

        let d_log = "2026-11-28 19:01:04.000   Dest filename: D:\\Library\\Game\\play.exe\n";
        assert_eq!(
            parse_inno_install_dir(d_log, false, Some(&prefix)),
            Some(
                std::fs::canonicalize(&external)
                    .unwrap()
                    .join("Library/Game")
            )
        );
    }
}
