//! Running programs and games: process groups, line streaming, cancellation
//! and bounded output capture.

mod run;
pub use run::{run, run_with_timeout};

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::OnceLock;
use std::time::Duration;

use anyhow::{Context as _, Result};
#[cfg(unix)]
use nix::sys::signal::{Signal, killpg};
#[cfg(unix)]
use nix::unistd::Pid;
use once_cell::sync::Lazy;
use regex::Regex;
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::mpsc;
pub use tokio_util::sync::CancellationToken;

/// Which pipe a line came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stream {
    Stdout,
    Stderr,
}

/// Original `MANGOHUD` environment value captured at Linux startup before Irori
/// strips it from its own process environment (to prevent the MangoHud Vulkan
/// layer from attaching to Irori's UI). Re-injected into spawned child
/// commands unless the command explicitly sets or unsets `MANGOHUD`.
static SAVED_HOST_MANGOHUD: OnceLock<OsString> = OnceLock::new();

/// Save the host's original `MANGOHUD` value so child processes still inherit it
/// after Irori removes it from its own environment on Linux.
pub fn save_host_mangohud(value: OsString) {
    let _ = SAVED_HOST_MANGOHUD.set(value);
}

/// The host's original `MANGOHUD` value, if captured at startup.
pub fn host_mangohud() -> Option<&'static OsStr> {
    SAVED_HOST_MANGOHUD.get().map(OsString::as_os_str)
}

/// A wrapper argument that stands for the command's own variables: when the
/// command runs, the first one becomes bubblewrap's `--setenv NAME VALUE` for
/// each of them. A sandbox that starts from an empty environment
/// (`--clearenv`) puts it among its options, so the game still gets every
/// variable its launch sets, which are only all known once the store has
/// built the command.
pub const LAUNCH_ENV: &str = "--irori-launch-env";

/// A fully specified command line. Built by stores and the runtime, executed
/// by [`run`] or [`spawn`].
#[derive(Debug, Clone, Default)]
pub struct CommandSpec {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    /// Trailing arguments appended verbatim on Windows (`CommandExt::raw_arg`)
    /// without CRT quoting (e.g. NSIS's unquoted `/D=C:\Games\My Game`).
    /// Passed as regular trailing arguments on other platforms.
    pub raw_args: Vec<OsString>,
    /// Variables set on top of the inherited environment (ordered for logs).
    pub env: BTreeMap<String, String>,
    pub env_remove: Vec<String>,
    pub cwd: Option<PathBuf>,
    /// Whether a console program gets a console window on Windows.
    pub console: ConsoleWindow,
}

/// Whether a program started on Windows gets a console window of its own.
///
/// Irori is a GUI-subsystem program without a console, so Windows opens a new
/// console window for every console-subsystem child (`taskkill`, `reg`,
/// `powershell`, a `.bat` script) unless it is started with
/// `CREATE_NO_WINDOW`. Programs with a window of their own (most games, their
/// launchers, installers) ignore the flag. Nothing changes elsewhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConsoleWindow {
    /// Hidden for [`run`], whose output Irori reads (tools, scripts,
    /// installers); shown for [`spawn`], which starts games and the programs
    /// beside them: a console game needs its console to be played.
    #[default]
    Auto,
    /// Never a console window.
    Hidden,
    /// A console window for a console program.
    Shown,
}

/// How a command is started, which [`ConsoleWindow::Auto`] decides by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Start {
    /// [`run`]: Irori reads the output and waits.
    Run,
    /// [`spawn`]: a game or a program the user started.
    Spawn,
}

/// Windows' `CREATE_NO_WINDOW` process creation flag.
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Whether `console` started as `start` hides the console window.
fn hides_console(console: ConsoleWindow, start: Start) -> bool {
    match console {
        ConsoleWindow::Hidden => true,
        ConsoleWindow::Shown => false,
        ConsoleWindow::Auto => start == Start::Run,
    }
}

/// Start `command` without a console window on Windows (see
/// [`ConsoleWindow`]); for helper programs Irori starts without
/// [`CommandSpec`]. Does nothing on other systems.
pub fn hide_console(command: &mut std::process::Command) -> &mut std::process::Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

impl CommandSpec {
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            ..Default::default()
        }
    }

    pub fn arg(mut self, arg: impl Into<OsString>) -> Self {
        self.args.push(arg.into());
        self
    }

    pub fn args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<OsString>,
    {
        self.args.extend(args.into_iter().map(Into::into));
        self
    }

    /// Append a trailing argument passed verbatim on Windows
    /// (`CommandExt::raw_arg`) without CRT quoting. Passed as a regular
    /// trailing argument on other platforms.
    pub fn raw_arg(mut self, arg: impl Into<OsString>) -> Self {
        self.raw_args.push(arg.into());
        self
    }

    pub fn env(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.env.insert(key.into(), value.into());
        self
    }

    pub fn envs<I, K, V>(mut self, vars: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: Into<String>,
    {
        self.env
            .extend(vars.into_iter().map(|(k, v)| (k.into(), v.into())));
        self
    }

    pub fn env_remove(mut self, key: impl Into<String>) -> Self {
        self.env_remove.push(key.into());
        self
    }

    pub fn env_removes<I, K>(mut self, keys: I) -> Self
    where
        I: IntoIterator<Item = K>,
        K: Into<String>,
    {
        self.env_remove.extend(keys.into_iter().map(Into::into));
        self
    }

    pub fn cwd(mut self, dir: impl Into<PathBuf>) -> Self {
        self.cwd = Some(dir.into());
        self
    }

    /// Choose whether a console program gets a console window on Windows.
    pub fn console(mut self, console: ConsoleWindow) -> Self {
        self.console = console;
        self
    }

    /// Prefix the command with wrapper programs (`gamemoderun`, `mangohud`, …):
    /// `[w0, w0args.., w1, .., program, args..]`.
    pub fn wrapped(self, wrappers: &[Vec<String>]) -> Self {
        if wrappers.is_empty() {
            return self;
        }
        let mut parts: Vec<OsString> = wrappers.iter().flatten().map(OsString::from).collect();
        parts.push(self.program.clone().into_os_string());
        parts.extend(self.args);
        let program = PathBuf::from(parts.remove(0));
        Self {
            program,
            args: parts,
            ..self
        }
    }

    /// The arguments as they run: the first [`LAUNCH_ENV`] becomes
    /// `--unsetenv NAME` for each removed variable followed by
    /// `--setenv NAME VALUE` for each of the command's variables.
    pub fn expanded_args(&self) -> Vec<OsString> {
        let mut out = Vec::with_capacity(self.args.len());
        let mut expanded = false;
        for a in &self.args {
            if !expanded && a == LAUNCH_ENV {
                expanded = true;
                for k in &self.env_remove {
                    out.extend(["--unsetenv".into(), k.into()]);
                }
                for (k, v) in &self.env {
                    out.extend(["--setenv".into(), k.into(), v.into()]);
                }
            } else {
                out.push(a.clone());
            }
        }
        out
    }

    fn to_command(&self, start: Start) -> Result<Command> {
        self.to_command_with_host_mangohud(start, host_mangohud())
    }

    fn to_command_with_host_mangohud(
        &self,
        start: Start,
        saved_mangohud: Option<&OsStr>,
    ) -> Result<Command> {
        let program =
            if cfg!(target_os = "macos") && self.program.extension().is_some_and(|e| e == "app") {
                crate::platform::bundle_executable(&self.program)?
            } else {
                self.program.clone()
            };
        let mut cmd = Command::new(program);
        cmd.args(self.expanded_args());
        for raw in &self.raw_args {
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt as _;
                cmd.as_std_mut().raw_arg(raw);
            }
            #[cfg(not(windows))]
            {
                cmd.arg(raw);
            }
        }
        if let Some(value) = saved_mangohud
            && !self.env.contains_key("MANGOHUD")
            && !self.env_remove.iter().any(|k| k == "MANGOHUD")
        {
            cmd.env("MANGOHUD", value);
        }
        for key in &self.env_remove {
            cmd.env_remove(key);
        }
        cmd.envs(&self.env);
        if let Some(dir) = &self.cwd {
            cmd.current_dir(dir);
        }
        // Own process group so cancellation reaches every descendant
        // (wine, wineserver children, game processes).
        #[cfg(unix)]
        cmd.process_group(0);
        if hides_console(self.console, start) {
            hide_console(cmd.as_std_mut());
        }
        cmd.kill_on_drop(false);
        Ok(cmd)
    }
}

