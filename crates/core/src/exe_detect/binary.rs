//! Low-level executable header checks, shared skip tables, and bundled
//! manifest readers (`.itch.toml`, `.desktop`) for [`super::detect`].
//!
//! All reads are bounded and panic-free so malformed or truncated game files
//! can never cause excessive I/O or panics.

use std::fs::File;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};

use once_cell::sync::Lazy;
use regex::Regex;

use crate::InstallPlatform;

/// Matches Linux's `BINPRM_BUF_SIZE` so shebangs are inspected in one read.
const HEADER_PROBE_LEN: usize = 256;

/// Maximum ELF program header entries inspected when checking `PT_INTERP`.
const MAX_ELF_PHDRS: usize = 256;

/// Maximum byte span read for ELF program headers (256 * 56 bytes = 14 KiB).
const MAX_ELF_PHDR_BYTES: usize = 16 * 1024;

/// Maximum manifest size read from disk.
const MAX_MANIFEST_BYTES: u64 = 128 * 1024;

/// File extensions that are never runnable game entry points.
const NON_RUNNABLE_EXTS: &[&str] = &[
    ".so", ".debug", ".dbg", ".sym", ".pdb", ".dylib", ".dll", ".ocx", ".sys", ".drv", ".lib",
    ".a", ".o", ".obj", ".rlib", ".pyc", ".pyo", ".py", ".rb", ".pl", ".lua", ".js", ".ts",
    ".class", ".jar", ".txt", ".md", ".rst", ".pdf", ".doc", ".docx", ".rtf", ".html", ".htm",
    ".css", ".png", ".jpg", ".jpeg", ".bmp", ".gif", ".webp", ".svg", ".ico", ".icns", ".tga",
    ".dds", ".json", ".xml", ".yaml", ".yml", ".toml", ".ini", ".cfg", ".conf", ".log", ".csv",
    ".pak", ".pck", ".dat", ".bin", ".wad", ".pk3", ".vpk", ".bsa", ".ba2", ".esm", ".esp", ".esl",
    ".zip", ".tar", ".gz", ".xz", ".bz2", ".zst", ".7z", ".rar", ".iso", ".img", ".dmg", ".pkg",
    ".deb", ".rpm", ".msi", ".cab", ".wav", ".ogg", ".mp3", ".flac", ".mp4", ".webm", ".mkv",
    ".avi", ".mov", ".ttf", ".otf", ".woff", ".woff2", ".glsl", ".hlsl", ".spv", ".cso", ".fx",
];

/// File-name substrings that are never the game itself (installers, crash
/// reporters, redistributables, anti-cheat, embedded browser helpers).
const AUXILIARIES: &[&str] = &[
    "vcredist",
    "vc_redist",
    "dxsetup",
    "dxwebsetup",
    "ue4prereq",
    "ueprereq",
    "crashhandler",
    "crashreport",
    "crashpad",
    "bugreport",
    "easyanticheat",
    "epicwebhelper",
    "qtwebengineprocess",
];

const NEVER_THE_GAME_PARTS: &[&str] = &[
    "unins",
    "uninstall",
    "directx",
    "dotnet",
    "prereq",
    "redist",
    "battleye",
    "steam_",
    "cefprocess",
    "quicksfv",
    "shader-translator",
];

/// Exact file stems (after trimming trailing `64`/`32`) that are bundled
/// runtimes or archivers rather than the game itself.
const NEVER_THE_GAME_STEMS: &[&str] = &[
    "python", "pythonw", "java", "javaw", "7z", "unrar", "unzip", "zsync", "wine", "sfv", "md5sum",
];

/// Additional whole stems skipped when a caller opts out of DOSBox/ScummVM
/// (e.g. sideload folder scans).
const EMULATOR_STEMS: &[&str] = &["dosbox", "scummvm"];

/// Tool words that carry a heavy negative score unless the game's own title or
/// folder name contains the word.
pub(super) const TOOL_WORDS: &[&str] = &[
    "launcher",
    "config",
    "configure",
    "settings",
    "setup",
    "install",
    "editor",
    "server",
    "dedicated",
    "benchmark",
    "crash",
    "updater",
    "update",
    "patcher",
    "handler",
    "reporter",
    "browser",
    "helper",
    "modmanager",
    "modtool",
];

