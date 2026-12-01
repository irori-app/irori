//! Why a game didn't start, worked out from what Irori can read: the game's
//! log, its program's imports, the winetricks components in its prefix, its
//! anticheat entry, the game's graphics and sync settings, the kernel's
//! memory-map limit and, for a missing Vulkan driver, the distribution and
//! GPU. Pure functions of those facts, so every rule is tested without a
//! display or a game.

use std::collections::HashSet;

use irori_extras::anticheat::{AntiCheatInfo, AntiCheatStatus};

pub use super::deps::verb_for_dll;
use super::deps::{
    self, MissingDep, RUNTIME_VERBS, VCRUN_140, missing_native_libs, native_lib_command,
    protontricks_command, verb_display_name, windows_redist_for_dll,
};
use super::pe::PeInfo;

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
    /// The game crashed and said so (an unhandled exception, a segfault).
    Crash,
}

impl LaunchHint {
    /// The hints a log line can show, in order.
    const FROM_LOG: [LaunchHint; 15] = [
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
        LaunchHint::Crash,
    ];

    /// Whether `lower` (a lower-case log line) shows this cause.
    fn matches(self, lower: &str) -> bool {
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
fn is_server_clash(lower: &str) -> bool {
    (lower.contains("version mismatch")
        && (lower.contains("wine client error") || lower.contains("wineserver")))
        || lower.contains("wrong wineserver is still running")
        || lower.contains("wineserver binary was not upgraded")
}

/// A line where Wine's loader says a DLL, or a function of one, is missing.
/// `WINEDEBUG=-all,err+module`, Irori's default, keeps these lines.
fn is_missing_dll_line(lower: &str) -> bool {
    lower.contains("err:module:import_dll")
        || lower.contains("err:module:load_dll")
        || (lower.contains("unimplemented function") && lower.contains(".dll"))
}

/// The DLL a loader error names: `Library MSVCP140.dll (which is needed by
/// …) not found` or `unimplemented function msvcp140.dll.?_Xbad_alloc…`.
fn dll_named(line: &str) -> Option<String> {
    let lower = line.to_ascii_lowercase();
    for marker in ["library ", "unimplemented function ", "failed to load "] {
        let Some(at) = lower.find(marker) else {
            continue;
        };
        let rest = &lower[at + marker.len()..];
        let rest = rest
            .strip_prefix("l\"")
            .or_else(|| rest.strip_prefix('"'))
            .unwrap_or(rest);
        let name: String = rest
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '\\'))
            .collect();
        let name = name.rsplit('\\').next().unwrap_or_default();
        if let Some(end) = name.find(".dll") {
            let dll = &name[..end + 4];
            if dll.len() > 4 {
                return Some(dll.to_string());
            }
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
/// paths, the settings as JSON) ends with the launch command. The header
/// would otherwise feed the hints, e.g. `"battlEyeRuntime":true`.
pub fn game_output_start<'a>(lines: impl IntoIterator<Item = &'a str>) -> usize {
    lines
        .into_iter()
        .enumerate()
        .filter(|(_, l)| l.starts_with("Launch command:"))
        .last()
        .map_or(0, |(i, _)| i + 1)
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
fn ptrace_evidence(lower: &str) -> bool {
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

/// What a finding knows besides its log lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Detail {
    /// The DLLs the log names as missing, and the verbs that would install
    /// them but are already in the prefix.
    Libraries {
        dlls: Vec<String>,
        installed: Vec<&'static str>,
    },
    /// The program imports these runtime DLLs and the prefix has none of
    /// Microsoft's versions from winetricks.
    ProgramLibraries { dlls: Vec<String> },
    /// The program is a .NET program and the prefix has no .NET Framework.
    DotNetProgram,
    /// The anticheat database's entry: the anticheats and their status.
    AntiCheat {
        names: Vec<String>,
        status: AntiCheatStatus,
    },
    /// `vm.max_map_count`'s value.
    MapCount { current: u64 },
    /// `kernel.yama.ptrace_scope`'s value.
    PtraceScope { current: u8 },
    /// The program uses this graphics API (`d3d12.dll`, `d3d11.dll`, …) and
    /// the translation layer that runs it well is off.
    ProgramGraphics { dll: String },
    /// The command that installs this system's Vulkan driver, when known.
    VulkanDriver { command: Option<String> },
    /// Fsync is already on, so the kernel lacks what it needs.
    EsyncWithFsync,
    /// Native Linux `.so` libraries missing, with optional distro install command.
    NativeLibraries {
        libs: Vec<String>,
        command: Option<String>,
    },
}

/// A one-click fix.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Fix {
    /// Install these winetricks verbs in the game's prefix, then try again.
    Winetricks(Vec<&'static str>),
    /// Copy the command that installs `protontricks` on this distro when a
    /// Steam game needs prefix verbs and `protontricks` is missing.
    InstallProtontricks(String),
    /// Open the official Microsoft redistributable download page (native Windows).
    OpenRedistUrl {
        label: &'static str,
        url: &'static str,
    },
    /// Copy the distro command that installs missing native Linux `.so` libraries.
    NativeLibraryCommand(String),
    /// Turn on the Easy Anti-Cheat and BattlEye runtimes, then try again.
    AntiCheatRuntimes,
    /// Verify the game's files and download broken ones.
    VerifyFiles,
    /// Start the game's own executable instead of the alternative one set.
    ClearTargetExe,
    /// Run a native game in the Steam Linux Runtime, then try again.
    SteamRuntime,
    /// Open the settings with the programs started alongside.
    ProgramSettings,
    /// Show how to raise `vm.max_map_count`. Irori never runs `sudo`; the
    /// user runs the commands.
    MapCount,
    /// Show how to lower `kernel.yama.ptrace_scope`. Irori never runs
    /// `sudo`; the user runs the commands.
    PtraceScope(u8),
    /// Turn on DXVK for the game, then try again.
    EnableDxvk,
    /// Turn on VKD3D-Proton for the game, then try again.
    EnableVkd3d,
    /// Turn esync off and fsync on for the game, then try again.
    UseFsync,
    /// Stop the wineserver still running for the prefix, then try again.
    StopWineserver,
    /// Copy the command that installs the Vulkan driver. Irori never runs
    /// `sudo`; the user runs it.
    VulkanDriver(String),
}

impl Fix {
    /// Identifies the fix among those tried this session.
    pub fn key(&self) -> String {
        match self {
            Fix::Winetricks(verbs) => format!("winetricks:{}", verbs.join(",")),
            Fix::InstallProtontricks(_) => "install-protontricks".into(),
            Fix::OpenRedistUrl { url, .. } => format!("redist:{url}"),
            Fix::NativeLibraryCommand(_) => "native-lib-cmd".into(),
            Fix::AntiCheatRuntimes => "anticheat-runtimes".into(),
            Fix::VerifyFiles => "verify".into(),
            Fix::ClearTargetExe => "target-exe".into(),
            Fix::SteamRuntime => "steam-runtime".into(),
            Fix::ProgramSettings => "programs".into(),
            Fix::MapCount => "map-count".into(),
            Fix::PtraceScope(_) => "ptrace-scope".into(),
            Fix::EnableDxvk => "dxvk".into(),
            Fix::EnableVkd3d => "vkd3d".into(),
            Fix::UseFsync => "fsync".into(),
            Fix::StopWineserver => "wineserver".into(),
            Fix::VulkanDriver(_) => "vulkan-driver".into(),
        }
    }

    /// Whether Irori can apply this fix directly in 1 click without asking the
    /// user to run an external terminal command.
    pub fn is_auto_applicable(&self) -> bool {
        matches!(
            self,
            Fix::Winetricks(_)
                | Fix::AntiCheatRuntimes
                | Fix::VerifyFiles
                | Fix::ClearTargetExe
                | Fix::SteamRuntime
                | Fix::EnableDxvk
                | Fix::EnableVkd3d
                | Fix::UseFsync
                | Fix::StopWineserver
                | Fix::OpenRedistUrl { .. }
        )
    }
}

/// The commands that raise `vm.max_map_count`: now, and after restarts.
pub fn map_count_commands() -> [String; 2] {
    [
        format!("sudo sysctl -w vm.max_map_count={MAP_COUNT_RECOMMENDED}"),
        format!(
            "echo 'vm.max_map_count = {MAP_COUNT_RECOMMENDED}' | sudo tee /etc/sysctl.d/80-gamecompatibility.conf"
        ),
    ]
}

/// A likely cause, what shows it and what may fix it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub hint: LaunchHint,
    /// The log lines that show it, trimmed; empty when the cause wasn't
    /// read from the log.
    pub evidence: Vec<String>,
    /// Zero-based index of the first matching line in `facts.lines` (add
    /// [`Diagnosis::output_offset`] to map into the full log file).
    pub evidence_line: Option<usize>,
    pub detail: Option<Detail>,
    /// Shown by the log, the exit code or a check; `false` when it is only
    /// worth checking (the program needs a runtime the prefix may lack).
    pub confirmed: bool,
    pub fixes: Vec<Fix>,
}

impl Finding {
    fn new(hint: LaunchHint) -> Self {
        Self {
            hint,
            evidence: Vec::new(),
            evidence_line: None,
            detail: None,
            confirmed: true,
            fixes: Vec::new(),
        }
    }

    /// The first line that shows it.
    pub fn line(&self) -> Option<&str> {
        self.evidence.first().map(String::as_str)
    }
}

/// What the fixes depend on besides the findings.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FixContext {
    pub needs_wine: bool,
    /// Irori installed the game and can verify its files.
    pub verifiable: bool,
    /// Irori can turn on the anticheat runtimes here (Linux).
    pub anticheat_runtimes_available: bool,
    /// Both anticheat runtimes are already on.
    pub anticheat_runtimes_on: bool,
    /// An alternative executable is set and doesn't exist.
    pub target_exe_missing: bool,
    /// The game's own program doesn't exist.
    pub exe_missing: bool,
    /// A native Linux build running without the Steam runtime.
    pub native_without_runtime: bool,
    /// The game runs through plain Wine on Linux, where Irori installs DXVK
    /// and VKD3D-Proton into the prefix when they are on (Proton brings its
    /// own).
    pub plain_wine: bool,
    pub dxvk_on: bool,
    pub vkd3d_on: bool,
    /// esync and fsync can be switched here (Linux).
    pub sync_switchable: bool,
    pub esync_on: bool,
    pub fsync_on: bool,
    /// True when running natively on Windows (allows official redist URL fixes).
    pub windows_host: bool,
    /// True for a Steam game on Linux when `protontricks` is not installed.
    pub steam_protontricks_missing: bool,
}

/// Everything the diagnosis reads.
#[derive(Debug, Clone, Default)]
pub struct Facts {
    /// What the game wrote (the log without Irori's header).
    pub lines: Vec<String>,
    /// Line index in the full log tail where `lines` begins.
    pub output_offset: usize,
    pub exit_code: Option<i32>,
    /// The headers of the program the launch starts.
    pub program: Option<PeInfo>,
    /// Verbs in the prefix's `winetricks.log`.
    pub installed_verbs: Vec<String>,
    pub anticheat: Option<AntiCheatInfo>,
    /// `vm.max_map_count` (Linux).
    pub map_count: Option<u64>,
    /// `kernel.yama.ptrace_scope` (Linux, with Yama).
    pub ptrace_scope: Option<u8>,
    /// A Rockstar title bought on Epic, which starts through the Rockstar
    /// Games Launcher under Wine.
    pub rockstar_from_epic: bool,
    /// The end of the Rockstar Games Launcher's `launcher.log` in the
    /// game's prefix.
    pub launcher_lines: Vec<String>,
    /// The command that installs the Vulkan driver for this distribution and
    /// GPU ([`vulkan_driver_command`]).
    pub vulkan_command: Option<String>,
    /// Distribution IDs from `os-release` (Linux) for package command hints.
    pub distro_ids: Vec<String>,
    pub context: FixContext,
}

/// A fix offered, and whether it was tried this session already.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfferedFix {
    pub fix: Fix,
    pub tried: bool,
}

