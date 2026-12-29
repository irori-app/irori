//! Why a game didn't start, worked out from what Irori can read: the game's
//! log, its program's imports, the winetricks components in its prefix, its
//! anticheat entry, the game's graphics and sync settings, the kernel's
//! memory-map limit and, for a missing Vulkan driver, the distribution and
//! GPU. Pure functions of those facts, so every rule is tested without a
//! display or a game.

use std::collections::HashSet;

use crate::deps::{RUNTIME_VERBS, verb_for_dll};
use crate::{Facts, diagnose};

/// Log lines kept as the evidence of one finding.
pub const MAX_EVIDENCE: usize = 3;
/// `vm.max_map_count` below which some engines (Source 2, Unreal 5, DayZ)
/// run out of memory maps.
pub const MAP_COUNT_WANTED: u64 = 1_048_576;
/// The value SteamOS, Fedora and Arch ship, which the explanation suggests.
pub const MAP_COUNT_RECOMMENDED: u64 = 2_147_483_642;

/// A likely cause of a failed start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LaunchHint {
    MissingExecutable,
    WrongWineBuild,
    /// A wineserver of another Wine version still runs for the prefix.
    WineserverMismatch,
    AntiCheat,
    MissingLibrary,
    MissingNativeLibrary,
    DotNet,
    Vulkan,
    /// Direct3D 12 failed under plain Wine with VKD3D-Proton off.
    Direct3D12,
    /// Wine's own Direct3D (wined3d) failed with DXVK off.
    Wined3d,
    BrokenPrefix,
    /// esync ran out of file descriptors.
    EsyncLimit,
    PermissionDenied,
    /// A program started alongside the game didn't start.
    ProgramFailed,
    /// `vm.max_map_count` is lower than some games need (Linux).
    MapCount,
    /// `kernel.yama.ptrace_scope` stops Wine reading another process's
    /// memory, so the Rockstar Games Launcher can't see that Epic started
    /// it and offers to buy the game (Linux).
    PtraceScope,
    /// MAKO Renderer exited because both MangoHud and Shaders (vkBasalt) were
    /// enabled at the same time (Linux).
    MakoShaderConflict,
    /// The game crashed and said so (an unhandled exception, a segfault).
    Crash,
}

impl LaunchHint {
    /// The hints a log line can show, in order.
    pub(crate) const FROM_LOG: [LaunchHint; 16] = [
        LaunchHint::MissingExecutable,
        LaunchHint::WrongWineBuild,
        LaunchHint::WineserverMismatch,
        LaunchHint::AntiCheat,
        LaunchHint::MissingLibrary,
        LaunchHint::MissingNativeLibrary,
        LaunchHint::DotNet,
        LaunchHint::Vulkan,
        LaunchHint::Direct3D12,
        LaunchHint::Wined3d,
        LaunchHint::BrokenPrefix,
        LaunchHint::EsyncLimit,
        LaunchHint::PermissionDenied,
        LaunchHint::ProgramFailed,
        LaunchHint::MakoShaderConflict,
        LaunchHint::Crash,
    ];