/// The interpreter Windows needs for a script it can't start as a program
/// (`CreateProcess` starts `.exe`, `.com`, and `.bat`/`.cmd` through Rust's
/// own handling, but not PowerShell or Windows Script Host files): its
/// program and the arguments that come before the script's path.
/// `ExecutionPolicy Bypass` because the user chose this file to run, and
/// the default policy refuses every unsigned script.
pub fn windows_script_interpreter(path: &Path) -> Option<(&'static str, &'static [&'static str])> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "ps1" => Some((
            "powershell.exe",
            &["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"],
        )),
        "vbs" | "vbe" | "js" | "jse" | "wsf" => Some(("wscript.exe", &["//NoLogo"])),
        _ => None,
    }
}

/// A command running `path` on this system: directly, or on Windows through
/// the interpreter a script needs ([`windows_script_interpreter`]).
pub fn program_command(path: &Path) -> CommandSpec {
    match windows_script_interpreter(path).filter(|_| cfg!(windows)) {
        Some((interpreter, before)) => CommandSpec::new(interpreter)
            .args(before.iter().copied())
            .arg(path.as_os_str()),
        None => CommandSpec::new(path),
    }
}

impl fmt::Display for CommandSpec {
    /// Shell-like rendering for logs. Values of variables that look like
    /// secrets are masked.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (k, v) in &self.env {
            if is_secret_var(k) {
                write!(f, "{k}=*** ")?;
            } else {
                write!(f, "{k}={} ", shell_quote(v))?;
            }
        }
        write!(f, "{}", shell_quote(&self.program.to_string_lossy()))?;
        let mut mask_next = false;
        for a in self.args.iter().chain(&self.raw_args) {
            let a = a.to_string_lossy();
            if mask_next {
                write!(f, " ***")?;
                mask_next = false;
                continue;
            }
            if let Some((flag, _)) = a.split_once('=').filter(|(k, _)| is_secret_flag(k)) {
                write!(f, " {flag}=***")?;
                continue;
            }
            mask_next = is_secret_flag(&a);
            write!(
                f,
                " {}",
                shell_quote(&SECRET_PARAM.replace_all(&a, "$1=***"))
            )?;
        }
        Ok(())
    }
}

/// Whether the value of an environment variable must not appear in logs.
pub fn is_secret_var(name: &str) -> bool {
    let name = name.to_ascii_uppercase();
    [
        "TOKEN",
        "SECRET",
        "PASSWORD",
        "AUTH",
        "KEY",
        "AMAZON_GAMES_FUEL",
        // Xbox: the PlayFab XSTS header and the opaque per-account key.
        "XSTS",
        "ACCOUNT_HASH",
    ]
    .iter()
    .any(|s| name.contains(s))
}

/// Flags whose value is a credential and must not appear in logs.
fn is_secret_flag(arg: &str) -> bool {
    matches!(
        arg,
        "--code"
            | "--code-verifier"
            | "--token"
            | "--auth-code"
            | "--password"
            | "--refresh-token"
            | "--rpc-secret"
    )
}

/// Epic's launch parameters, as arguments or inside a `link2ea://` address:
/// a live exchange code and the account's identity.
static SECRET_PARAM: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)\b(AUTH_PASSWORD|epicusername|epicuserid)=[^&\s]*").expect("valid regex")
});

/// Quote a string for display in a POSIX shell command line.
pub fn shell_quote(s: &str) -> String {
    if !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./=:,+@%".contains(c))
    {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', r"'\''"))
    }
}

/// Split a user-entered argument string like a shell would (quotes, escapes),
/// with this system's rules. Use it for programs of this system (wrappers,
/// native games); the arguments of a Windows program go through
/// [`split_program_args`].
pub fn split_args(input: &str) -> Vec<String> {
    if cfg!(windows) {
        split_windows_args(input)
    } else {
        split_unix_args(input)
    }
}

/// Split the arguments of the program a game starts. A Windows program reads
/// its command line with Microsoft's rules wherever it runs, Wine and Proton
/// included, so `windows_program` picks them on Linux and macOS too: Unix
/// rules would eat the backslashes of an unquoted `C:\Users\me\saves`. Other
/// programs get this system's rules, as with [`split_args`].
pub fn split_program_args(windows_program: bool, input: &str) -> Vec<String> {
    if windows_program {
        split_windows_args(input)
    } else {
        split_args(input)
    }
}

fn split_unix_args(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_token = false;
    let mut quote: Option<char> = None;
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('"'), '\\') => {
                if let Some(&n) = chars.peek()
                    && (n == '"' || n == '\\')
                {
                    cur.push(n);
                    chars.next();
                    continue;
                }
                cur.push('\\');
            }
            (Some(_), c) => cur.push(c),
            (None, '"' | '\'') => {
                quote = Some(c);
                in_token = true;
            }
            (None, '\\') => {
                if let Some(n) = chars.next() {
                    cur.push(n);
                    in_token = true;
                }
            }
            (None, c) if c.is_whitespace() => {
                if in_token {
                    out.push(std::mem::take(&mut cur));
                    in_token = false;
                }
            }
            (None, c) => {
                cur.push(c);
                in_token = true;
            }
        }
    }
    if in_token {
        out.push(cur);
    }
    out
}

/// Parse an argument tail using Microsoft's CRT quoting rules. Backslashes
/// remain path separators unless immediately followed by a double quote.
/// This parses arguments, not argv[0], which has different Windows rules.
pub fn split_windows_args(input: &str) -> Vec<String> {
    let mut chars = input.chars().peekable();
    let mut result = Vec::new();
    while chars.peek().is_some() {
        while chars.peek().is_some_and(|c| matches!(c, ' ' | '\t')) {
            chars.next();
        }
        if chars.peek().is_none() {
            break;
        }
        let mut arg = String::new();
        let mut quoted = false;
        loop {
            let mut slashes = 0;
            while chars.peek() == Some(&'\\') {
                slashes += 1;
                chars.next();
            }
            if chars.peek() == Some(&'"') {
                arg.extend(std::iter::repeat_n('\\', slashes / 2));
                chars.next();
                if slashes % 2 == 1 {
                    arg.push('"');
                } else if quoted && chars.peek() == Some(&'"') {
                    arg.push('"');
                    chars.next();
                } else {
                    quoted = !quoted;
                }
            } else {
                arg.extend(std::iter::repeat_n('\\', slashes));
                match chars.peek().copied() {
                    None => break,
                    Some(' ' | '\t') if !quoted => break,
                    Some(c) => {
                        arg.push(c);
                        chars.next();
                    }
                }
            }
        }
        result.push(arg);
    }
    result
}

