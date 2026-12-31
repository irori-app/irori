//! Deterministic discovery of bundled Windows redistributables inside
//! non-manifested game folders (itch.io, ZOOM Platform, sideloaded games).
//!
//! Combines strict filename allowlisting, confined `installscript.vdf` hints,
//! and static/delay-load PE header inspection ([`super::pe`]) to identify
//! prerequisites without blind heuristic execution. Never executes installers
//! automatically: callers present discovered items for an explicit 1-click
//! user action.

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use irori_core_io::archive_guard::relative_entry_path;
use serde::{Deserialize, Serialize};

use super::pe::{self, Machine};

/// Marker file recording bundled redistributables installed into a prefix (or
/// game folder on native Windows).
pub const BUNDLED_REDIST_MARKER: &str = ".irori-bundled-redist.json";

/// Max filesystem entries walked while looking for redistributables or PE files.
const MAX_WALK_ENTRIES: usize = 512;
const MAX_REDIST_DEPTH: usize = 4;
const MAX_PE_FILES: usize = 64;

/// Known safe redistributable families with tested unattended arguments.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RedistFamily {
    VcRedistX64,
    VcRedistX86,
    DirectX,
    Ue4Prereq,
    OpenAl,
    PhysX,
}

impl RedistFamily {
    pub fn label(self) -> &'static str {
        match self {
            Self::VcRedistX64 => "Visual C++ Redistributable (x64)",
            Self::VcRedistX86 => "Visual C++ Redistributable (x86)",
            Self::DirectX => "DirectX Runtime",
            Self::Ue4Prereq => "Unreal Engine Prerequisites",
            Self::OpenAl => "OpenAL Runtime",
            Self::PhysX => "NVIDIA PhysX Runtime",
        }
    }

    /// Whether the installer is an MSI package invoked via `msiexec /i`.
    pub fn is_msi(self) -> bool {
        self == Self::PhysX
    }
}

/// How strongly a bundled installer was linked to the game's binaries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RedistMatch {
    /// Confirmed by static/delay-load PE imports or a confined `installscript.vdf`.
    RequiredByImports,
    /// Found in a known redist folder, not proven by static PE imports.
    OptionalBundled,
}

/// One discovered bundled prerequisite installer inside a game directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BundledRedist {
    /// Relative path inside the game's install directory.
    pub rel_path: PathBuf,
    pub label: String,
    pub family: RedistFamily,
    pub match_kind: RedistMatch,
    /// Fixed, tested unattended arguments for this installer family.
    pub silent_args: Vec<String>,
    /// File length in bytes (part of the per-prefix completion fingerprint).
    pub file_size: u64,
    /// Already installed into this prefix (or already present in native Windows).
    pub already_installed: bool,
}

/// Persisted completion record per prefix.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BundledRedistRecord {
    /// Normalized relative path -> installed file size.
    pub installed: BTreeMap<String, u64>,
}

impl BundledRedistRecord {
    pub fn load(marker: &Path) -> Self {
        std::fs::read(marker)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, marker: &Path) -> std::io::Result<()> {
        if let Some(parent) = marker.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let bytes = serde_json::to_vec_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        std::fs::write(marker, bytes)
    }

    pub fn key(rel_path: &Path) -> String {
        rel_path
            .to_string_lossy()
            .replace('\\', "/")
            .to_ascii_lowercase()
    }

    pub fn contains(&self, rel_path: &Path, size: u64) -> bool {
        self.installed.get(&Self::key(rel_path)) == Some(&size)
    }

    pub fn mark_installed(&mut self, rel_path: &Path, size: u64) {
        self.installed.insert(Self::key(rel_path), size);
    }
}

/// Folders commonly holding bundled prerequisites.
const REDIST_DIRS: &[&str] = &[
    "_commonredist",
    "commonredist",
    "redist",
    "redistributables",
    "prerequisites",
    "_redist",
    "support",
    "engine",
];