    /// Whether `lower` (a lower-case log line) shows this cause.
    pub(crate) fn matches(self, lower: &str) -> bool {
        let any = |needles: &[&str]| needles.iter().any(|n| lower.contains(n));
        match self {
            LaunchHint::MissingExecutable => {
                any(&[
                    "wine: cannot find",
                    "could not find the program",
                    "shellexecuteex failed: file not found",
                    "application could not be started",
                    ": command not found",
                ]) || (lower.contains("no such file or directory")
                    && (lower.starts_with("sh:")
                        || lower.starts_with("bash:")
                        || lower.contains("exec")))
            }
            LaunchHint::WrongWineBuild => {
                any(&["cannot support 64-bit applications", "wrong elf class"])
                    || (lower.contains("version mismatch") && !is_server_clash(lower))
            }
            LaunchHint::WineserverMismatch => is_server_clash(lower),
            LaunchHint::AntiCheat => any(&["easyanticheat", "battleye", "eac_launcher"]),
            LaunchHint::MissingLibrary => {
                (is_missing_dll_line(lower)
                    && !lower.contains("mscoree")
                    && !lower.contains("hostfxr")
                    && !lower.contains("coreclr"))
                    || (lower.contains("err:font:") && lower.contains("not found"))
            }
            LaunchHint::MissingNativeLibrary => any(&["error while loading shared libraries"]),
            LaunchHint::DotNet => any(&[
                "err:mscoree",
                "mscoree.dll",
                ".net framework",
                "hostfxr.dll",
                "coreclr.dll",
                ".net desktop runtime",
                "you must install .net",
            ]),
            LaunchHint::Vulkan => any(&[
                "vk_error_incompatible_driver",
                "vk_error_initialization_failed",
                "failed to load vulkan",
                "failed to create vulkan instance",
                "cannot determine ld.so for i386-linux-gnu",
                "no vulkan",
                "dxvk: no adapters",
            ]),
            LaunchHint::Direct3D12 => {
                lower.contains("err:d3d12")
                    || lower.contains("d3d12createdevice")
                    || ((lower.contains("d3d12")
                        || lower.contains("directx 12")
                        || lower.contains("dx12"))
                        && any(&["failed", "not supported", "unsupported", "required"]))
            }
            LaunchHint::Wined3d => {
                lower.contains("err:wined3d")
                    || (lower.contains("wined3d") && any(&["failed", "unsupported", "no suitable"]))
            }
            LaunchHint::BrokenPrefix => {
                lower.contains("could not load kernel32.dll")
                    || (lower.contains("wine client error") && !is_server_clash(lower))
            }
            LaunchHint::EsyncLimit => {
                (lower.contains("esync") || lower.contains("eventfd"))
                    && (lower.contains("too many open files") || lower.contains("emfile"))
            }
            LaunchHint::PermissionDenied => any(&["permission denied"]),
            // Irori's own line when a program alongside fails to start.
            LaunchHint::ProgramFailed => lower.starts_with("could not start "),
            LaunchHint::MakoShaderConflict => {
                lower.contains("mako renderer")
                    && lower.contains("mangohud")
                    && lower.contains("shaders")
                    && lower.contains("cannot be enabled together")
            }
            LaunchHint::MapCount | LaunchHint::PtraceScope => false,
            LaunchHint::Crash => any(&[
                "unhandled exception",
                "unhandled page fault",
                "segmentation fault",
                "core dumped",
                "fatal error",
            ]),
        }
    }
}

/// Wine's client meeting a wineserver of another version: `wine client
/// error:0: version mismatch 768/824. Your wineserver binary was not upgraded
/// correctly, … Or maybe the wrong wineserver is still running?`
pub(crate) fn is_server_clash(lower: &str) -> bool {
    (lower.contains("version mismatch")
        && (lower.contains("wine client error") || lower.contains("wineserver")))
        || lower.contains("wrong wineserver is still running")
        || lower.contains("wineserver binary was not upgraded")
}

/// A line where Wine's loader says a DLL, or a function of one, is missing.
/// `WINEDEBUG=-all,err+module`, Irori's default, keeps these lines.
pub(crate) fn is_missing_dll_line(lower: &str) -> bool {
    lower.contains("err:module:import_dll")
        || lower.contains("err:module:load_dll")
        || (lower.contains("unimplemented function") && lower.contains(".dll"))
}

/// The DLL a loader error names: `Library MSVCP140.dll (which is needed by
/// …) not found` or `unimplemented function msvcp140.dll.?_Xbad_alloc…`.
pub(crate) fn dll_named(line: &str) -> Option<String> {
    let lower = line.to_ascii_lowercase();
    for marker in ["library ", "unimplemented function ", "failed to load "] {
        let Some((_, rest)) = lower.split_once(marker) else {
            continue;
        };
        let rest = rest
            .strip_prefix("l\"")
            .or_else(|| rest.strip_prefix('"'))
            .unwrap_or(rest);
        let name: String = rest
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '\\'))
            .collect();
        let name = name.rsplit('\\').next().unwrap_or_default();
        if let Some((stem, _)) = name.split_once(".dll")
            && !stem.is_empty()
        {
            return Some(format!("{stem}.dll"));
        }
    }
    None
}