/// Encode one Windows CRT argument for shortcuts and URL-handler registration.
/// This is not quoting for cmd.exe or PowerShell; never embed it in a script.
pub fn windows_arg(arg: &str) -> String {
    let mut out = String::from("\"");
    let mut slashes = 0;
    for c in arg.chars() {
        if c == '\\' {
            slashes += 1;
            continue;
        }
        out.extend(std::iter::repeat_n(
            '\\',
            if c == '"' { slashes * 2 + 1 } else { slashes },
        ));
        slashes = 0;
        out.push(c);
    }
    out.extend(std::iter::repeat_n('\\', slashes * 2));
    out.push('"');
    out
}

/// Line callback. Receives each line (without terminator); `\r`-separated
/// progress updates are delivered as separate lines.
pub type LineHandler = Box<dyn FnMut(Stream, &str) + Send>;

#[derive(Default)]
pub struct RunOptions {
    pub on_line: Option<LineHandler>,
    pub cancel: Option<CancellationToken>,
    /// Append all output to this file.
    pub log_file: Option<PathBuf>,
    /// Bytes written to stdin, then closed.
    pub stdin: Option<Vec<u8>>,
    /// Max bytes retained per stream in [`ExecResult`] (tail kept). Default 256 KiB.
    pub capture_limit: Option<usize>,
}

impl RunOptions {
    pub fn on_line(mut self, f: impl FnMut(Stream, &str) + Send + 'static) -> Self {
        self.on_line = Some(Box::new(f));
        self
    }

    pub fn cancel(mut self, token: CancellationToken) -> Self {
        self.cancel = Some(token);
        self
    }

    pub fn log_file(mut self, path: impl Into<PathBuf>) -> Self {
        self.log_file = Some(path.into());
        self
    }

    pub fn stdin(mut self, data: impl Into<Vec<u8>>) -> Self {
        self.stdin = Some(data.into());
        self
    }
}

#[derive(Debug, Clone, Default)]
pub struct ExecResult {
    /// Exit code; `None` when killed by a signal.
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub aborted: bool,
}

impl ExecResult {
    pub fn success(&self) -> bool {
        self.code == Some(0) && !self.aborted
    }

    /// Last non-empty stderr line, for error messages.
    pub fn error_summary(&self) -> String {
        self.stderr
            .lines()
            .rev()
            .chain(self.stdout.lines().rev())
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or("process failed")
            .to_string()
    }

    /// Turn a failed run into an error carrying the summary.
    pub fn check(self) -> Result<Self> {
        if self.success() {
            Ok(self)
        } else if self.aborted {
            anyhow::bail!("aborted")
        } else {
            anyhow::bail!("{}", self.error_summary())
        }
    }
}

/// Run and return stdout when the command succeeds.
pub async fn output(spec: &CommandSpec) -> Result<String> {
    Ok(run(spec, RunOptions::default()).await?.check()?.stdout)
}

/// How long [`open_detached`] waits for the opener to say whether it opened
/// the link. Some openers run the handler in the foreground (`xdg-open` on
/// Hyprland, sway and i3 when no desktop's own opener is there): one still
/// running by then has started what opens the link.
const OPEN_WAIT: std::time::Duration = std::time::Duration::from_secs(15);

/// Hand something to another program, as `xdg-open`, `open` or `rundll32`
/// do with a link, and let what it starts live on its own: no standard input
/// or output of Irori's (a program the opener starts, Steam among them,
/// would keep a pipe and die writing to it once Irori is gone), a process
/// group of its own (stopping a game never reaches it), and no waiting for
/// it to end. The opener's own exit status still counts: a refusal (no
/// program for the link, or the program failed) is an error naming it.
pub async fn open_detached(spec: &CommandSpec) -> Result<()> {
    open_detached_within(spec, OPEN_WAIT).await
}

async fn open_detached_within(spec: &CommandSpec, wait: std::time::Duration) -> Result<()> {
    tracing::info!(command = %spec, "open");
    let mut cmd = spec.to_command(Start::Run)?;
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut child = spawn_command(&mut cmd)
        .with_context(|| format!("failed to start {}", spec.program.display()))?;
    match tokio::time::timeout(wait, child.wait()).await {
        Ok(status) => {
            let status = status?;
            if !status.success() {
                anyhow::bail!(
                    "{} couldn't open it ({status})",
                    spec.program
                        .file_name()
                        .unwrap_or(spec.program.as_os_str())
                        .to_string_lossy()
                );
            }
        }
        Err(_) => {
            // Still running: it is the program the link opened, or holds
            // it. Reap it whenever it ends.
            tokio::spawn(async move {
                let _ = child.wait().await;
            });
        }
    }
    Ok(())
}

/// Whether a process's command line or program is in the install folder
/// `folder` (a Windows path as a launcher stores it, or a Unix path). Games
/// under Wine show their Windows path, so both spellings match.
pub fn runs_from(folder: &str, exe: Option<&Path>, cmd: &[String]) -> bool {
    let normalize = |s: &str| s.replace('\\', "/").to_lowercase();
    let folder = normalize(folder.trim_end_matches(['\\', '/']));
    // `C:/Program Files/X` under Wine appears as `c:/program files/x`; a
    // folder name alone is too short to trust.
    if folder.len() < 6 {
        return false;
    }
    let tail = folder
        .split_once(':')
        .map_or(folder.as_str(), |(_, rest)| rest);
    let hit = |s: &str| {
        let s = normalize(s);
        s.contains(&folder) || (!tail.is_empty() && s.contains(tail))
    };
    exe.is_some_and(|e| hit(&e.to_string_lossy())) || cmd.iter().any(|a| hit(a))
}

/// Start a long-lived process (a game) without piping its output through
/// memory: stdout/stderr go straight to `log_file` (or are discarded).
pub fn spawn(spec: &CommandSpec, log_file: Option<&Path>) -> Result<Child> {
    tracing::info!(command = %spec, "spawn");
    let mut cmd = spec.to_command(Start::Spawn)?;
    cmd.stdin(Stdio::null());
    match log_file {
        Some(path) => {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)?;
            cmd.stdout(file.try_clone()?).stderr(file);
        }
        None => {
            cmd.stdout(Stdio::null()).stderr(Stdio::null());
        }
    }
    spawn_command(&mut cmd).with_context(|| format!("failed to start {}", spec.program.display()))
}

/// Start a tool whose output Irori reads as a stream of bytes (a decoder
/// writing frames), with its standard output and error piped and no
/// console window. Killed when the returned child is dropped, so a reader
/// that stops never leaves it behind.
pub fn spawn_piped(spec: &CommandSpec) -> Result<Child> {
    tracing::debug!(command = %spec, "spawn piped");
    let mut cmd = spec.to_command(Start::Run)?;
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    spawn_command(&mut cmd).with_context(|| format!("failed to start {}", spec.program.display()))
}