/// The findings, most telling first, and every fix they offer, untried
/// ones first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Diagnosis {
    /// The code the game exited with, when known.
    pub exit_code: Option<i32>,
    /// Line index in the full log tail where game output starts.
    pub output_offset: usize,
    pub findings: Vec<Finding>,
    pub fixes: Vec<OfferedFix>,
    /// Deduplicated Windows runtime dependencies referenced by the log or PE.
    pub missing_deps: Vec<MissingDep>,
}

impl Diagnosis {
    /// First untried fix Irori can execute directly in 1 click.
    pub fn primary_auto_fix(&self) -> Option<&Fix> {
        self.fixes
            .iter()
            .find(|o| !o.tried && o.fix.is_auto_applicable())
            .or_else(|| self.fixes.iter().find(|o| o.fix.is_auto_applicable()))
            .map(|o| &o.fix)
    }

    /// Absolute line index in the full log tail for the first finding that has
    /// log evidence.
    pub fn first_evidence_line(&self) -> Option<usize> {
        self.findings
            .iter()
            .find_map(|f| f.evidence_line.map(|idx| self.output_offset + idx))
    }
}

/// Lines that suggest the game ran out of memory maps.
fn map_count_evidence(lower: &str) -> bool {
    [
        "out of memory",
        "failed to allocate",
        "could not allocate",
        "bad_alloc",
        "mmap",
        "virtual_alloc",
    ]
    .iter()
    .any(|n| lower.contains(n))
}

