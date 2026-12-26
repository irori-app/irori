//! Running programs and games: process groups, line streaming, cancellation
//! and bounded output capture.

mod run;
pub use run::{run, run_with_timeout};

use std::borrow::Cow;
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
static SECRET_PARAM: Lazy<Regex> =
    lazy_regex::lazy_regex!(r"(?i)\b(AUTH_PASSWORD|epicusername|epicuserid)=[^&\s]*");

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

/// Like [`split_args`], but reject an unfinished quoted argument in a new
/// command template. An apostrophe between letters is a literal name character.
pub fn split_args_checked(input: &str) -> Result<Vec<String>> {
    let (args, balanced) = if cfg!(windows) {
        windows_tokens(input)
    } else {
        unix_tokens(input, true)
    };
    anyhow::ensure!(balanced, "unclosed quotation mark in argument list");
    Ok(args)
}

pub(crate) fn split_unix_args(input: &str) -> Vec<String> {
    unix_tokens(input, false).0
}

fn unix_tokens(input: &str, checked: bool) -> (Vec<String>, bool) {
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
            (None, '\'')
                if checked
                    && cur.ends_with(char::is_alphanumeric)
                    && chars.peek().is_some_and(|c| c.is_alphanumeric()) =>
            {
                cur.push(c)
            }
            (None, '\\')
                if checked
                    && cur.as_bytes().get(1) == Some(&b':')
                    && cur.as_bytes()[0].is_ascii_alphabetic() =>
            {
                cur.push(c)
            }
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
    (out, quote.is_none())
}

/// Parse an argument tail using Microsoft's CRT quoting rules. Backslashes
/// remain path separators unless immediately followed by a double quote.
/// This parses arguments, not `argv[0]`, which has different Windows rules.
pub fn split_windows_args(input: &str) -> Vec<String> {
    windows_tokens(input).0
}