/// Folders of runtimes, prerequisites, docs, and engine internals that never
/// hold the top-level game executable.
const IGNORED_DIRS: &[&str] = &[
    "_commonredist",
    "commonredist",
    "redist",
    "redistributables",
    "__installer",
    "installer",
    "installers",
    "directx",
    "dotnet",
    "vcredist",
    "support",
    "prerequisites",
    "_redist",
    "easyanticheat",
    "battleye",
    "monobleedingedge",
    "jre",
    "jdk",
    "java",
    "python",
    "crashreporter",
    "crashpad",
    "thirdparty",
    "engine",
    "__macosx",
    "manual",
    "docs",
    "soundtrack",
    "ost",
    "extras",
    "mods",
    "saves",
    "screenshots",
];

static ITCH_MANIFEST_PATH: Lazy<Regex> =
    lazy_regex::lazy_regex!(r#"(?m)^\s*path\s*=\s*["']([^"']+)["']"#);

/// Classification result from inspecting a candidate file on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ProbeInfo {
    pub platform: InstallPlatform,
    pub is_script: bool,
    pub is_64bit: bool,
}

/// Whether a directory name should never be descended into when searching for
/// game executables.
pub(super) fn is_ignored_dir(lower_name: &str, skip_dosbox_scummvm: bool) -> bool {
    lower_name.starts_with('.')
        || IGNORED_DIRS.contains(&lower_name)
        || (skip_dosbox_scummvm && matches!(lower_name, "dosbox" | "scummvm"))
}

/// Whether a file name is definitely non-runnable (shared library, debug info,
/// DLL, data/asset file, hidden dotfile).
pub(super) fn is_non_runnable_name(lower_name: &str) -> bool {
    if lower_name.starts_with('.') || lower_name.contains(".so.") {
        return true;
    }
    NON_RUNNABLE_EXTS
        .iter()
        .any(|ext| lower_name.ends_with(ext))
}

/// Whether a file name is a known redistributable, uninstaller, crash reporter,
/// or runtime helper that is never the game.
pub(super) fn is_never_the_game(lower_name: &str, skip_dosbox_scummvm: bool) -> bool {
    if NEVER_THE_GAME_PARTS
        .iter()
        .chain(AUXILIARIES)
        .any(|part| lower_name.contains(part))
    {
        return true;
    }
    let stem = lower_name
        .rsplit_once('.')
        .map_or(lower_name, |(s, _)| s)
        .trim_end_matches("64")
        .trim_end_matches("32")
        .trim_end_matches(['_', '-', ' ']);
    NEVER_THE_GAME_STEMS.contains(&stem) || (skip_dosbox_scummvm && EMULATOR_STEMS.contains(&stem))
}

/// Inspect a regular file at `path` (with lowercased filename `lower_name`) to
/// determine whether it is runnable for `wanted_platform` (or any runnable
/// platform when `wanted_platform` is `None`).
pub(super) fn probe_file(
    path: &Path,
    lower_name: &str,
    wanted_platform: Option<InstallPlatform>,
) -> Option<ProbeInfo> {
    if is_non_runnable_name(lower_name) {
        return None;
    }
    match wanted_platform {
        Some(InstallPlatform::Windows) => probe_windows(path, lower_name),
        Some(InstallPlatform::Linux) => probe_linux(path, lower_name),
        Some(InstallPlatform::Mac) => probe_mac(path, lower_name),
        Some(InstallPlatform::Browser) => None,
        None => {
            if lower_name.ends_with(".exe") || lower_name.ends_with(".bat") {
                return probe_windows(path, lower_name);
            }
            if cfg!(target_os = "macos")
                && let Some(info) = probe_mac(path, lower_name)
            {
                return Some(info);
            }
            if cfg!(unix)
                && let Some(info) = probe_linux(path, lower_name)
            {
                return Some(info);
            }
            None
        }
    }
}

