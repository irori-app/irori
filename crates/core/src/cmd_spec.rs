//! Pure command specification, shell/Windows argument parsing, and secret-masking
//! helpers shared across launch plans, settings, and process execution.
//!
//! Process spawning, tracking, and OS signaling live in `irori_core_io::process`.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use anyhow::Result;
use once_cell::sync::Lazy;
use regex::Regex;
pub use tokio_util::sync::CancellationToken;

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
/// by `irori_core_io::process::{run, spawn}`.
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
    /// Hidden for `run`, whose output Irori reads (tools, scripts, installers);
    /// shown for `spawn`, which starts games and the programs beside them: a
    /// console game needs its console to be played.
    #[default]
    Auto,
    /// Never a console window.
    Hidden,
    /// A console window for a console program.
    Shown,
}

/// Windows' `CREATE_NO_WINDOW` process creation flag.
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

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

pub fn split_unix_args(input: &str) -> Vec<String> {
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