/// Spawn a prepared `Command`, retrying brief Unix `ETXTBSY` races.
fn spawn_command(cmd: &mut Command) -> std::io::Result<Child> {
    #[cfg(unix)]
    {
        retry_on_executable_file_busy(|| cmd.spawn(), std::thread::sleep)
    }
    #[cfg(not(unix))]
    {
        cmd.spawn()
    }
}

/// Retries `op` on transient `ErrorKind::ExecutableFileBusy` (`ETXTBSY`) errors
/// using exponential backoff up to 62 ms total, stopping immediately on success
/// or any other error.
#[cfg(any(unix, test))]
fn retry_on_executable_file_busy<T>(
    mut op: impl FnMut() -> std::io::Result<T>,
    mut sleep: impl FnMut(Duration),
) -> std::io::Result<T> {
    const RETRY_DELAYS_MS: [u64; 5] = [2, 4, 8, 16, 32];
    let mut attempt = 0;
    loop {
        match op() {
            Ok(v) => return Ok(v),
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                let Some(&ms) = RETRY_DELAYS_MS.get(attempt) else {
                    return Err(e);
                };
                attempt += 1;
                sleep(Duration::from_millis(ms));
            }
            Err(e) => return Err(e),
        }
    }
}

/// SIGTERM the child's process group, escalating to SIGKILL after 5 s.
#[cfg(unix)]
pub async fn terminate(child: &mut Child) {
    let Some(pid) = child.id() else { return };
    let pgid = Pid::from_raw(pid as i32);
    let _ = killpg(pgid, Signal::SIGTERM);
    if tokio::time::timeout(Duration::from_secs(5), child.wait())
        .await
        .is_err()
    {
        let _ = killpg(pgid, Signal::SIGKILL);
        let _ = child.wait().await;
    }
}

/// Whether any process still runs in the process group whose leader was
/// `pid`, after the leader itself has exited. Processes that started a
/// session of their own (daemons, wineserver) are not counted.
#[cfg(unix)]
pub fn group_alive(pid: u32) -> bool {
    // Signal 0 only checks; EPERM means a member exists that changed user.
    matches!(
        killpg(Pid::from_raw(pid as i32), None),
        Ok(()) | Err(nix::errno::Errno::EPERM)
    )
}

/// Signal a process group by its leader pid (used for games tracked by pid).
#[cfg(unix)]
pub fn kill_group(pid: u32, force: bool) {
    let sig = if force {
        Signal::SIGKILL
    } else {
        Signal::SIGTERM
    };
    let _ = killpg(Pid::from_raw(pid as i32), sig);
}

/// Block in the kernel until every process in `pids` has exited (or `timeout`
/// elapses) using `pidfd_open(2)` and `poll(2)`, with zero user-space polling.
/// Returns `false` when `pids` is empty or `pidfd_open` is unavailable so the
/// caller can fall back to a timer sleep.
#[cfg(target_os = "linux")]
pub fn wait_pids_exit(pids: &[u32], timeout: Duration) -> bool {
    use nix::errno::Errno;
    use nix::libc::{
        POLLERR, POLLHUP, POLLIN, POLLNVAL, SYS_pidfd_open, c_uint, close, nfds_t, pid_t, poll,
        pollfd, syscall,
    };

    if pids.is_empty() {
        return false;
    }
    struct PidFds(Vec<pollfd>);
    impl Drop for PidFds {
        fn drop(&mut self) {
            for pfd in &mut self.0 {
                if pfd.fd >= 0 {
                    // SAFETY: each fd in this vector was returned by `pidfd_open` and has not been closed yet.
                    unsafe {
                        close(pfd.fd);
                    }
                    pfd.fd = -1;
                }
            }
        }
    }

    let mut fds = PidFds(Vec::with_capacity(pids.len()));
    for &pid in pids {
        let Ok(raw_pid) = pid_t::try_from(pid) else {
            return false;
        };
        // SAFETY: `SYS_pidfd_open` takes `(pid_t, unsigned int)` and returns an owned file descriptor or -1 on error.
        let fd = unsafe { syscall(SYS_pidfd_open, raw_pid, 0 as c_uint) };
        if fd < 0 {
            // ESRCH means a tracked PID already exited before `pidfd_open`;
            // return true so the caller re-checks immediately.
            return Errno::last() == Errno::ESRCH;
        }
        fds.0.push(pollfd {
            fd: fd as i32,
            events: POLLIN,
            revents: 0,
        });
    }

    let deadline = std::time::Instant::now() + timeout;
    while fds.0.iter().any(|pfd| pfd.fd >= 0) {
        let remaining_ms = deadline
            .saturating_duration_since(std::time::Instant::now())
            .as_millis()
            .min(i32::MAX as u128) as i32;
        if remaining_ms <= 0 {
            break;
        }
        // SAFETY: `fds.0` holds valid open pollfds for `poll` with matching length.
        let rc = unsafe { poll(fds.0.as_mut_ptr(), fds.0.len() as nfds_t, remaining_ms) };
        if rc < 0 {
            if Errno::last() == Errno::EINTR {
                continue;
            }
            break;
        }
        if rc == 0 {
            break;
        }
        for pfd in &mut fds.0 {
            if pfd.fd >= 0 && (pfd.revents & (POLLIN | POLLERR | POLLHUP | POLLNVAL)) != 0 {
                // SAFETY: `pfd.fd` is an open pidfd owned by `fds` and is marked closed immediately.
                unsafe {
                    close(pfd.fd);
                }
                pfd.fd = -1;
                pfd.revents = 0;
            }
        }
    }
    true
}

#[cfg(not(target_os = "linux"))]
pub fn wait_pids_exit(_pids: &[u32], _timeout: Duration) -> bool {
    false
}

/// Block in the kernel until process `pid` exits (or `timeout` elapses) using
/// `pidfd_open(2)` and `poll(2)`, with zero user-space polling.
///
/// Returns `Some(true)` when `pid` has exited (including when it is already
/// gone), `Some(false)` when `timeout` elapsed while `pid` was still running,
/// and `None` when `pidfd_open(2)` or `poll(2)` is unavailable (non-Linux,
/// older kernels, or restricted environments) so the caller can fall back to
/// polling.
#[cfg(target_os = "linux")]
pub fn wait_pid_exit(pid: u32, timeout: Duration) -> Option<bool> {
    use nix::errno::Errno;
    use nix::libc::{
        POLLERR, POLLHUP, POLLIN, POLLNVAL, SYS_pidfd_open, c_uint, close, nfds_t, pid_t, poll,
        pollfd, syscall,
    };

    let raw_pid = pid_t::try_from(pid).ok()?;
    if raw_pid <= 0 {
        return Some(true);
    }
    // SAFETY: `SYS_pidfd_open` takes `(pid_t, unsigned int)` and returns an
    // owned file descriptor or -1 on error.
    let fd = unsafe { syscall(SYS_pidfd_open, raw_pid, 0 as c_uint) };
    if fd < 0 {
        return if Errno::last() == Errno::ESRCH {
            Some(true)
        } else {
            None
        };
    }

    struct OwnedFd(i32);
    impl Drop for OwnedFd {
        fn drop(&mut self) {
            // SAFETY: `self.0` is an open file descriptor returned by `pidfd_open`.
            unsafe {
                close(self.0);
            }
        }
    }
    let owned = OwnedFd(fd as i32);
    let mut pfd = pollfd {
        fd: owned.0,
        events: POLLIN,
        revents: 0,
    };
    let deadline = std::time::Instant::now().checked_add(timeout);
    loop {
        pfd.revents = 0;
        let remaining_ms = match deadline {
            Some(deadline) => {
                let remaining = deadline.saturating_duration_since(std::time::Instant::now());
                if remaining.is_zero() {
                    0
                } else {
                    remaining.as_millis().max(1).min(i32::MAX as u128) as i32
                }
            }
            None => i32::MAX,
        };
        // SAFETY: `pfd` is a valid single-element `pollfd` holding an open pidfd.
        let rc = unsafe { poll(&mut pfd, 1 as nfds_t, remaining_ms) };
        if rc < 0 {
            if Errno::last() == Errno::EINTR {
                if deadline.is_some_and(|d| std::time::Instant::now() >= d) {
                    return Some(false);
                }
                continue;
            }
            return None;
        }
        if rc == 0 {
            if deadline.is_some_and(|d| std::time::Instant::now() >= d) {
                return Some(false);
            }
            continue;
        }
        if (pfd.revents & (POLLERR | POLLNVAL)) != 0 {
            return None;
        }
        if (pfd.revents & (POLLIN | POLLHUP)) != 0 {
            return Some(true);
        }
        if deadline.is_some_and(|d| std::time::Instant::now() >= d) {
            return Some(false);
        }
    }
}