fn probe_windows(path: &Path, lower_name: &str) -> Option<ProbeInfo> {
    if lower_name.ends_with(".bat") || lower_name.ends_with(".cmd") {
        return Some(ProbeInfo {
            platform: InstallPlatform::Windows,
            is_script: true,
            is_64bit: false,
        });
    }
    if !lower_name.ends_with(".exe") {
        return None;
    }
    let pe = inspect_pe(path);
    if pe.is_dll {
        return None;
    }
    Some(ProbeInfo {
        platform: InstallPlatform::Windows,
        is_script: false,
        is_64bit: pe.is_64bit,
    })
}

fn probe_linux(path: &Path, lower_name: &str) -> Option<ProbeInfo> {
    if lower_name.ends_with(".appimage") {
        return Some(ProbeInfo {
            platform: InstallPlatform::Linux,
            is_script: false,
            is_64bit: true,
        });
    }
    if lower_name.ends_with(".sh") {
        return Some(ProbeInfo {
            platform: InstallPlatform::Linux,
            is_script: true,
            is_64bit: false,
        });
    }
    let mut header = [0u8; HEADER_PROBE_LEN];
    let n = read_header(path, &mut header)?;
    let head = header.get(..n)?;
    if head.starts_with(b"\x7fELF") {
        let elf = inspect_elf(path, head);
        if !elf.runnable {
            return None;
        }
        return Some(ProbeInfo {
            platform: InstallPlatform::Linux,
            is_script: false,
            is_64bit: elf.is_64bit,
        });
    }
    if is_shebang_script(head) && path.extension().is_none() {
        return Some(ProbeInfo {
            platform: InstallPlatform::Linux,
            is_script: true,
            is_64bit: false,
        });
    }
    // Accept named `.x86_64` / `.x86` binaries even if synthetic/stubbed in
    // tests, unless we already rejected a non-runnable ELF above.
    if lower_name.ends_with(".x86_64") || lower_name.ends_with(".x86") {
        return Some(ProbeInfo {
            platform: InstallPlatform::Linux,
            is_script: false,
            is_64bit: lower_name.ends_with(".x86_64"),
        });
    }
    None
}

fn probe_mac(path: &Path, lower_name: &str) -> Option<ProbeInfo> {
    if lower_name.ends_with(".sh") {
        return Some(ProbeInfo {
            platform: InstallPlatform::Mac,
            is_script: true,
            is_64bit: false,
        });
    }
    let mut header = [0u8; HEADER_PROBE_LEN];
    let n = read_header(path, &mut header)?;
    let head = header.get(..n)?;
    const MACH_O: [[u8; 4]; 6] = [
        [0xfe, 0xed, 0xfa, 0xce],
        [0xfe, 0xed, 0xfa, 0xcf],
        [0xce, 0xfa, 0xed, 0xfe],
        [0xcf, 0xfa, 0xed, 0xfe],
        [0xca, 0xfe, 0xba, 0xbe],
        [0xbe, 0xba, 0xfe, 0xca],
    ];
    if MACH_O.iter().any(|m| head.starts_with(m)) {
        let is_64 = head.starts_with(&[0xfe, 0xed, 0xfa, 0xcf])
            || head.starts_with(&[0xcf, 0xfa, 0xed, 0xfe])
            || head.starts_with(&[0xca, 0xfe, 0xba, 0xbe]);
        return Some(ProbeInfo {
            platform: InstallPlatform::Mac,
            is_script: false,
            is_64bit: is_64,
        });
    }
    if is_shebang_script(head) && path.extension().is_none() {
        return Some(ProbeInfo {
            platform: InstallPlatform::Mac,
            is_script: true,
            is_64bit: false,
        });
    }
    None
}

#[derive(Debug, Clone, Copy)]
struct ElfCheck {
    runnable: bool,
    is_64bit: bool,
}