fn windows_tokens(input: &str) -> (Vec<String>, bool) {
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
        if quoted {
            return (result, false);
        }
    }
    (result, true)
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
    /// Keep a piped stdin open until the process exits or is cancelled.
    /// Needed for drivers like `aurelia --json login --qr` that treat EOF on
    /// stdin as driver disconnect.
    pub keep_stdin_open: bool,
    /// Optional bytes written to the open stdin pipe when cancelled (before
    /// closing stdin and falling back to process termination).
    pub cancel_stdin_line: Option<Vec<u8>>,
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

    pub fn keep_stdin_open(mut self) -> Self {
        self.keep_stdin_open = true;
        self
    }

    pub fn cancel_stdin_line(mut self, data: impl Into<Vec<u8>>) -> Self {
        self.keep_stdin_open = true;
        self.cancel_stdin_line = Some(data.into());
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

    /// Last non-empty stderr line (or up to 3 lines when the final line is a
    /// short continuation like `-y`), for error messages.
    pub fn error_summary(&self) -> String {
        fn is_noise(line: &str) -> bool {
            line.contains(":fixme:")
                || line.contains("[MANGOHUD]")
                || line.starts_with("WARNING: radv")
                || line == "ntsync: up and running."
                || line == "fsync: up and running."
                || line == "esync: up and running."
        }
        let source = if self.stderr.lines().any(|l| !l.trim().is_empty()) {
            self.stderr.as_str()
        } else {
            self.stdout.as_str()
        };
        let all_lines: Vec<&str> = source
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        let meaningful: Vec<&str> = all_lines.iter().copied().filter(|l| !is_noise(l)).collect();
        let lines = if meaningful.is_empty() {
            &all_lines
        } else {
            &meaningful
        };
        let Some(&last) = lines.last() else {
            return "process failed".to_string();
        };
        if last.len() <= 32 || last.starts_with('-') {
            let start = lines.len().saturating_sub(3);
            return lines[start..].join(" ");
        }
        last.to_string()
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

/// Maximum tail bytes read back from a failed detached opener's stderr file.
const OPEN_STDERR_LIMIT: u64 = 4096;

/// Maximum characters included from a failed opener's stderr in the error text.
const OPEN_STDERR_MAX_CHARS: usize = 240;

/// Unique temporary regular file for capturing a detached opener's stderr
/// without handing it a pipe (so grandchildren never hit `SIGPIPE` or block
/// [`open_detached_within`]).
struct OpenerStderr(std::fs::File);

impl OpenerStderr {
    fn create() -> Option<Self> {
        static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let dir = std::env::temp_dir();
        let pid = std::process::id();
        for _ in 0..4 {
            let id = NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let path = dir.join(format!("irori-opener-{pid}-{id}.err"));
            let mut opts = std::fs::OpenOptions::new();
            opts.read(true).write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt as _;
                opts.mode(0o600);
            }
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt as _;
                // FILE_FLAG_DELETE_ON_CLOSE: kernel removes the file once the
                // parent and any child holding the duplicated handle close it.
                opts.custom_flags(0x0400_0000);
            }
            match opts.open(&path) {
                Ok(file) => {
                    // Unlink immediately on Unix so no temp file survives if
                    // Irori exits while a foreground opener keeps the fd open.
                    #[cfg(unix)]
                    if let Err(e) = std::fs::remove_file(&path) {
                        tracing::debug!(
                            path = %path.display(),
                            "could not unlink opener stderr file: {e}"
                        );
                    }
                    return Some(Self(file));
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => {
                    tracing::debug!("could not create opener stderr file: {e}");
                    return None;
                }
            }
        }
        None
    }

    fn stdio(&self) -> Option<Stdio> {
        self.0.try_clone().ok().map(Stdio::from)
    }

    fn read_summary(mut self) -> Option<String> {
        use std::io::{Read as _, Seek as _, SeekFrom};
        let len = self.0.metadata().ok()?.len();
        if len == 0 {
            return None;
        }
        let truncated = len > OPEN_STDERR_LIMIT;
        let offset = len.saturating_sub(OPEN_STDERR_LIMIT);
        self.0.seek(SeekFrom::Start(offset)).ok()?;
        let mut buf = Vec::new();
        (&mut self.0)
            .take(OPEN_STDERR_LIMIT)
            .read_to_end(&mut buf)
            .ok()?;
        let text = String::from_utf8_lossy(&buf);
        let text = if truncated {
            text.split_once('\n')
                .map_or(text.as_ref(), |(_, rest)| rest)
        } else {
            text.as_ref()
        };
        if !text.lines().any(|l| !l.trim().is_empty()) {
            return None;
        }
        let summary = ExecResult {
            stderr: text.to_string(),
            ..Default::default()
        }
        .error_summary();
        Some(truncate_chars(&summary, OPEN_STDERR_MAX_CHARS))
    }
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    match s.char_indices().nth(max_chars) {
        Some((idx, _)) => format!("{}...", s.get(..idx).unwrap_or(s)),
        None => s.to_string(),
    }
}

/// Like [`open_detached`], but stops waiting for an immediate exit status
/// after `wait` and lets a still-running child continue in the background.
pub async fn open_detached_within(spec: &CommandSpec, wait: std::time::Duration) -> Result<()> {
    let (status, stderr) = start_detached_inner(spec, wait, true).await?;
    if let Some(status) = status
        && !status.success()
    {
        let name = spec
            .program
            .file_name()
            .unwrap_or(spec.program.as_os_str())
            .to_string_lossy();
        match stderr.and_then(OpenerStderr::read_summary) {
            Some(detail) => anyhow::bail!("{name} couldn't open it ({status}): {detail}"),
            None => anyhow::bail!("{name} couldn't open it ({status})"),
        }
    }
    Ok(())
}

/// Start `spec` detached as [`open_detached_within`] does, but leave its exit
/// status to the caller: `Some` when it exited within `wait`, `None` when it
/// was still running and is reaped in the background. Only failing to start
/// it is an error. For programs whose exit status says nothing about whether
/// they handed the request on (a second `GalaxyClient.exe` passes it to the
/// running client and exits with `-1`).
pub async fn start_detached_within(
    spec: &CommandSpec,
    wait: std::time::Duration,
) -> Result<Option<std::process::ExitStatus>> {
    start_detached_inner(spec, wait, false)
        .await
        .map(|(status, _)| status)
}

async fn start_detached_inner(
    spec: &CommandSpec,
    wait: std::time::Duration,
    capture_stderr: bool,
) -> Result<(Option<std::process::ExitStatus>, Option<OpenerStderr>)> {
    tracing::info!(command = %spec, "open");
    let mut cmd = spec.to_command(Start::Run)?;
    let stderr_capture = if capture_stderr {
        OpenerStderr::create()
    } else {
        None
    };
    let stderr_stdio = stderr_capture
        .as_ref()
        .and_then(OpenerStderr::stdio)
        .unwrap_or_else(Stdio::null);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(stderr_stdio);
    let mut child = spawn_command(&mut cmd)
        .with_context(|| format!("failed to start {}", spec.program.display()))?;
    match tokio::time::timeout(wait, child.wait()).await {
        Ok(status) => Ok((Some(status?), stderr_capture)),
        Err(_) => {
            // Still running: it is the program the link opened, or holds
            // it. Reap it whenever it ends.
            drop(stderr_capture);
            crate::task::spawn(async move {
                let _ = child.wait().await;
            });
            Ok((None, None))
        }
    }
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

/// Full executable path of `pid` on Windows via `PROCESS_QUERY_LIMITED_INFORMATION`
/// and `QueryFullProcessImageNameW`. Works for elevated processes when the caller
/// is not elevated, where `sysinfo` (`GetModuleFileNameExW`) returns an empty path.
#[cfg(windows)]
pub fn process_exe_path(pid: u32) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt as _;

    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_INSUFFICIENT_BUFFER, GetLastError, HANDLE,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };

    struct HandleGuard(HANDLE);
    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: `self.0` is an open process handle returned by `OpenProcess`.
                #[expect(unsafe_code, reason = "OS process handle and pidfd/poll FFI")]
                unsafe {
                    CloseHandle(self.0)
                };
            }
        }
    }

    if pid == 0 {
        return None;
    }
    // SAFETY: `OpenProcess` is safe to call for any PID; null indicates failure.
    #[expect(unsafe_code, reason = "OS process handle and pidfd/poll FFI")]
    let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if raw.is_null() {
        return None;
    }
    let handle = HandleGuard(raw);

    let mut stack_buf = [0u16; 512];
    let mut len = stack_buf.len() as u32;
    // SAFETY: `handle.0` is a valid process handle and `stack_buf` has `len` writable elements.
    #[expect(unsafe_code, reason = "OS process handle and pidfd/poll FFI")]
    if unsafe { QueryFullProcessImageNameW(handle.0, 0, stack_buf.as_mut_ptr(), &mut len) } != 0 {
        return (len > 0).then(|| PathBuf::from(OsString::from_wide(&stack_buf[..len as usize])));
    }
    // SAFETY: reads the error code of the immediately preceding `QueryFullProcessImageNameW` call.
    #[expect(unsafe_code, reason = "OS process handle and pidfd/poll FFI")]
    if unsafe { GetLastError() } != ERROR_INSUFFICIENT_BUFFER {
        return None;
    }

    let mut capacity = 1024usize;
    while capacity <= 32_768 {
        let mut heap_buf = vec![0u16; capacity];
        let mut heap_len = heap_buf.len() as u32;
        // SAFETY: `handle.0` is a valid process handle and `heap_buf` has `heap_len` writable elements.
        #[expect(unsafe_code, reason = "OS process handle and pidfd/poll FFI")]
        if unsafe { QueryFullProcessImageNameW(handle.0, 0, heap_buf.as_mut_ptr(), &mut heap_len) }
            != 0
        {
            return (heap_len > 0)
                .then(|| PathBuf::from(OsString::from_wide(&heap_buf[..heap_len as usize])));
        }
        // SAFETY: reads the error code of the immediately preceding `QueryFullProcessImageNameW` call.
        #[expect(unsafe_code, reason = "OS process handle and pidfd/poll FFI")]
        if unsafe { GetLastError() } != ERROR_INSUFFICIENT_BUFFER {
            return None;
        }
        capacity *= 2;
    }
    None
}