#[cfg(not(target_os = "linux"))]
pub fn wait_pid_exit(_pid: u32, _timeout: Duration) -> Option<bool> {
    None
}

#[cfg(windows)]
pub async fn terminate(child: &mut Child) {
    if let Some(pid) = child.id() {
        let mut taskkill = std::process::Command::new("taskkill.exe");
        hide_console(&mut taskkill);
        let _ = Command::from(taskkill)
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await;
    }
    let _ = child.kill().await;
    let _ = child.wait().await;
}

#[cfg(windows)]
pub fn kill_group(pid: u32, force: bool) {
    // Spawn off the UI thread; `/T` includes descendants of the game process.
    std::thread::spawn(move || {
        let mut command = std::process::Command::new("taskkill.exe");
        hide_console(&mut command);
        command.args(["/PID", &pid.to_string(), "/T"]);
        if force {
            command.arg("/F");
        }
        let _ = command.stdout(Stdio::null()).stderr(Stdio::null()).status();
    });
}

fn pump<R: AsyncRead + Unpin + Send + 'static>(
    reader: R,
    stream: Stream,
    tx: mpsc::Sender<(Stream, String)>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut reader = BufReader::with_capacity(16 * 1024, reader);
        let mut buf = Vec::with_capacity(512);
        loop {
            buf.clear();
            // Split on '\n' and treat embedded '\r' as separators so progress
            // bars that redraw in place yield one line per update.
            match reader.read_until(b'\n', &mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    let text = String::from_utf8_lossy(&buf);
                    for part in text.split(['\r', '\n']).filter(|p| !p.is_empty()) {
                        if tx.send((stream, part.to_string())).await.is_err() {
                            return;
                        }
                    }
                }
            }
        }
    })
}

/// Bounded capture that keeps the tail of the output.
struct Tail {
    buf: String,
    limit: usize,
}

impl Tail {
    fn new(limit: usize) -> Self {
        Self {
            buf: String::new(),
            limit,
        }
    }

    fn push(&mut self, line: &str) {
        self.buf.push_str(line);
        self.buf.push('\n');
        if self.buf.len() > self.limit * 2 {
            let cut = self.buf.len() - self.limit;
            let cut = (cut..self.buf.len())
                .find(|&i| self.buf.is_char_boundary(i))
                .unwrap_or(self.buf.len());
            self.buf.drain(..cut);
        }
    }