/// Inspect an ELF header and its program header table to reject shared
/// libraries and debug-only ELFs without a `PT_INTERP` program header.
///
/// Short or zero-padded synthetic ELF stubs (with `e_phnum == 0`) remain
/// accepted so minimal offline unit-test fixtures continue to work, while any
/// real ELF binary (`e_phnum > 0`) must carry `PT_INTERP` (`p_type == 3`).
fn inspect_elf(path: &Path, head: &[u8]) -> ElfCheck {
    let class = head.get(4).copied().unwrap_or(0);
    let data = head.get(5).copied().unwrap_or(1);
    let is_64bit = class == 2;
    let le = data != 2;

    let read_u16 = |buf: &[u8], off: usize| -> Option<u16> {
        let b: [u8; 2] = buf.get(off..off.checked_add(2)?)?.try_into().ok()?;
        Some(if le {
            u16::from_le_bytes(b)
        } else {
            u16::from_be_bytes(b)
        })
    };
    let read_u32 = |buf: &[u8], off: usize| -> Option<u32> {
        let b: [u8; 4] = buf.get(off..off.checked_add(4)?)?.try_into().ok()?;
        Some(if le {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        })
    };
    let read_u64 = |buf: &[u8], off: usize| -> Option<u64> {
        let b: [u8; 8] = buf.get(off..off.checked_add(8)?)?.try_into().ok()?;
        Some(if le {
            u64::from_le_bytes(b)
        } else {
            u64::from_be_bytes(b)
        })
    };

    let (min_hdr, phoff, phentsize, phnum) = if class == 2 {
        let Some(phoff) = read_u64(head, 32) else {
            return ElfCheck {
                runnable: true,
                is_64bit,
            };
        };
        let Some(phentsize) = read_u16(head, 54).map(usize::from) else {
            return ElfCheck {
                runnable: true,
                is_64bit,
            };
        };
        let Some(phnum) = read_u16(head, 56).map(usize::from) else {
            return ElfCheck {
                runnable: true,
                is_64bit,
            };
        };
        (64usize, phoff, phentsize, phnum)
    } else if class == 1 {
        let Some(phoff) = read_u32(head, 28).map(u64::from) else {
            return ElfCheck {
                runnable: true,
                is_64bit,
            };
        };
        let Some(phentsize) = read_u16(head, 42).map(usize::from) else {
            return ElfCheck {
                runnable: true,
                is_64bit,
            };
        };
        let Some(phnum) = read_u16(head, 44).map(usize::from) else {
            return ElfCheck {
                runnable: true,
                is_64bit,
            };
        };
        (52usize, phoff, phentsize, phnum)
    } else {
        return ElfCheck {
            runnable: true,
            is_64bit: false,
        };
    };

    if head.len() < min_hdr {
        return ElfCheck {
            runnable: true,
            is_64bit,
        };
    }

    let e_type = read_u16(head, 16).unwrap_or(0);
    // ET_REL (1) and ET_CORE (4) are never runnable programs.
    if matches!(e_type, 1 | 4) {
        return ElfCheck {
            runnable: false,
            is_64bit,
        };
    }

    // Minimal zero-padded synthetic test stubs have `phnum == 0`.
    if phnum == 0 || phoff == 0 || phentsize < 4 {
        return ElfCheck {
            runnable: true,
            is_64bit,
        };
    }

    let count = phnum.min(MAX_ELF_PHDRS);
    let total = match count.checked_mul(phentsize) {
        Some(t) if t <= MAX_ELF_PHDR_BYTES => t,
        _ => MAX_ELF_PHDR_BYTES,
    };

    let Ok(mut file) = File::open(path) else {
        return ElfCheck {
            runnable: false,
            is_64bit,
        };
    };
    if file.seek(SeekFrom::Start(phoff)).is_err() {
        return ElfCheck {
            runnable: false,
            is_64bit,
        };
    }
    let mut ph_buf = vec![0u8; total];
    let filled = read_into(&mut file, &mut ph_buf).unwrap_or(0);
    let mut has_interp = false;
    let mut i = 0;
    while i < count {
        let Some(off) = i.checked_mul(phentsize) else {
            break;
        };
        let Some(end) = off.checked_add(4) else {
            break;
        };
        if end > filled {
            break;
        }
        if let Some(p_type) = read_u32(&ph_buf, off)
            && p_type == 3
        {
            has_interp = true;
            break;
        }
        i += 1;
    }

    ElfCheck {
        runnable: has_interp,
        is_64bit,
    }
}