/// Discover bundled redistributable installers under `install_dir`, matching
/// them against PE headers of `primary_exe` (plus immediate binaries/plugins)
/// and any confined `installscript.vdf` hints.
///
/// On Wine/Proton (`prefix.is_some()`), completion is read strictly from
/// `<prefix>/.irori-bundled-redist.json` and `winetricks.log` (never from
/// `drive_c/windows/system32`, where Wine ships builtin stub DLLs).
pub fn scan(
    install_dir: &Path,
    primary_exe: Option<&Path>,
    prefix: Option<&Path>,
) -> Vec<BundledRedist> {
    if !install_dir.is_dir() {
        return Vec::new();
    }
    let marker = prefix
        .map(|p| p.join(BUNDLED_REDIST_MARKER))
        .unwrap_or_else(|| install_dir.join(BUNDLED_REDIST_MARKER));
    let record = BundledRedistRecord::load(&marker);
    let winetricks_verbs = prefix.map(read_winetricks_verbs).unwrap_or_default();

    let (required_families, game_local_dlls) = collect_pe_requirements(install_dir, primary_exe);
    let vdf_hints = collect_vdf_hints(install_dir);

    let mut raw_files = Vec::new();
    let mut visited = 0usize;
    walk_for_redists(install_dir, install_dir, 0, &mut visited, &mut raw_files);

    let mut out = Vec::new();
    let mut seen_rel = HashSet::new();
    for path in raw_files {
        let Ok(rel) = path.strip_prefix(install_dir) else {
            continue;
        };
        let Some(confined) = relative_entry_path(rel) else {
            continue;
        };
        let key = BundledRedistRecord::key(&confined);
        if !seen_rel.insert(key.clone()) {
            continue;
        }
        let Some((family, silent_args)) = classify_installer(&confined) else {
            continue;
        };
        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        let match_kind = if required_families.contains(&family)
            || vdf_hints.contains(&key)
            || (family == RedistFamily::Ue4Prereq && has_unreal_layout(install_dir))
        {
            RedistMatch::RequiredByImports
        } else {
            RedistMatch::OptionalBundled
        };
        let already_installed = record.contains(&confined, size)
            || covered_by_winetricks(family, &winetricks_verbs)
            || (prefix.is_none() && covered_by_native_windows(family, &game_local_dlls));
        let label = format!(
            "{} ({})",
            family.label(),
            confined
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        );
        out.push(BundledRedist {
            rel_path: confined,
            label,
            family,
            match_kind,
            silent_args,
            file_size: size,
            already_installed,
        });
    }

    irori_core::util::sort_by(&mut out, |a, b| {
        a.already_installed
            .cmp(&b.already_installed)
            .then(a.match_kind.cmp(&b.match_kind))
            .then(a.family.cmp(&b.family))
            .then(a.rel_path.cmp(&b.rel_path))
    });
    out
}

/// Strictly allowlist safe redistributable filenames and return their family
/// plus fixed unattended arguments. Never matches uninstallers, crash handlers,
/// `dxwebsetup`, or legacy `.NET` (`dotnetfx*`).
pub fn classify_installer(rel_path: &Path) -> Option<(RedistFamily, Vec<String>)> {
    let name = rel_path.file_name()?.to_string_lossy().to_ascii_lowercase();
    if name.starts_with("unins")
        || name.contains("uninstall")
        || name.contains("crash")
        || name.contains("dotnet")
        || name.contains("ndp")
        || name.contains("dxwebsetup")
    {
        return None;
    }
    if name.ends_with(".exe") {
        if name == "dxsetup.exe" {
            return Some((RedistFamily::DirectX, vec!["/silent".into()]));
        }
        if name.starts_with("ue4prereqsetup") || name.starts_with("ueprereqsetup") {
            return Some((
                RedistFamily::Ue4Prereq,
                vec!["/quiet".into(), "/norestart".into()],
            ));
        }
        if name == "oalinst.exe" {
            return Some((RedistFamily::OpenAl, vec!["/s".into()]));
        }
        if name.contains("vcredist") || name.contains("vc_redist") {
            let legacy = ["2005", "2008", "2010", "2012", "2013"]
                .iter()
                .any(|y| name.contains(y) || rel_path.to_string_lossy().contains(y));
            let args = if legacy {
                vec!["/q".into(), "/norestart".into()]
            } else {
                vec!["/install".into(), "/quiet".into(), "/norestart".into()]
            };
            if name.contains("x64") || name.contains("64") {
                return Some((RedistFamily::VcRedistX64, args));
            }
            if name.contains("x86") || name.contains("32") {
                return Some((RedistFamily::VcRedistX86, args));
            }
            return None;
        }
    } else if name.ends_with(".msi") && name.contains("physx") {
        return Some((RedistFamily::PhysX, vec!["/qn".into(), "/norestart".into()]));
    }
    None
}