/// Full executable path of `pid` on Windows; always `None` on other platforms.
#[cfg(not(windows))]
pub fn process_exe_path(_pid: u32) -> Option<PathBuf> {
    None
}

/// Return `sysinfo_exe` when non-empty, otherwise fall back to [`process_exe_path`]
/// on Windows so watchers can still detect elevated game processes from a
/// standard-user Irori.
pub fn resolve_process_exe<'a>(pid: u32, sysinfo_exe: Option<&'a Path>) -> Option<Cow<'a, Path>> {
    resolve_process_exe_with(sysinfo_exe, || process_exe_path(pid))
}

fn resolve_process_exe_with<'a>(
    sysinfo_exe: Option<&'a Path>,
    fallback: impl FnOnce() -> Option<PathBuf>,
) -> Option<Cow<'a, Path>> {
    if let Some(path) = sysinfo_exe
        && !path.as_os_str().is_empty()
    {
        return Some(Cow::Borrowed(path));
    }
    fallback()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Cow::Owned)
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
    spawn_with_pipes(spec, false, None)
}

/// Variant of [`spawn_piped`] that accepts an explicit `stdout` handle (for
/// example a larger OS-buffered anonymous pipe on Windows).
pub fn spawn_piped_with_stdout(spec: &CommandSpec, stdout: Option<Stdio>) -> Result<Child> {
    spawn_with_pipes(spec, false, stdout)
}