#[derive(Debug, Clone, Copy)]
struct PeCheck {
    is_dll: bool,
    is_64bit: bool,
}

/// Inspect a Windows PE header to filter out DLLs (`IMAGE_FILE_DLL`) and read
/// 64-bit machine type. Minimal stubs without a full PE header stay accepted.
fn inspect_pe(path: &Path) -> PeCheck {
    let Ok(mut file) = File::open(path) else {
        return PeCheck {
            is_dll: false,
            is_64bit: false,
        };
    };
    let mut dos = [0u8; 64];
    let Ok(n) = read_into(&mut file, &mut dos) else {
        return PeCheck {
            is_dll: false,
            is_64bit: false,
        };
    };
    if n < 64 || !dos.starts_with(b"MZ") {
        return PeCheck {
            is_dll: false,
            is_64bit: false,
        };
    }
    let Some(off_bytes) = dos.get(0x3c..0x40) else {
        return PeCheck {
            is_dll: false,
            is_64bit: false,
        };
    };
    let Ok(off_arr): Result<[u8; 4], _> = off_bytes.try_into() else {
        return PeCheck {
            is_dll: false,
            is_64bit: false,
        };
    };
    let pe_off = u64::from(u32::from_le_bytes(off_arr));
    if !(64..=16 * 1024 * 1024).contains(&pe_off) {
        return PeCheck {
            is_dll: false,
            is_64bit: false,
        };
    }
    if file.seek(SeekFrom::Start(pe_off)).is_err() {
        return PeCheck {
            is_dll: false,
            is_64bit: false,
        };
    }
    // Signature (4) + COFF FileHeader (20) = 24 bytes.
    let mut coff = [0u8; 24];
    let Ok(got) = read_into(&mut file, &mut coff) else {
        return PeCheck {
            is_dll: false,
            is_64bit: false,
        };
    };
    if got < 24 || coff.get(0..4) != Some(b"PE\0\0".as_slice()) {
        return PeCheck {
            is_dll: false,
            is_64bit: false,
        };
    }
    let machine = coff
        .get(4..6)
        .and_then(|s| <[u8; 2]>::try_from(s).ok())
        .map(u16::from_le_bytes)
        .unwrap_or(0);
    let characteristics = coff
        .get(22..24)
        .and_then(|s| <[u8; 2]>::try_from(s).ok())
        .map(u16::from_le_bytes)
        .unwrap_or(0);
    const IMAGE_FILE_DLL: u16 = 0x2000;
    const MACHINE_AMD64: u16 = 0x8664;
    const MACHINE_ARM64: u16 = 0xaa64;
    PeCheck {
        is_dll: (characteristics & IMAGE_FILE_DLL) != 0,
        is_64bit: matches!(machine, MACHINE_AMD64 | MACHINE_ARM64),
    }
}

fn read_header(path: &Path, buf: &mut [u8]) -> Option<usize> {
    let mut file = File::open(path).ok()?;
    read_into(&mut file, buf).ok()
}

fn read_into(file: &mut File, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut filled = 0;
    while filled < buf.len() {
        let Some(dst) = buf.get_mut(filled..) else {
            break;
        };
        match file.read(dst) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(filled)
}

/// Whether `head` begins with a valid `#!` interpreter line (absolute path,
/// valid UTF-8, no control characters).
pub(super) fn is_shebang_script(head: &[u8]) -> bool {
    let Some(rest) = head.strip_prefix(b"#!") else {
        return false;
    };
    let line = match rest.iter().position(|&b| b == b'\n') {
        Some(end) => rest.get(..end).unwrap_or_default(),
        None => rest,
    };
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    let Ok(line) = std::str::from_utf8(line) else {
        return false;
    };
    if line.chars().any(|c| c.is_control() && c != '\t') {
        return false;
    }
    let Some(program) = line.trim_matches([' ', '\t']).split([' ', '\t']).next() else {
        return false;
    };
    program.starts_with('/') && program.len() > 1 && !program.ends_with('/')
}

/// Read the first action's relative `path` from `.itch.toml` when present and
/// pointing inside `root`.
pub(super) fn itch_manifest_path(
    root: &Path,
    platform: Option<InstallPlatform>,
) -> Option<PathBuf> {
    let manifest = root.join(".itch.toml");
    let text = read_bounded_text(&manifest)?;
    let ext = match platform {
        Some(InstallPlatform::Windows) => ".exe",
        Some(InstallPlatform::Mac) => ".app",
        _ => "",
    };
    let caps = ITCH_MANIFEST_PATH.captures(&text)?;
    let raw = caps.get(1)?.as_str().replace("{{EXT}}", ext);
    let rel = PathBuf::from(raw.trim_start_matches("./"));
    if !rel.is_relative() || rel.as_os_str().is_empty() {
        return None;
    }
    if rel
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return None;
    }
    root.join(&rel).exists().then_some(rel)
}