fn walk_for_redists(
    root: &Path,
    dir: &Path,
    depth: usize,
    visited: &mut usize,
    out: &mut Vec<PathBuf>,
) {
    if depth > MAX_REDIST_DEPTH || *visited >= MAX_WALK_ENTRIES {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = rd.flatten().collect();
    irori_core::util::sort_by_key(&mut entries, |e| e.file_name());
    for entry in entries {
        if *visited >= MAX_WALK_ENTRIES {
            break;
        }
        *visited += 1;
        let Ok(ty) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if ty.is_dir() {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            // At depth 0, only descend into known redist directories (avoiding
            // walking huge asset trees). Inside a redist directory, descend freely
            // up to MAX_REDIST_DEPTH.
            if depth == 0 && !REDIST_DIRS.iter().any(|d| name == *d) {
                continue;
            }
            walk_for_redists(root, &path, depth + 1, visited, out);
        } else if ty.is_file()
            && let Ok(rel) = path.strip_prefix(root)
            && classify_installer(rel).is_some()
        {
            out.push(path);
        }
    }
}

/// Parse `installscript.vdf` hints strictly confined inside `install_dir`.
/// Never trusts arbitrary commands or paths escaping `install_dir`.
fn collect_vdf_hints(install_dir: &Path) -> HashSet<String> {
    let mut vdf_files = Vec::new();
    let mut visited = 0usize;
    walk_vdf(install_dir, 0, &mut visited, &mut vdf_files);

    let mut hints = HashSet::new();
    for vdf in vdf_files {
        let Ok(bytes) = std::fs::read(&vdf) else {
            continue;
        };
        if bytes.len() > 256 * 1024 {
            continue;
        }
        let text = String::from_utf8_lossy(&bytes);
        let parent = vdf.parent().unwrap_or(install_dir);
        for raw in extract_vdf_values(&text) {
            let cleaned = raw
                .replace("%INSTALLDIR%", "")
                .trim_start_matches(['/', '\\'])
                .replace('\\', "/");
            if cleaned.is_empty() {
                continue;
            }
            // Try relative to install_dir first, then relative to the vdf's folder.
            let candidate = if let Some(rel) = relative_entry_path(Path::new(&cleaned))
                && install_dir.join(&rel).is_file()
            {
                Some(rel)
            } else if let Some(rel_local) = relative_entry_path(Path::new(&cleaned))
                && let Ok(rel_from_root) = parent.join(&rel_local).strip_prefix(install_dir)
                && let Some(confined) = relative_entry_path(rel_from_root)
                && install_dir.join(&confined).is_file()
            {
                Some(confined)
            } else {
                None
            };
            if let Some(rel) = candidate
                && classify_installer(&rel).is_some()
            {
                hints.insert(BundledRedistRecord::key(&rel));
            }
        }
    }
    hints
}

fn walk_vdf(dir: &Path, depth: usize, visited: &mut usize, out: &mut Vec<PathBuf>) {
    if depth > 3 || *visited >= MAX_WALK_ENTRIES {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        if *visited >= MAX_WALK_ENTRIES {
            break;
        }
        *visited += 1;
        let Ok(ty) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if ty.is_dir() {
            if depth == 0 && !REDIST_DIRS.iter().any(|d| name == *d) {
                continue;
            }
            walk_vdf(&path, depth + 1, visited, out);
        } else if ty.is_file() && name.ends_with(".vdf") && name.contains("installscript") {
            out.push(path);
        }
    }
}

/// Extract quoted value tokens from a Valve VDF file whose values end in `.exe` or `.msi`.
fn extract_vdf_values(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        let mut tokens = Vec::new();
        let mut chars = line.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '"' {
                let mut val = String::new();
                while let Some(next) = chars.next() {
                    if next == '\\' {
                        if let Some(esc) = chars.next() {
                            val.push(esc);
                        }
                    } else if next == '"' {
                        break;
                    } else {
                        val.push(next);
                    }
                }
                tokens.push(val);
            }
        }
        if tokens.len() >= 2 {
            let val = &tokens[1];
            let lower = val.to_ascii_lowercase();
            if lower.ends_with(".exe") || lower.ends_with(".msi") {
                out.push(val.clone());
            }
        }
    }
    out
}