/// The DLLs the log says are missing, lower case, in the order first named.
pub fn missing_dlls<'a>(lines: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut dlls = Vec::new();
    for line in lines {
        if !is_missing_dll_line(&line.to_ascii_lowercase()) {
            continue;
        }
        if let Some(dll) = dll_named(line)
            && !dlls.contains(&dll)
        {
            dlls.push(dll);
        }
    }
    dlls
}

/// Winetricks verbs that install the Windows libraries the log says are
/// missing, in the order first named.
pub fn runtime_verbs<'a>(lines: impl IntoIterator<Item = &'a str>) -> Vec<&'static str> {
    let mut verbs = Vec::new();
    for line in lines {
        let lower = line.to_ascii_lowercase();
        if !is_missing_dll_line(&lower) && !lower.contains("err:mscoree") {
            continue;
        }
        // The DLL the line names, not the one needing it; lines naming
        // none (`err:mscoree`) are searched for any known library.
        let found: Vec<&'static str> = match dll_named(line) {
            Some(dll) => verb_for_dll(&dll).into_iter().collect(),
            None => RUNTIME_VERBS
                .iter()
                .filter(|(dll, _)| lower.contains(dll))
                .map(|(_, verb)| *verb)
                .collect(),
        };
        for verb in found {
            if !verbs.contains(&verb) {
                verbs.push(verb);
            }
        }
    }
    verbs
}

/// Index of the first line the game itself wrote: Irori's log header (game,
/// paths, the settings as JSON) ends with the launch command. If the launch
/// fails before `Launch command:` is written, skip past `Settings: ` so header
/// fields such as `"battlEyeRuntime":true` never feed the hints.
pub fn game_output_start<'a>(lines: impl IntoIterator<Item = &'a str>) -> usize {
    let lines: Vec<&str> = lines.into_iter().collect();
    if let Some((i, _)) = lines
        .iter()
        .enumerate()
        .rfind(|(_, l)| l.starts_with("Launch command:"))
    {
        return i + 1;
    }
    if lines.first().is_some_and(|l| l.starts_with("Irori "))
        && let Some((i, _)) = lines
            .iter()
            .enumerate()
            .rfind(|(_, l)| l.starts_with("Settings: "))
    {
        return i + 1;
    }
    0
}

/// The likely causes found in `lines`, most telling first.
pub fn launch_hints<'a>(lines: impl IntoIterator<Item = &'a str>) -> Vec<LaunchHint> {
    let lines: Vec<String> = lines.into_iter().map(str::to_string).collect();
    let facts = Facts {
        lines,
        ..Default::default()
    };
    diagnose(&facts, &HashSet::new())
        .findings
        .into_iter()
        .map(|f| f.hint)
        .collect()
}

/// Parse `/proc/sys/vm/max_map_count`.
pub fn parse_map_count(text: &str) -> Option<u64> {
    text.trim().parse().ok()
}

/// Parse `/proc/sys/kernel/yama/ptrace_scope`.
pub fn parse_ptrace_scope(text: &str) -> Option<u8> {
    text.trim().parse().ok()
}

/// The `ptrace_scope` from which Wine may not read the memory of a process
/// it didn't start: 2 lets only administrators attach, 3 nobody.
pub const PTRACE_SCOPE_BLOCKING: u8 = 2;

/// Whether a line of the Rockstar Games Launcher's `launcher.log` says it
/// couldn't confirm that Epic started it, which ends in "Buy now".
pub(crate) fn ptrace_evidence(lower: &str) -> bool {
    lower.contains("not detected as parent process")
        || lower.contains("could not do openprocess on parent process")
        || lower.contains("relaunch from third party platform required")
}

/// The commands that lower `kernel.yama.ptrace_scope` to 1 (Wine traces
/// only its own processes, the default of most distributions): now, and
/// after restarts. At 3 the kernel refuses any change until a restart, so
/// only the second applies, then a restart.
pub fn ptrace_scope_commands(current: u8) -> Vec<String> {
    let keep = "echo 'kernel.yama.ptrace_scope = 1' | sudo tee /etc/sysctl.d/99-ptrace-scope.conf"
        .to_string();
    if current >= 3 {
        vec![keep]
    } else {
        vec!["sudo sysctl -w kernel.yama.ptrace_scope=1".into(), keep]
    }
}