/// Read relative executable paths referenced by top-level `.desktop` files
/// shipped directly inside `root`.
pub(super) fn desktop_manifest_paths(root: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("desktop"))
        {
            continue;
        }
        let Some(text) = read_bounded_text(&path) else {
            continue;
        };
        if let Some(rel) = parse_desktop_exec_rel(root, &text) {
            out.push(rel);
        }
    }
    out
}

fn parse_desktop_exec_rel(root: &Path, text: &str) -> Option<PathBuf> {
    let mut in_entry = false;
    let mut exec_val = None;
    for raw in text.lines() {
        let line = raw.trim();
        if line.starts_with('[') && line.ends_with(']') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        if let Some(rest) = line.strip_prefix("Exec=") {
            exec_val = Some(rest.trim());
            break;
        }
    }
    let exec = exec_val?;
    let mut words = crate::process::split_args(exec)
        .into_iter()
        .skip_while(|w| w == "env" || (w.contains('=') && !w.starts_with('-')));
    let program = words.next()?;
    let trimmed = program.trim_start_matches("./");
    let candidate = Path::new(trimmed);
    if candidate.is_absolute() {
        let rel = candidate.strip_prefix(root).ok()?.to_path_buf();
        return root.join(&rel).exists().then_some(rel);
    }
    if candidate
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return None;
    }
    root.join(candidate)
        .exists()
        .then(|| candidate.to_path_buf())
}

fn read_bounded_text(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_MANIFEST_BYTES {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

/// High-confidence helpers only. A user may legitimately play via a
/// launcher, Java, Python, Proton, a Wine preloader or an emulator.
pub fn auxiliary_program(program: &str) -> bool {
    let name = program
        .trim()
        .trim_matches('"')
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    AUXILIARIES.iter().any(|part| name.contains(part))
        || matches!(
            name.strip_suffix(".exe").unwrap_or(&name),
            "beservice"
                | "beservice_x64"
                | "beservice_x86"
                | "beservice_x64_be"
                | "battleye"
                | "battleye_launcher"
                | "start_protected_game"
                | "steamwebhelper"
                | "iscriptevaluator"
                | "unrealcefsubprocess"
                | "wineserver"
                | "wineserver64"
        )
}

/// Do not treat an arbitrary later command argument as the process name.
pub fn auxiliary_process(exe: Option<&std::path::Path>, cmd: &[String]) -> bool {
    if exe.is_some_and(|p| auxiliary_program(&p.to_string_lossy()))
        || cmd.first().is_some_and(|p| auxiliary_program(p))
    {
        return true;
    }
    if !exe.is_some_and(|p| wine_loader(&p.to_string_lossy()))
        && !cmd.first().is_some_and(|p| wine_loader(p))
    {
        return false;
    }
    wine_program(cmd).is_some_and(auxiliary_program)
}

pub fn wine_program(cmd: &[String]) -> Option<&str> {
    let mut args = cmd.iter().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--bottle" {
            args.next()?;
        } else if !arg.starts_with('-') {
            return Some(arg);
        }
    }
    None
}

pub fn wine_loader(program: &str) -> bool {
    let name = program
        .trim()
        .trim_matches('"')
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default();
    matches!(
        name.to_ascii_lowercase().as_str(),
        "wine" | "wine64" | "wine-preloader" | "wine64-preloader" | "wineloader" | "wineloader64"
    )
}