/// Inspect `primary_exe` and immediate binary/plugin DLLs to map static and
/// delay-load PE imports to required redistributable families.
fn collect_pe_requirements(
    install_dir: &Path,
    primary_exe: Option<&Path>,
) -> (BTreeSet<RedistFamily>, HashSet<String>) {
    let mut local_dlls = HashSet::new();
    let mut binaries = Vec::new();
    if let Some(exe) = primary_exe
        && exe.is_file()
    {
        binaries.push(exe.to_path_buf());
        if let Some(parent) = exe.parent() {
            collect_dir_pe_files(parent, &mut binaries, &mut local_dlls);
        }
    }
    collect_dir_pe_files(install_dir, &mut binaries, &mut local_dlls);

    // Check common engine binary/plugin subdirectories (Unity *_Data/Plugins,
    // Unreal Engine/Binaries, bin/).
    if let Ok(rd) = std::fs::read_dir(install_dir) {
        for entry in rd.flatten() {
            if binaries.len() >= MAX_PE_FILES {
                break;
            }
            let Ok(ty) = entry.file_type() else {
                continue;
            };
            if !ty.is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            let path = entry.path();
            if name == "bin" || name == "binaries" {
                collect_dir_pe_files(&path, &mut binaries, &mut local_dlls);
            } else if name.ends_with("_data") {
                let plugins = path.join("Plugins");
                collect_dir_pe_files(&plugins, &mut binaries, &mut local_dlls);
                collect_dir_pe_files(&plugins.join("x86_64"), &mut binaries, &mut local_dlls);
                collect_dir_pe_files(&plugins.join("x86"), &mut binaries, &mut local_dlls);
            } else if name == "engine" {
                collect_dir_pe_files(&path.join("Binaries/Win64"), &mut binaries, &mut local_dlls);
                collect_dir_pe_files(&path.join("Binaries/Win32"), &mut binaries, &mut local_dlls);
            }
        }
    }

    let mut required = BTreeSet::new();
    let mut seen = HashSet::new();
    for bin in binaries.into_iter().take(MAX_PE_FILES) {
        if !seen.insert(bin.clone()) {
            continue;
        }
        let Some(info) = pe::read_file(&bin) else {
            continue;
        };
        for dll in &info.imports {
            if local_dlls.contains(dll) {
                continue;
            }
            if let Some(family) = dll_to_family(dll, info.machine) {
                required.insert(family);
            }
        }
    }
    (required, local_dlls)
}

fn collect_dir_pe_files(dir: &Path, binaries: &mut Vec<PathBuf>, local_dlls: &mut HashSet<String>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let Ok(ty) = entry.file_type() else {
            continue;
        };
        if !ty.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if name.ends_with(".dll") {
            local_dlls.insert(name);
            if binaries.len() < MAX_PE_FILES {
                binaries.push(entry.path());
            }
        } else if name.ends_with(".exe")
            && classify_installer(Path::new(&name)).is_none()
            && !name.starts_with("unins")
            && binaries.len() < MAX_PE_FILES
        {
            binaries.push(entry.path());
        }
    }
}

