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
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        let units: Vec<u16> = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_be_bytes(*c))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    if bytes.len() >= 4 && bytes[1] == 0 && bytes[3] == 0 {
        let units: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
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

fn split_inno_timestamp(line: &str) -> (bool, &str) {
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
        return (true, rest.trim_start());
    }
    (false, trimmed)
}

fn strip_inno_timestamp(line: &str) -> &str {
    split_inno_timestamp(line).1
}

fn is_inno_boilerplate(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    lower.starts_with("log opened")
        || lower.starts_with("log closed")
        || lower.starts_with("deinitializing setup")
        || lower.starts_with("setup version:")
        || lower.starts_with("original setup exe:")
        || lower.starts_with("setup command line:")
        || lower.starts_with("compatibility mode:")
        || lower.starts_with("windows version:")
        || lower.starts_with("user privileges:")
        || lower.starts_with("admin install mode:")
        || lower.starts_with("defaulting to ")
}

fn truncate_summary(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{prefix}...")
    } else {
        prefix
    }
}

/// Pull a concise human-readable error message from a decoded Inno Setup
/// `/LOG=` file, preferring the last message box or exception/runtime error
/// block over generic log lines.
pub fn parse_inno_error(log_text: &str) -> Option<String> {
    let mut last_block: Option<String> = None;
    let mut current_block: Vec<String> = Vec::new();
    let mut in_block = false;
    let mut keyword_line: Option<String> = None;
    let mut last_meaningful: Option<String> = None;

    let flush = |block: &mut Vec<String>, last: &mut Option<String>| {
        if !block.is_empty() {
            *last = Some(block.join(" "));
            block.clear();
        }
    };

    for raw in log_text.lines() {
        let (has_ts, msg) = split_inno_timestamp(raw);
        let msg = msg.trim();
        if msg.is_empty() {
            continue;
        }
        let lower = msg.to_ascii_lowercase();

        if has_ts && in_block {
            flush(&mut current_block, &mut last_block);
            in_block = false;
        }

        if let Some(rest) = strip_prefix_ci(msg, "Exception message:") {
            flush(&mut current_block, &mut last_block);
            let rest = rest.trim();
            if !rest.is_empty() {
                current_block.push(rest.to_string());
            }
            in_block = true;
            continue;
        }

        let starts_msgbox = lower.starts_with("message box (")
            || (lower.starts_with("defaulting to ")
                && lower.contains("suppressed message box")
                && msg.ends_with(':'));
        if starts_msgbox {
            flush(&mut current_block, &mut last_block);
            in_block = true;
            continue;
        }

        if is_inno_boilerplate(msg) {
            flush(&mut current_block, &mut last_block);
            in_block = false;
            continue;
        }

        if in_block {
            current_block.push(msg.to_string());
            continue;
        }

        if lower.starts_with("runtime error") {
            flush(&mut current_block, &mut last_block);
            current_block.push(msg.to_string());
            in_block = true;
            continue;
        }

        let is_generic_eabort = lower.contains("got eabort exception");
        if [
            "error",
            "failed",
            "unable",
            "corrupt",
            "denied",
            "cannot",
            "exception",
            "invalid",
            "not enough",
            "insufficient",
        ]
        .iter()
        .any(|kw| lower.contains(kw))
            && (!is_generic_eabort || keyword_line.is_none())
        {
            keyword_line = Some(msg.to_string());
        }
        last_meaningful = Some(msg.to_string());
    }

    flush(&mut current_block, &mut last_block);
    let picked = last_block.or(keyword_line).or(last_meaningful)?;
    Some(truncate_summary(&picked, 240))
}

/// Whether a failed silent Inno Setup log aborted because a wizard page could
/// not advance automatically (for example a custom EULA checkbox or `[Code]`
/// `NextButtonClick` check that blocks `/VERYSILENT`).
pub fn inno_needs_interactive(log_text: &str) -> bool {
    log_text
        .to_ascii_lowercase()
        .contains("failed to proceed to next wizard page; aborting")
}

/// Whether a failed Inno Setup log indicates a missing `mfc42.dll` runtime
/// needed by a skinned installer DLL (such as Codejock's `ISSkin.dll` or
/// `ISSkinU.dll`, which fails to load with Win32 error 126).
pub fn inno_needs_mfc42(log_text: &str) -> bool {
    let lower = log_text.to_ascii_lowercase();
    let cannot_import_isskin = lower
        .lines()
        .any(|line| line.contains("cannot import dll:") && line.contains("isskin"));
    let failed_import_126 = lower.contains("failed to import the dll function (126)");
    cannot_import_isskin || failed_import_126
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
    let (parent, _) = path.rsplit_once(['\\', '/'])?;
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
    irori_core::util::sort_by_key(&mut groups, |(_, list)| std::cmp::Reverse(list.len()));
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
mod tests;