fn push_evidence(finding: &mut Finding, line: &str) {
    let line = line.trim();
    if finding.evidence.len() < MAX_EVIDENCE && !finding.evidence.iter().any(|l| l == line) {
        finding.evidence.push(line.to_string());
    }
}

/// Work out why the game didn't start. `tried` holds the [`Fix::key`]s
/// already tried this session; those fixes come last.
pub fn diagnose(facts: &Facts, tried: &HashSet<String>) -> Diagnosis {
    let ctx = facts.context;
    let installed: HashSet<String> = facts
        .installed_verbs
        .iter()
        .map(|v| v.trim().to_ascii_lowercase())
        .collect();
    let has_verb = |verb: &str| installed.contains(verb);

    let mut findings: Vec<Finding> = Vec::new();
    for (line_idx, line) in facts.lines.iter().enumerate() {
        let lower = line.to_ascii_lowercase();
        for hint in LaunchHint::FROM_LOG {
            if !hint.matches(&lower) {
                continue;
            }
            match findings.iter_mut().find(|f| f.hint == hint) {
                Some(f) => push_evidence(f, line),
                None => {
                    let mut f = Finding::new(hint);
                    f.evidence_line = Some(line_idx);
                    push_evidence(&mut f, line);
                    findings.push(f);
                }
            }
        }
    }
    let ensure = |findings: &mut Vec<Finding>, hint| {
        if !findings.iter().any(|f| f.hint == hint) {
            findings.push(Finding::new(hint));
        }
    };
    // The shell's "command not found" and "cannot execute".
    match facts.exit_code {
        Some(127) => ensure(&mut findings, LaunchHint::MissingExecutable),
        Some(126) => ensure(&mut findings, LaunchHint::PermissionDenied),
        _ => {}
    }
    if ctx.target_exe_missing || ctx.exe_missing {
        ensure(&mut findings, LaunchHint::MissingExecutable);
    }
    // A Direct3D failure only points at the translation layer when it is
    // off; with it on (or under Proton) the log line means something else.
    findings.retain(|f| match f.hint {
        LaunchHint::Direct3D12 => ctx.plain_wine && !ctx.vkd3d_on,
        LaunchHint::Wined3d => ctx.plain_wine && !ctx.dxvk_on,
        _ => true,
    });

    let lines = || facts.lines.iter().map(String::as_str);
    let verbs = runtime_verbs(lines());
    let dlls = missing_dlls(lines());
    let native_libs = missing_native_libs(lines());
    let distro_family = family(&facts.distro_ids);
    let mut missing_deps: Vec<MissingDep> = Vec::new();
    let mut push_dep = |trigger: String, verb: &'static str, already_installed: bool| {
        if !missing_deps.iter().any(|d| d.verb == verb) {
            missing_deps.push(MissingDep {
                label: verb_display_name(verb),
                trigger,
                verb,
                already_installed,
            });
        }
    };
    let push_verbs_fix = |fixes: &mut Vec<Fix>, wanted: Vec<&'static str>| {
        if wanted.is_empty() {
            return;
        }
        if ctx.steam_protontricks_missing
            && let Some(fam) = distro_family
        {
            fixes.push(Fix::InstallProtontricks(protontricks_command(fam)));
        } else {
            fixes.push(Fix::Winetricks(wanted));
        }
    };
    // The runtimes Irori can turn on are Easy Anti-Cheat's and BattlEye's.
    let uses_runtime_anticheat = facts.anticheat.as_ref().is_some_and(|ac| {
        ac.anticheats.iter().any(|n| {
            let n = n.to_ascii_lowercase();
            n.contains("easy") || n.contains("battleye")
        })
    });

    for f in &mut findings {
        match f.hint {
            LaunchHint::MissingExecutable => {
                if ctx.target_exe_missing {
                    f.fixes.push(Fix::ClearTargetExe);
                }
                if ctx.verifiable {
                    f.fixes.push(Fix::VerifyFiles);
                }
            }
            LaunchHint::MissingLibrary => {
                let mut non_dotnet_verbs: Vec<&'static str> = verbs
                    .iter()
                    .copied()
                    .filter(|v| !v.starts_with("dotnet"))
                    .collect();
                if f.evidence
                    .iter()
                    .any(|l| l.to_ascii_lowercase().contains("err:font:"))
                    && !non_dotnet_verbs.contains(&"corefonts")
                {
                    non_dotnet_verbs.push("corefonts");
                }
                let (wanted, present): (Vec<&'static str>, Vec<&'static str>) =
                    non_dotnet_verbs.iter().copied().partition(|v| !has_verb(v));
                let filtered_dlls: Vec<String> = dlls
                    .iter()
                    .filter(|d| {
                        !d.starts_with("mscoree")
                            && !d.starts_with("hostfxr")
                            && !d.starts_with("coreclr")
                    })
                    .cloned()
                    .collect();
                for dll in &filtered_dlls {
                    if let Some(verb) = deps::verb_for_dll(dll)
                        && !verb.starts_with("dotnet")
                    {
                        push_dep(dll.clone(), verb, has_verb(verb));
                    }
                }
                for &v in &non_dotnet_verbs {
                    push_dep(v.to_string(), v, has_verb(v));
                }
                f.detail = Some(Detail::Libraries {
                    dlls: filtered_dlls.clone(),
                    installed: present,
                });
                if ctx.needs_wine {
                    push_verbs_fix(&mut f.fixes, wanted);
                } else if ctx.windows_host {
                    for dll in &filtered_dlls {
                        if let Some((label, url)) = windows_redist_for_dll(dll) {
                            let fix = Fix::OpenRedistUrl { label, url };
                            if !f.fixes.contains(&fix) {
                                f.fixes.push(fix);
                            }
                        }
                    }
                }
            }
            LaunchHint::DotNet => {
                let is_modern_dotnet = f.evidence.iter().any(|l| {
                    let lower = l.to_ascii_lowercase();
                    lower.contains("hostfxr")
                        || lower.contains("coreclr")
                        || lower.contains(".net desktop runtime")
                        || lower.contains("you must install .net")
                });
                let verb = if is_modern_dotnet {
                    if f.evidence
                        .iter()
                        .any(|l| l.to_ascii_lowercase().contains(".net 6") || l.contains("6.0"))
                    {
                        "dotnetdesktop6"
                    } else {
                        "dotnetdesktop8"
                    }
                } else {
                    "dotnet48"
                };
                let installed_already = if verb == "dotnet48" {
                    has_verb("dotnet48") || has_verb("dotnet481")
                } else {
                    has_verb(verb)
                };
                push_dep(
                    if is_modern_dotnet {
                        "hostfxr.dll".into()
                    } else {
                        "mscoree.dll".into()
                    },
                    verb,
                    installed_already,
                );
                if ctx.needs_wine && !installed_already {
                    push_verbs_fix(&mut f.fixes, vec![verb]);
                }
            }
            LaunchHint::AntiCheat => {
                if let Some(ac) = &facts.anticheat
                    && matches!(ac.status, AntiCheatStatus::Broken | AntiCheatStatus::Denied)
                {
                    f.detail = Some(Detail::AntiCheat {
                        names: ac.anticheats.clone(),
                        status: ac.status,
                    });
                }
                let blocked = matches!(f.detail, Some(Detail::AntiCheat { .. }));
                if ctx.needs_wine
                    && ctx.anticheat_runtimes_available
                    && !ctx.anticheat_runtimes_on
                    && !blocked
                {
                    f.fixes.push(Fix::AntiCheatRuntimes);
                }
            }
            LaunchHint::MissingNativeLibrary => {
                let cmd = distro_family.and_then(|fam| native_lib_command(fam, &native_libs));
                if !native_libs.is_empty() {
                    f.detail = Some(Detail::NativeLibraries {
                        libs: native_libs.clone(),
                        command: cmd.clone(),
                    });
                }
                if ctx.native_without_runtime {
                    f.fixes.push(Fix::SteamRuntime);
                }
                if let Some(command) = cmd {
                    f.fixes.push(Fix::NativeLibraryCommand(command));
                }
            }
            LaunchHint::ProgramFailed => f.fixes.push(Fix::ProgramSettings),
            LaunchHint::Direct3D12 => f.fixes.push(Fix::EnableVkd3d),
            LaunchHint::Wined3d => f.fixes.push(Fix::EnableDxvk),
            LaunchHint::EsyncLimit => {
                if ctx.fsync_on {
                    f.detail = Some(Detail::EsyncWithFsync);
                }
                if ctx.sync_switchable && ctx.esync_on {
                    f.fixes.push(Fix::UseFsync);
                }
            }
            LaunchHint::WineserverMismatch if ctx.needs_wine => {
                f.fixes.push(Fix::StopWineserver);
            }
            LaunchHint::Vulkan => {
                f.detail = Some(Detail::VulkanDriver {
                    command: facts.vulkan_command.clone(),
                });
                if let Some(command) = &facts.vulkan_command {
                    f.fixes.push(Fix::VulkanDriver(command.clone()));
                }
            }
            _ => {}
        }
    }

    // The anticheat database knows more than the log: a game whose
    // anticheat refuses Wine fails however it's set up, and one that works
    // with the runtimes fails without them.
    if ctx.needs_wine
        && let Some(ac) = &facts.anticheat
        && ac.online_only.is_none()
        && !findings.iter().any(|f| f.hint == LaunchHint::AntiCheat)
    {
        let blocked = matches!(ac.status, AntiCheatStatus::Broken | AntiCheatStatus::Denied);
        let wants_runtimes = !blocked
            && uses_runtime_anticheat
            && ctx.anticheat_runtimes_available
            && !ctx.anticheat_runtimes_on
            && matches!(
                ac.status,
                AntiCheatStatus::Supported | AntiCheatStatus::Running | AntiCheatStatus::Working
            );
        if blocked || wants_runtimes {
            let mut f = Finding::new(LaunchHint::AntiCheat);
            f.detail = Some(Detail::AntiCheat {
                names: ac.anticheats.clone(),
                status: ac.status,
            });
            f.confirmed = blocked;
            if wants_runtimes {
                f.fixes.push(Fix::AntiCheatRuntimes);
            }
            findings.push(f);
        }
    }

    // Wine's own runtime DLLs stand in for Microsoft's and usually work,
    // so a program's imports are only worth checking when nothing else
    // explains the failure.
    if ctx.needs_wine
        && !findings.iter().any(|f| f.confirmed)
        && let Some(program) = &facts.program
    {
        let has_vcrun = VCRUN_140.iter().any(|v| has_verb(v));
        let mut wanted: Vec<&'static str> = Vec::new();
        let mut needs: Vec<String> = Vec::new();
        for dll in &program.imports {
            let verb = match verb_for_dll(dll) {
                Some("vcrun2022") if !has_vcrun => "vcrun2022",
                Some("d3dcompiler_47") if !has_verb("d3dcompiler_47") => "d3dcompiler_47",
                _ => continue,
            };
            needs.push(dll.clone());
            if !wanted.contains(&verb) {
                wanted.push(verb);
            }
        }
        if !wanted.is_empty() {
            for dll in &needs {
                if let Some(verb) = deps::verb_for_dll(dll) {
                    push_dep(dll.clone(), verb, false);
                }
            }
            let mut f = Finding::new(LaunchHint::MissingLibrary);
            f.confirmed = false;
            f.detail = Some(Detail::ProgramLibraries { dlls: needs });
            push_verbs_fix(&mut f.fixes, wanted);
            findings.push(f);
        }
        // The graphics API the program imports, when the layer that runs it
        // well is off.
        let imports = |names: &[&str]| {
            program
                .imports
                .iter()
                .find(|d| names.contains(&d.as_str()))
                .cloned()
        };
        if ctx.plain_wine
            && !ctx.vkd3d_on
            && !findings.iter().any(|f| f.hint == LaunchHint::Direct3D12)
            && let Some(dll) = imports(&["d3d12.dll"])
        {
            let mut f = Finding::new(LaunchHint::Direct3D12);
            f.confirmed = false;
            f.detail = Some(Detail::ProgramGraphics { dll });
            f.fixes.push(Fix::EnableVkd3d);
            findings.push(f);
        }
        if ctx.plain_wine
            && !ctx.dxvk_on
            && !findings.iter().any(|f| f.hint == LaunchHint::Wined3d)
            && let Some(dll) = imports(&["d3d11.dll", "d3d10.dll", "d3d10_1.dll", "d3d10core.dll"])
        {
            let mut f = Finding::new(LaunchHint::Wined3d);
            f.confirmed = false;
            f.detail = Some(Detail::ProgramGraphics { dll });
            f.fixes.push(Fix::EnableDxvk);
            findings.push(f);
        }
        let has_dotnet = installed.iter().any(|v| v.starts_with("dotnet4"));
        if program.dotnet && !has_dotnet && !findings.iter().any(|f| f.hint == LaunchHint::DotNet) {
            let mut f = Finding::new(LaunchHint::DotNet);
            f.confirmed = false;
            f.detail = Some(Detail::DotNetProgram);
            f.fixes.push(Fix::Winetricks(vec!["dotnet48"]));
            findings.push(f);
        }
    }

    if let Some(current) = facts.map_count.filter(|c| *c < MAP_COUNT_WANTED) {
        let mut f = Finding::new(LaunchHint::MapCount);
        for line in &facts.lines {
            if map_count_evidence(&line.to_ascii_lowercase()) {
                push_evidence(&mut f, line);
            }
        }
        f.confirmed = !f.evidence.is_empty();
        f.detail = Some(Detail::MapCount { current });
        f.fixes.push(Fix::MapCount);
        findings.push(f);
    }

    // Heroic #6046: the launcher reads its parent's memory to tell that the
    // Epic Games Launcher started it; Yama forbids that from scope 2.
    if facts.rockstar_from_epic
        && let Some(current) = facts.ptrace_scope.filter(|s| *s >= PTRACE_SCOPE_BLOCKING)
    {
        let mut f = Finding::new(LaunchHint::PtraceScope);
        for line in &facts.launcher_lines {
            if ptrace_evidence(&line.to_ascii_lowercase()) {
                push_evidence(&mut f, line);
            }
        }
        f.confirmed = !f.evidence.is_empty();
        f.detail = Some(Detail::PtraceScope { current });
        f.fixes.push(Fix::PtraceScope(current));
        findings.push(f);
    }

    findings.sort_by_key(|f| (!f.confirmed, f.hint));

    let mut fixes: Vec<OfferedFix> = Vec::new();
    for fix in findings.iter().flat_map(|f| &f.fixes) {
        if !fixes.iter().any(|o| &o.fix == fix) {
            fixes.push(OfferedFix {
                fix: fix.clone(),
                tried: tried.contains(&fix.key()),
            });
        }
    }
    fixes.sort_by_key(|o| o.tried);
    Diagnosis {
        exit_code: facts.exit_code,
        output_offset: facts.output_offset,
        findings,
        fixes,
        missing_deps,
    }
}