fn dll_to_family(dll: &str, machine: Machine) -> Option<RedistFamily> {
    let is_vc = [
        "vcruntime140",
        "msvcp140",
        "concrt140",
        "vcomp140",
        "msvcp120",
        "msvcr120",
        "msvcp110",
        "msvcr110",
        "msvcp100",
        "msvcr100",
    ]
    .iter()
    .any(|p| dll.starts_with(p));
    if is_vc {
        return match machine {
            Machine::X64 => Some(RedistFamily::VcRedistX64),
            Machine::X86 => Some(RedistFamily::VcRedistX86),
            _ => None,
        };
    }
    if ["d3dx9_", "d3dx10_", "d3dx11_", "xaudio2_7", "xinput1_3"]
        .iter()
        .any(|p| dll.starts_with(p))
    {
        return Some(RedistFamily::DirectX);
    }
    if dll.starts_with("openal32") {
        return Some(RedistFamily::OpenAl);
    }
    if dll.starts_with("physxloader") {
        return Some(RedistFamily::PhysX);
    }
    None
}

fn has_unreal_layout(install_dir: &Path) -> bool {
    install_dir.join("Engine/Binaries").is_dir()
}

fn read_winetricks_verbs(prefix: &Path) -> HashSet<String> {
    let candidates = [
        prefix.join("winetricks.log"),
        prefix.join("pfx/winetricks.log"),
    ];
    let mut verbs = HashSet::new();
    for path in candidates {
        if let Ok(text) = std::fs::read_to_string(path) {
            for line in text.lines() {
                let v = line.trim();
                if !v.is_empty() {
                    verbs.insert(v.to_ascii_lowercase());
                }
            }
        }
    }
    verbs
}

fn covered_by_winetricks(family: RedistFamily, verbs: &HashSet<String>) -> bool {
    match family {
        RedistFamily::VcRedistX64 | RedistFamily::VcRedistX86 => {
            verbs.contains("vcrun2022") || verbs.contains("vcrun2019")
        }
        RedistFamily::DirectX => verbs.contains("d3dx9") && verbs.contains("xact"),
        RedistFamily::PhysX => verbs.contains("physx"),
        RedistFamily::Ue4Prereq | RedistFamily::OpenAl => false,
    }
}

/// Only on native Windows (`cfg!(windows)`), check real `System32`/`SysWOW64`
/// to avoid prompting UAC for runtimes already installed on the machine.
/// Never runs on Wine/Proton (where Wine creates builtin stub DLLs).
#[cfg(windows)]
fn covered_by_native_windows(family: RedistFamily, _local_dlls: &HashSet<String>) -> bool {
    let Some(root) = std::env::var_os("SystemRoot") else {
        return false;
    };
    let root = PathBuf::from(root);
    match family {
        RedistFamily::VcRedistX64 => root.join("System32/vcruntime140.dll").is_file(),
        RedistFamily::VcRedistX86 => root.join("SysWOW64/vcruntime140.dll").is_file(),
        RedistFamily::DirectX => root.join("System32/d3dx9_43.dll").is_file(),
        RedistFamily::OpenAl => root.join("System32/OpenAL32.dll").is_file(),
        RedistFamily::Ue4Prereq | RedistFamily::PhysX => false,
    }
}