    fn into_string(self) -> String {
        self.buf
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_scripts_get_their_interpreter() {
        let (ps, args) = windows_script_interpreter(Path::new(r"C:\g\Start.PS1")).unwrap();
        assert_eq!(ps, "powershell.exe");
        assert_eq!(args, ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"]);
        let (ws, args) = windows_script_interpreter(Path::new("run.vbs")).unwrap();
        assert_eq!((ws, args), ("wscript.exe", &["//NoLogo"][..]));
        for direct in ["game.exe", "start.bat", "start.cmd", "run.sh", "noext"] {
            assert!(
                windows_script_interpreter(Path::new(direct)).is_none(),
                "{direct}"
            );
        }
        let cmd = program_command(Path::new("/g/start.ps1"));
        if cfg!(windows) {
            assert_eq!(cmd.program, PathBuf::from("powershell.exe"));
            assert_eq!(cmd.args.last(), Some(&OsString::from("/g/start.ps1")));
        } else {
            assert_eq!(cmd.program, PathBuf::from("/g/start.ps1"));
            assert!(cmd.args.is_empty());
        }
    }

    #[test]
    fn matches_wine_and_native_command_lines() {
        let folder = r"C:\Program Files (x86)\Diablo IV";
        assert!(runs_from(
            folder,
            None,
            &[r"C:\Program Files (x86)\Diablo IV\Diablo IV.exe".into()]
        ));
        assert!(runs_from(
            folder,
            Some(Path::new(
                "/home/u/pfx/drive_c/Program Files (x86)/Diablo IV/Diablo IV.exe"
            )),
            &[]
        ));
        assert!(!runs_from(
            folder,
            None,
            &[r"C:\Program Files (x86)\Battle.net\Battle.net.exe".into()]
        ));
        assert!(!runs_from("C:\\", None, &["C:\\anything".into()]));
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn mac_bundle_launch_tracks_exit_and_environment() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let bundle = dir.path().join("Game With Spaces.app");
        std::fs::create_dir_all(bundle.join("Contents/MacOS")).unwrap();
        let mut info = plist::Dictionary::new();
        info.insert(
            "CFBundleExecutable".into(),
            plist::Value::String("game".into()),
        );
        plist::Value::Dictionary(info)
            .to_file_xml(bundle.join("Contents/Info.plist"))
            .unwrap();
        let exe = bundle.join("Contents/MacOS/game");
        std::fs::write(
            &exe,
            b"#!/bin/sh\nprintf '%s|%s' \"$IRORI_TEST\" \"$1\"\nexit 7\n",
        )
        .unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        let result = run(
            &CommandSpec::new(bundle)
                .arg("space value")
                .env("IRORI_TEST", "present")
                .cwd(dir.path()),
            RunOptions::default(),
        )
        .await
        .unwrap();
        assert_eq!(result.stdout.trim_end(), "present|space value");
        assert_eq!(result.code, Some(7));
    }

    #[test]
    fn console_windows_only_for_spawned_programs() {
        assert!(hides_console(ConsoleWindow::Auto, Start::Run));
        assert!(!hides_console(ConsoleWindow::Auto, Start::Spawn));
        assert!(hides_console(ConsoleWindow::Hidden, Start::Spawn));
        assert!(!hides_console(ConsoleWindow::Shown, Start::Run));
        assert_eq!(CommandSpec::new("x").console, ConsoleWindow::Auto);
        // Builds on every system; Windows CI starts hidden programs in
        // `windows_native_run_and_cancel`.
        assert!(
            CommandSpec::new("x")
                .console(ConsoleWindow::Hidden)
                .to_command(Start::Spawn)
                .is_ok()
        );
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn windows_native_run_and_cancel() {
        let result = run(
            &CommandSpec::new("cmd.exe").args(["/D", "/C", "exit 7"]),
            RunOptions::default(),
        )
        .await
        .unwrap();
        assert_eq!(result.code, Some(7));
        let token = CancellationToken::new();
        let cancel = token.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(150)).await;
            cancel.cancel();
        });
        let result = tokio::time::timeout(
            Duration::from_secs(10),
            run(
                &CommandSpec::new("powershell.exe").args([
                    "-NoProfile",
                    "-Command",
                    "Start-Sleep -Seconds 30",
                ]),
                RunOptions::default().cancel(token),
            ),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(result.aborted);
    }

    /// Started by [`runs_from_non_latin_folders`] as a copy of this test
    /// binary: reports what it was given to the file named in
    /// `IRORI_ECHO_OUT`. Does nothing when run on its own.
    #[test]
    #[ignore = "helper started by runs_from_non_latin_folders"]
    fn echo_helper() {
        let Some(out) = std::env::var_os("IRORI_ECHO_OUT") else {
            return;
        };
        let args: Vec<String> = std::env::args().collect();
        let skipped = args
            .iter()
            .position(|a| a == "--skip")
            .and_then(|i| args.get(i + 1))
            .cloned()
            .unwrap_or_default();
        let report = [
            std::env::var("IRORI_ECHO").unwrap_or_default(),
            skipped,
            std::env::current_dir().unwrap().display().to_string(),
            std::env::current_exe().unwrap().display().to_string(),
        ]
        .join("\n");
        std::fs::write(out, report).unwrap();
    }

    /// Games installed under Japanese, Chinese or Cyrillic folder names
    /// must start, with such arguments, variables, working folder and log
    /// file (Heroic #5418 broke exactly this on Windows).
    #[tokio::test]
    async fn runs_from_non_latin_folders() {
        let dir = tempfile::tempdir().unwrap();
        let games = dir.path().join("ゲーム フォルダ").join("游戏 Игра");
        std::fs::create_dir_all(&games).unwrap();
        let exe = games.join(if cfg!(windows) {
            "ゲーム.exe"
        } else {
            "ゲーム"
        });
        let current_exe = std::env::current_exe().unwrap();
        #[cfg(unix)]
        if std::fs::hard_link(&current_exe, &exe).is_err() {
            std::fs::copy(&current_exe, &exe).unwrap();
        }
        #[cfg(not(unix))]
        std::fs::copy(&current_exe, &exe).unwrap();
        let out = games.join("報告.txt");
        let log = dir.path().join("ログ").join("ゲーム.log");
        let spec = CommandSpec::new(&exe)
            .args([
                "process::tests::echo_helper",
                "--exact",
                "--ignored",
                "--test-threads=1",
                "--skip",
                "引数 аргумент",
            ])
            .env("IRORI_ECHO", "値 значение")
            .env("IRORI_ECHO_OUT", out.to_string_lossy().into_owned())
            .cwd(&games);
        let mut child = spawn(&spec, Some(&log)).unwrap();
        let status = tokio::time::timeout(Duration::from_secs(60), child.wait())
            .await
            .unwrap()
            .unwrap();
        assert!(
            status.success(),
            "{}",
            std::fs::read_to_string(&log).unwrap_or_default()
        );
        let report = std::fs::read_to_string(&out).unwrap();
        let lines: Vec<&str> = report.lines().collect();
        assert_eq!(lines[0], "値 значение");
        assert_eq!(lines[1], "引数 аргумент");
        let same = |a: &str, b: &Path| {
            std::fs::canonicalize(a).unwrap() == std::fs::canonicalize(b).unwrap()
        };
        assert!(same(lines[2], &games), "cwd {}", lines[2]);
        assert!(same(lines[3], &exe), "exe {}", lines[3]);
        assert!(log.is_file());
    }

    #[test]
    fn splits_like_a_shell() {
        assert_eq!(
            split_unix_args(r#"-a "b c" 'd e' f\ g "h\"i""#),
            vec!["-a", "b c", "d e", "f g", "h\"i"]
        );
        assert!(split_args("   ").is_empty());
        assert_eq!(split_unix_args("''"), vec![""]);
    }

    #[test]
    fn windows_paths_and_crt_examples() {
        assert_eq!(
            split_windows_args(r#"C:\Games\Game.exe "C:\My Games\"folder" \\server\share """#),
            [
                r"C:\Games\Game.exe",
                r#"C:\My Games"folder"#,
                r"\\server\share",
                ""
            ]
        );
        assert_eq!(
            split_windows_args(r#"a\\\b d"e f"g h"#),
            [r"a\\\b", "de fg", "h"]
        );
        assert_eq!(split_windows_args(r#"a"b"" c d"#), ["ab\" c d"]);
    }

    #[test]
    fn the_launch_env_marker_becomes_the_commands_variables() {
        let spec = CommandSpec::new("bwrap")
            .args(["--clearenv", LAUNCH_ENV, "--", "game", LAUNCH_ENV])
            .env("B", "2")
            .env("A", "1 x");
        let args: Vec<String> = spec
            .expanded_args()
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            args,
            [
                "--clearenv",
                "--setenv",
                "A",
                "1 x",
                "--setenv",
                "B",
                "2",
                "--",
                "game",
                LAUNCH_ENV
            ]
        );
        assert_eq!(CommandSpec::new("x").arg("y").expanded_args(), ["y"]);
    }

    #[test]
    fn launch_env_emits_unsetenv_before_setenv() {
        let spec = CommandSpec::new("bwrap")
            .args(["--clearenv", LAUNCH_ENV, "--", "game"])
            .env_removes(["MANGOHUD_CONFIG", "DISABLE_MANGOHUD"])
            .env("MANGOHUD", "1")
            .env("MANGOHUD_CONFIGFILE", "/data/mangohud/global.conf");
        let args: Vec<String> = spec
            .expanded_args()
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            args,
            [
                "--clearenv",
                "--unsetenv",
                "MANGOHUD_CONFIG",
                "--unsetenv",
                "DISABLE_MANGOHUD",
                "--setenv",
                "MANGOHUD",
                "1",
                "--setenv",
                "MANGOHUD_CONFIGFILE",
                "/data/mangohud/global.conf",
                "--",
                "game",
            ]
        );
    }

    #[test]
    fn empty_json_deserializes_app_and_game_settings_with_hud_defaults() {
        let app: crate::AppSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(app.hud.mode, crate::GlobalHudMode::Off);
        assert_eq!(app.hud.mangohud.toggle_hud, crate::hud::DEFAULT_TOGGLE_HUD);
        assert_eq!(app.hud.metal.alignment, crate::MetalHudAlignment::TopRight);

        let game: crate::GameSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(game.game_hud.mode, crate::GameHudMode::InheritGlobal);
        assert!(game.game_hud.custom_mangohud.is_none());
        assert!(game.game_hud.custom_metal.is_none());
    }

    #[test]
    fn resolve_effective_hud_covers_inheritance_cloning_and_legacy_fallbacks() {
        use crate::hud::resolve_effective_hud;
        use crate::{
            GameHudMode, GameHudSettings, GlobalHudMode, GlobalHudSettings, HudBackend,
            MetalHudAlignment, MetalHudSettings, ResolvedHud,
        };

        let mut global = GlobalHudSettings {
            mode: GlobalHudMode::IroriProfile,
            ..Default::default()
        };
        global.mangohud.fps_limit = Some(90);
        global.metal.alignment = MetalHudAlignment::BottomRight;

        // Inherit global profile on Linux & macOS
        let inherit = GameHudSettings::default();
        match resolve_effective_hud(&global, &inherit, false, false, HudBackend::MangoHud) {
            ResolvedHud::MangoHudProfile(p) => assert_eq!(p.fps_limit, Some(90)),
            other => panic!("expected profile, got {other:?}"),
        }
        assert_eq!(
            resolve_effective_hud(&global, &inherit, false, false, HudBackend::MetalHud),
            ResolvedHud::MetalHud(MetalHudSettings {
                alignment: MetalHudAlignment::BottomRight
            })
        );

        // Disabled overrides global active profile
        let disabled = GameHudSettings {
            mode: GameHudMode::Disabled,
            ..Default::default()
        };
        assert_eq!(
            resolve_effective_hud(&global, &disabled, true, true, HudBackend::MangoHud),
            ResolvedHud::Disabled
        );
        assert_eq!(
            resolve_effective_hud(&global, &disabled, true, true, HudBackend::MetalHud),
            ResolvedHud::Disabled
        );

        // Custom mode clones global when custom profiles are None
        let mut custom = GameHudSettings {
            mode: GameHudMode::Custom,
            ..Default::default()
        };
        custom.ensure_custom_from(&global);
        assert_eq!(custom.custom_mangohud.as_ref().unwrap().fps_limit, Some(90));
        assert_eq!(
            custom.custom_metal.as_ref().unwrap().alignment,
            MetalHudAlignment::BottomRight
        );

        // Legacy fallbacks when global mode is Off and game inherits global
        let off_global = GlobalHudSettings::default();
        assert_eq!(
            resolve_effective_hud(&off_global, &inherit, true, false, HudBackend::MangoHud),
            ResolvedHud::MangoHudProfile(Box::new(off_global.mangohud.clone()))
        );
        assert_eq!(
            resolve_effective_hud(&off_global, &inherit, false, true, HudBackend::MetalHud),
            ResolvedHud::MetalHud(MetalHudSettings::default())
        );
        assert_eq!(
            resolve_effective_hud(&off_global, &inherit, false, false, HudBackend::MangoHud),
            ResolvedHud::Off
        );
        assert_eq!(
            resolve_effective_hud(&global, &inherit, true, true, HudBackend::Unsupported),
            ResolvedHud::Off
        );
    }

    #[test]
    fn windows_programs_keep_backslashes_on_every_system() {
        let line = r"-save C:\Users\me\saves -name a\b";
        assert_eq!(
            split_program_args(true, line),
            ["-save", r"C:\Users\me\saves", "-name", r"a\b"]
        );
        assert_eq!(split_program_args(false, line), split_args(line));
    }

    #[test]
    fn windows_argument_roundtrip_exhaustive() {
        // Exhaust the short strings over characters with special meaning, plus
        // Unicode and metacharacters. No test-only dependency is needed.
        let alphabet = ['a', ' ', '\t', '\\', '"', '\'', 'é', '$', '%'];
        let mut values = vec![String::new()];
        for _ in 0..4 {
            let previous = values.clone();
            values = previous
                .iter()
                .flat_map(|s| alphabet.iter().map(move |c| format!("{s}{c}")))
                .collect();
            for value in &values {
                let command = format!(
                    "{} {} {}",
                    windows_arg("before"),
                    windows_arg(value),
                    windows_arg("after")
                );
                assert_eq!(split_windows_args(&command), ["before", value, "after"]);
            }
        }
        assert_eq!(split_windows_args(&windows_arg("")), [""]);
    }

    #[test]
    fn masks_secret_flags() {
        let spec = CommandSpec::new("legendary").args([
            "auth",
            "--code",
            "abc",
            "--token=xyz",
            "--rpc-secret",
            "aria-secret-1",
            "--rpc-secret=aria-secret-2",
        ]);
        let shown = spec.to_string();
        for secret in ["abc", "xyz", "aria-secret-1", "aria-secret-2"] {
            assert!(!shown.contains(secret), "{shown}");
        }
        assert!(shown.contains("--rpc-secret ***"), "{shown}");
        assert!(shown.contains("--rpc-secret=***"), "{shown}");
    }

    #[test]
    fn raw_arg_is_retained_and_buildable() {
        let spec = CommandSpec::new("setup.exe")
            .arg("/S")
            .raw_arg(r"/D=C:\Games\My Game");
        assert_eq!(spec.args, vec![OsString::from("/S")]);
        assert_eq!(spec.raw_args, vec![OsString::from(r"/D=C:\Games\My Game")]);
        let shown = spec.to_string();
        assert!(shown.contains("/S"), "{shown}");
        assert!(shown.contains(r"/D=C:\Games\My Game"), "{shown}");
        assert!(spec.to_command(Start::Run).is_ok());
    }

    #[test]
    fn masks_epic_launch_parameters() {
        let spec = CommandSpec::new("game.exe").args([
            "-AUTH_PASSWORD=code1",
            "-epicusername=Player",
            "-epicuserid=abc123",
            "link2ea://launchgame/1?platform=epic&theme=x&AUTH_PASSWORD=code2&epicuserid=abc123",
        ]);
        let shown = spec.to_string();
        for secret in ["code1", "code2", "Player", "abc123"] {
            assert!(!shown.contains(secret), "{shown}");
        }
        assert!(shown.contains("platform=epic"), "{shown}");
    }

    #[test]
    fn masks_secret_looking_variables() {
        let spec = CommandSpec::new("game")
            .env("MY_API_KEY", "k1")
            .env("AMAZON_GAMES_FUEL_ENTITLEMENT_ID", "k2")
            .env("XODUS_XSTS_PLAYFAB", "XBL3.0 x=1;k3")
            .env("XODUS_ACCOUNT_HASH", "k4")
            .env("DXVK_HUD", "fps");
        let shown = spec.to_string();
        for secret in ["k1", "k2", "k3", "k4"] {
            assert!(!shown.contains(secret), "{shown}");
        }
        assert!(shown.contains("DXVK_HUD=fps"), "{shown}");
    }

    #[test]
    fn wraps_commands() {
        let spec = CommandSpec::new("/bin/game").arg("--x").wrapped(&[
            vec!["gamemoderun".into()],
            vec!["mangohud".into(), "--dlsym".into()],
        ]);
        assert_eq!(spec.program, PathBuf::from("gamemoderun"));
        assert_eq!(
            spec.args,
            vec!["mangohud", "--dlsym", "/bin/game", "--x"]
                .into_iter()
                .map(OsString::from)
                .collect::<Vec<_>>()
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn streams_and_captures() {
        let spec = CommandSpec::new("sh").args(["-c", "printf 'a\\rb\\n'; echo err >&2; exit 3"]);
        let lines = std::sync::Arc::new(parking_lot::Mutex::new(Vec::new()));
        let l2 = lines.clone();
        let res = run(
            &spec,
            RunOptions::default().on_line(move |s, l| l2.lock().push((s, l.to_string()))),
        )
        .await
        .unwrap();
        assert_eq!(res.code, Some(3));
        assert_eq!(res.stderr.trim(), "err");
        let got = lines.lock().clone();
        assert!(got.contains(&(Stream::Stdout, "a".into())));
        assert!(got.contains(&(Stream::Stdout, "b".into())));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn cancellation_kills_group() {
        let token = CancellationToken::new();
        let t2 = token.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            t2.cancel();
        });
        let spec = CommandSpec::new("sh").args(["-c", "sleep 30 & sleep 30"]);
        let res = run(&spec, RunOptions::default().cancel(token))
            .await
            .unwrap();
        assert!(res.aborted);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn wait_pids_exit_wakes_when_process_terminates() {
        let mut child = std::process::Command::new("sh")
            .args(["-c", "sleep 0.05"])
            .spawn()
            .unwrap();
        let started = std::time::Instant::now();
        let waited = wait_pids_exit(&[child.id()], Duration::from_secs(5));
        let elapsed = started.elapsed();
        let _ = child.wait();
        assert!(waited);
        assert!(elapsed < Duration::from_secs(1), "took {elapsed:?}");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn wait_pid_exit_distinguishes_exit_timeout_and_gone() {
        let mut short = std::process::Command::new("sh")
            .args(["-c", "sleep 0.05"])
            .spawn()
            .unwrap();
        let started = std::time::Instant::now();
        let exited = wait_pid_exit(short.id(), Duration::from_secs(5));
        let elapsed = started.elapsed();
        let _ = short.wait();
        assert_eq!(exited, Some(true));
        assert!(elapsed < Duration::from_secs(1), "took {elapsed:?}");

        let mut running = std::process::Command::new("sh")
            .args(["-c", "sleep 10"])
            .spawn()
            .unwrap();
        let pid = running.id();
        assert_eq!(wait_pid_exit(pid, Duration::from_millis(40)), Some(false));
        let _ = running.kill();
        let _ = running.wait();
        assert_eq!(wait_pid_exit(pid, Duration::from_millis(40)), Some(true));
    }

    /// What an opener starts may outlive it and hold whatever it was given:
    /// Irori neither waits for that nor hands it a pipe, and it runs in a
    /// process group of its own.
    #[cfg(unix)]
    #[tokio::test]
    async fn opens_detached_without_pipes_or_waiting() {
        let started = std::time::Instant::now();
        let holds_output = CommandSpec::new("sh").args(["-c", "sleep 30 & exit 0"]);
        open_detached(&holds_output).await.unwrap();
        assert!(started.elapsed() < Duration::from_secs(10));

        let no_pipes = CommandSpec::new("sh").args([
            "-c",
            "for fd in 0 1 2; do [ -p /dev/fd/$fd ] && exit 9; done; \
             [ \"$(ps -o pgid= -p $$ | tr -d ' ')\" = \"$$\" ] || exit 8; exit 0",
        ]);
        open_detached(&no_pipes).await.unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn an_opener_that_refuses_is_an_error() {
        let refuses = CommandSpec::new("sh").args(["-c", "exit 4"]);
        let e = open_detached(&refuses).await.unwrap_err();
        assert!(format!("{e:#}").contains('4'), "{e:#}");
        assert!(
            open_detached(&CommandSpec::new("/nonexistent/opener"))
                .await
                .is_err()
        );
        // One still running when the wait ends started what opens the link.
        let foreground = CommandSpec::new("sh").args(["-c", "sleep 30"]);
        open_detached_within(&foreground, Duration::from_millis(200))
            .await
            .unwrap();
    }

    #[test]
    fn retries_spawn_on_executable_file_busy_and_stops_on_other_errors() {
        let mut attempts = 0;
        let mut sleeps = Vec::new();
        let value = retry_on_executable_file_busy(
            || {
                attempts += 1;
                if attempts <= 2 {
                    Err(std::io::Error::from(std::io::ErrorKind::ExecutableFileBusy))
                } else {
                    Ok(42)
                }
            },
            |d| sleeps.push(d.as_millis() as u64),
        )
        .unwrap();
        assert_eq!(value, 42);
        assert_eq!(attempts, 3);
        assert_eq!(sleeps, vec![2, 4]);

        let mut not_found_attempts = 0;
        let mut not_found_sleeps = Vec::new();
        let err = retry_on_executable_file_busy::<()>(
            || {
                not_found_attempts += 1;
                Err(std::io::Error::from(std::io::ErrorKind::NotFound))
            },
            |d| not_found_sleeps.push(d.as_millis() as u64),
        )
        .unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::NotFound);
        assert_eq!(not_found_attempts, 1);
        assert!(not_found_sleeps.is_empty());

        let mut exhausted_attempts = 0;
        let mut exhausted_sleeps = Vec::new();
        let err = retry_on_executable_file_busy::<()>(
            || {
                exhausted_attempts += 1;
                Err(std::io::Error::from(std::io::ErrorKind::ExecutableFileBusy))
            },
            |d| exhausted_sleeps.push(d.as_millis() as u64),
        )
        .unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::ExecutableFileBusy);
        assert_eq!(exhausted_attempts, 6);
        assert_eq!(exhausted_sleeps, vec![2, 4, 8, 16, 32]);
    }

    #[test]
    fn reinjects_saved_host_mangohud_unless_overridden_or_removed() {
        let saved = Some(OsStr::new("1"));

        // Neither set nor removed: re-injects host MANGOHUD.
        let inherited = CommandSpec::new("game")
            .to_command_with_host_mangohud(Start::Spawn, saved)
            .unwrap();
        let inherited_envs: Vec<_> = inherited.as_std().get_envs().collect();
        assert!(
            inherited_envs.contains(&(OsStr::new("MANGOHUD"), Some(OsStr::new("1")))),
            "{inherited_envs:?}"
        );

        // Explicitly set (e.g. HUD off): spec's value takes precedence.
        let overridden = CommandSpec::new("game")
            .env("MANGOHUD", "0")
            .to_command_with_host_mangohud(Start::Spawn, saved)
            .unwrap();
        let overridden_envs: Vec<_> = overridden.as_std().get_envs().collect();
        assert!(
            overridden_envs.contains(&(OsStr::new("MANGOHUD"), Some(OsStr::new("0")))),
            "{overridden_envs:?}"
        );
        assert!(
            !overridden_envs.contains(&(OsStr::new("MANGOHUD"), Some(OsStr::new("1")))),
            "{overridden_envs:?}"
        );

        // Explicitly removed (e.g. gamescope --mangoapp): stays removed.
        let removed = CommandSpec::new("game")
            .env_remove("MANGOHUD")
            .to_command_with_host_mangohud(Start::Spawn, saved)
            .unwrap();
        let removed_envs: Vec<_> = removed.as_std().get_envs().collect();
        assert!(
            removed_envs.contains(&(OsStr::new("MANGOHUD"), None)),
            "{removed_envs:?}"
        );
        assert!(
            !removed_envs.contains(&(OsStr::new("MANGOHUD"), Some(OsStr::new("1")))),
            "{removed_envs:?}"
        );

        // No saved value: MANGOHUD is not touched.
        let untouched = CommandSpec::new("game")
            .to_command_with_host_mangohud(Start::Spawn, None)
            .unwrap();
        let untouched_envs: Vec<_> = untouched.as_std().get_envs().collect();
        assert!(
            !untouched_envs
                .iter()
                .any(|(k, _)| *k == OsStr::new("MANGOHUD")),
            "{untouched_envs:?}"
        );
    }
}