/// Graphics vendors a Vulkan driver is chosen for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuVendor {
    Amd,
    Intel,
    Nvidia,
}

impl GpuVendor {
    /// The vendor of a PCI vendor id (`1002`, `8086`, `10de`).
    pub fn from_pci(id: &str) -> Option<Self> {
        match id
            .trim()
            .trim_start_matches("0x")
            .to_ascii_lowercase()
            .as_str()
        {
            "1002" => Some(Self::Amd),
            "8086" => Some(Self::Intel),
            "10de" => Some(Self::Nvidia),
            _ => None,
        }
    }
}

/// The distribution families whose package names are known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Family {
    Arch,
    Debian,
    Ubuntu,
    Fedora,
    Suse,
}

/// An os-release document's `ID` and `ID_LIKE`, lower case, `ID` first.
pub fn distro_ids(os_release: &str) -> Vec<String> {
    let value = |key: &str| {
        os_release.lines().find_map(|l| {
            let v = l.trim().strip_prefix(key)?.strip_prefix('=')?;
            Some(v.trim().trim_matches(['"', '\'']).to_ascii_lowercase())
        })
    };
    let mut ids: Vec<String> = Vec::new();
    for v in [value("ID"), value("ID_LIKE")].into_iter().flatten() {
        for id in v.split_whitespace() {
            if !ids.iter().any(|i| i == id) {
                ids.push(id.to_string());
            }
        }
    }
    ids
}