/// Optionally keep a private input pipe for live player commands and/or an
/// explicit `stdout` handle.
pub fn spawn_with_pipes(
    spec: &CommandSpec,
    interactive: bool,
    stdout: Option<Stdio>,
) -> Result<Child> {
    tracing::debug!(command = %spec, "spawn piped");
    let mut cmd = spec.to_command(Start::Run)?;
    cmd.stdin(if interactive {
        Stdio::piped()
    } else {
        Stdio::null()
    })
    .stdout(stdout.unwrap_or_else(Stdio::piped))
    .stderr(Stdio::piped())
    .kill_on_drop(true);
    spawn_command(&mut cmd).with_context(|| format!("failed to start {}", spec.program.display()))
}

/// Best-effort hint to enlarge a child stdout pipe buffer on Linux (from the
/// 64 KB default up to `bytes`, clamped by `/proc/sys/fs/pipe-max-size`).
/// No-op on macOS (XNU auto-sizes pipes) and Windows (handled at `CreatePipe`).
#[cfg(target_os = "linux")]
pub fn tune_pipe_size(stdout: &tokio::process::ChildStdout, bytes: i32) {
    if let Err(err) = nix::fcntl::fcntl(stdout, nix::fcntl::FcntlArg::F_SETPIPE_SZ(bytes)) {
        tracing::debug!(bytes, "F_SETPIPE_SZ ignored: {err}");
    }
}

/// No-op outside Linux (XNU auto-sizes pipes on macOS; Windows uses `CreatePipe`).
#[cfg(not(target_os = "linux"))]
pub fn tune_pipe_size(_stdout: &tokio::process::ChildStdout, _bytes: i32) {}

/// Start a tool Irori feeds a stream of bytes into (an audio output reading
/// raw PCM on its standard input), with stdin and stderr piped, stdout
/// discarded, and no console window. Killed when the returned child is dropped.
pub fn spawn_fed(spec: &CommandSpec) -> Result<Child> {
    tracing::debug!(command = %spec, "spawn fed");
    let mut cmd = spec.to_command(Start::Run)?;
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    spawn_command(&mut cmd).with_context(|| format!("failed to start {}", spec.program.display()))
}

/// Spawn a prepared `Command`, retrying brief Unix `ETXTBSY` races.
pub fn spawn_command(cmd: &mut Command) -> std::io::Result<Child> {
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
                    #[expect(unsafe_code, reason = "OS process handle and pidfd/poll FFI")]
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
        #[expect(unsafe_code, reason = "OS process handle and pidfd/poll FFI")]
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
        #[expect(unsafe_code, reason = "OS process handle and pidfd/poll FFI")]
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
                #[expect(unsafe_code, reason = "OS process handle and pidfd/poll FFI")]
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
    #[expect(unsafe_code, reason = "OS process handle and pidfd/poll FFI")]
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
            #[expect(unsafe_code, reason = "OS process handle and pidfd/poll FFI")]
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
        #[expect(unsafe_code, reason = "OS process handle and pidfd/poll FFI")]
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
    crate::task::spawn_erased(Box::pin(async move {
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
    }))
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
mod tests;