#[cfg(not(windows))]
fn covered_by_native_windows(_family: RedistFamily, _local_dlls: &HashSet<String>) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pe::build_test_pe;

    fn write_file(root: &Path, rel: &str, bytes: &[u8]) {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
    }

    #[test]
    fn matches_pe_imports_by_architecture_and_skips_dotnet_and_uninstallers() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let prefix = tempfile::tempdir().unwrap();

        // X64 game importing vcruntime140.dll and d3dx9_43.dll (and .NET header).
        let exe = build_test_pe(
            0x8664,
            true,
            &["kernel32.dll", "vcruntime140.dll", "d3dx9_43.dll"],
            true,
        );
        write_file(root, "Game.exe", &exe);
        write_file(root, "_CommonRedist/vcredist/2022/vc_redist.x64.exe", b"MZ");
        write_file(root, "_CommonRedist/vcredist/2022/vc_redist.x86.exe", b"MZ");
        write_file(root, "_CommonRedist/DirectX/Jun2010/DXSETUP.exe", b"MZ");
        write_file(root, "_CommonRedist/DotNet/4.8/NDP48-x86-x64.exe", b"MZ");
        write_file(root, "_CommonRedist/DotNet/dotnetfx35.exe", b"MZ");
        write_file(root, "_CommonRedist/DirectX/dxwebsetup.exe", b"MZ");
        write_file(root, "_CommonRedist/unins000.exe", b"MZ");

        // Even if Wine has builtin stub DLLs in system32, they must NOT skip setup.
        write_file(
            prefix.path(),
            "drive_c/windows/system32/vcruntime140.dll",
            b"stub",
        );

        let found = scan(root, Some(&root.join("Game.exe")), Some(prefix.path()));
        let paths: Vec<_> = found
            .iter()
            .map(|r| (r.family, r.match_kind, r.already_installed))
            .collect();
        assert_eq!(
            paths,
            vec![
                (
                    RedistFamily::VcRedistX64,
                    RedistMatch::RequiredByImports,
                    false
                ),
                (RedistFamily::DirectX, RedistMatch::RequiredByImports, false),
                (
                    RedistFamily::VcRedistX86,
                    RedistMatch::OptionalBundled,
                    false
                ),
            ]
        );
    }

    #[test]
    fn vdf_hints_confine_paths_and_refuse_escape_or_arbitrary_exes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write_file(root, "_CommonRedist/OpenAL/2.0.7.0/oalinst.exe", b"MZ");
        write_file(root, "_CommonRedist/evil.exe", b"MZ");
        write_file(
            root,
            "_CommonRedist/installscript.vdf",
            br#"
"InstallScript"
{
    "Run Process"
    {
        "OpenAL"
        {
            "process 1" "%INSTALLDIR%\\_CommonRedist\\OpenAL\\2.0.7.0\\oalinst.exe"
        }
        "Escape"
        {
            "process 1" "../../outside.exe"
        }
        "Arbitrary"
        {
            "process 1" "%INSTALLDIR%\\_CommonRedist\\evil.exe"
        }
    }
}
"#,
        );

        let found = scan(root, None, None);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].family, RedistFamily::OpenAl);
        assert_eq!(found[0].match_kind, RedistMatch::RequiredByImports);
    }

    #[test]
    fn marker_records_completed_installers_per_prefix() {
        let dir = tempfile::tempdir().unwrap();
        let prefix = tempfile::tempdir().unwrap();
        write_file(dir.path(), "redist/vc_redist.x64.exe", b"MZ12345");
        let exe = build_test_pe(0x8664, true, &["vcruntime140.dll"], false);
        write_file(dir.path(), "Game.exe", &exe);

        let before = scan(
            dir.path(),
            Some(&dir.path().join("Game.exe")),
            Some(prefix.path()),
        );
        assert_eq!(before.len(), 1);
        assert!(!before[0].already_installed);

        let marker = prefix.path().join(BUNDLED_REDIST_MARKER);
        let mut rec = BundledRedistRecord::default();
        rec.mark_installed(&before[0].rel_path, before[0].file_size);
        rec.save(&marker).unwrap();

        let after = scan(
            dir.path(),
            Some(&dir.path().join("Game.exe")),
            Some(prefix.path()),
        );
        assert_eq!(after.len(), 1);
        assert!(after[0].already_installed);
    }
}