fn family(ids: &[String]) -> Option<Family> {
    // Image-based systems (SteamOS, Bazzite, Silverblue) ship their drivers
    // and install packages differently, so no command is offered there.
    const IMAGE_BASED: &[&str] = &["steamos", "bazzite", "silverblue", "kinoite", "nixos"];
    if ids.iter().any(|i| IMAGE_BASED.contains(&i.as_str())) {
        return None;
    }
    ids.iter().find_map(|id| match id.as_str() {
        "arch" | "manjaro" | "endeavouros" | "cachyos" | "garuda" => Some(Family::Arch),
        "ubuntu" | "pop" | "linuxmint" | "elementary" | "zorin" => Some(Family::Ubuntu),
        "debian" => Some(Family::Debian),
        "fedora" | "nobara" | "ultramarine" => Some(Family::Fedora),
        "suse" | "opensuse" | "opensuse-tumbleweed" | "opensuse-leap" => Some(Family::Suse),
        _ => None,
    })
}

/// The command that installs the 64- and 32-bit Vulkan drivers for `vendors`
/// on the distribution `ids` names ([`distro_ids`]); `None` when the
/// distribution or a GPU isn't one whose packages are known. Irori shows it
/// to copy and never runs it.
pub fn vulkan_driver_command(ids: &[String], vendors: &[GpuVendor]) -> Option<String> {
    let family = family(ids)?;
    if vendors.is_empty() {
        return None;
    }
    let mut packages: Vec<&str> = Vec::new();
    let mut add = |names: &[&'static str]| {
        for n in names {
            if !packages.contains(n) {
                packages.push(n);
            }
        }
    };
    for vendor in vendors {
        match (family, vendor) {
            (Family::Arch, GpuVendor::Amd) => add(&["vulkan-radeon", "lib32-vulkan-radeon"]),
            (Family::Arch, GpuVendor::Intel) => add(&["vulkan-intel", "lib32-vulkan-intel"]),
            (Family::Arch, GpuVendor::Nvidia) => add(&["nvidia-utils", "lib32-nvidia-utils"]),
            (Family::Debian | Family::Ubuntu, GpuVendor::Amd | GpuVendor::Intel) => {
                add(&["mesa-vulkan-drivers", "mesa-vulkan-drivers:i386"])
            }
            // Ubuntu picks the NVIDIA driver itself; Debian's carries its
            // Vulkan driver in a package of its own.
            (Family::Ubuntu, GpuVendor::Nvidia) => {
                return Some("sudo ubuntu-drivers install".into());
            }
            (Family::Debian, GpuVendor::Nvidia) => add(&["nvidia-driver", "nvidia-vulkan-icd"]),
            (Family::Fedora, GpuVendor::Amd | GpuVendor::Intel) => {
                add(&["mesa-vulkan-drivers", "mesa-vulkan-drivers.i686"])
            }
            // From RPM Fusion, which Fedora's NVIDIA driver comes from.
            (Family::Fedora, GpuVendor::Nvidia) => {
                add(&["akmod-nvidia", "xorg-x11-drv-nvidia-libs.i686"])
            }
            (Family::Suse, GpuVendor::Amd) => add(&["libvulkan_radeon", "libvulkan_radeon-32bit"]),
            (Family::Suse, GpuVendor::Intel) => add(&["libvulkan_intel", "libvulkan_intel-32bit"]),
            (Family::Suse, GpuVendor::Nvidia) => return None,
        }
    }
    let list = packages.join(" ");
    Some(match family {
        Family::Arch => format!("sudo pacman -S --needed {list}"),
        Family::Debian | Family::Ubuntu => {
            format!(
                "sudo dpkg --add-architecture i386 && sudo apt update && sudo apt install {list}"
            )
        }
        Family::Fedora => format!("sudo dnf install {list}"),
        Family::Suse => format!("sudo zypper install {list}"),
    })
}
