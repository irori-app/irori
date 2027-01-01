//! Running programs and games: process groups, line streaming, cancellation
//! and bounded output capture.

mod run;
mod track;
pub use irori_core::cmd_spec::{
    CREATE_NO_WINDOW, CancellationToken, CommandSpec, ConsoleWindow, LAUNCH_ENV, hide_console,
    host_mangohud, is_secret_var, program_command, save_host_mangohud, shell_quote, split_args,
    split_args_checked, split_program_args, split_unix_args, split_windows_args, windows_arg,
    windows_script_interpreter,
};
pub use run::{probe_with_timeout, run, run_with_timeout};
#[cfg(unix)]
pub use track::group_alive;
pub use track::{
    kill_group, process_exe_path, resolve_process_exe, runs_from, terminate, wait_pid_exit,
    wait_pids_exit,
};

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Stdio;
#[cfg(any(unix, test))]
use std::time::Duration;

use anyhow::{Context as _, Result};
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::mpsc;

/// Which pipe a line came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stream {
    Stdout,
    Stderr,
}

/// How a command is started, which [`ConsoleWindow::Auto`] decides by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Start {
    /// [`run`]: Irori reads the output and waits.
    Run,
    /// [`spawn`]: a game or a program the user started.
    Spawn,
}

/// Whether `console` started as `start` hides the console window.
fn hides_console(console: ConsoleWindow, start: Start) -> bool {
    match console {
        ConsoleWindow::Hidden => true,
        ConsoleWindow::Shown => false,
        ConsoleWindow::Auto => start == Start::Run,
    }
}

pub(super) fn to_command(spec: &CommandSpec, start: Start) -> Result<Command> {
    to_command_with_host_mangohud(spec, start, host_mangohud())
}

fn to_command_with_host_mangohud(
    spec: &CommandSpec,
    start: Start,
    saved_mangohud: Option<&OsStr>,
) -> Result<Command> {
    let program =
        if cfg!(target_os = "macos") && spec.program.extension().is_some_and(|e| e == "app") {
            irori_core::platform::bundle_executable(&spec.program)?
        } else {
            spec.program.clone()
        };
    let mut cmd = Command::new(program);
    cmd.args(spec.expanded_args());
    for raw in &spec.raw_args {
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
        && !spec.env.contains_key("MANGOHUD")
        && !spec.env_remove.iter().any(|k| k == "MANGOHUD")
    {
        cmd.env("MANGOHUD", value);
    }
    for key in &spec.env_remove {
        cmd.env_remove(key);
    }
    cmd.envs(&spec.env);
    if let Some(dir) = &spec.cwd {
        cmd.current_dir(dir);
    }
    // Own process group so cancellation reaches every descendant
    // (wine, wineserver children, game processes).
    #[cfg(unix)]
    cmd.process_group(0);
    if hides_console(spec.console, start) {
        hide_console(cmd.as_std_mut());
    }
    cmd.kill_on_drop(false);
    Ok(cmd)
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
    let mut cmd = to_command(spec, Start::Run)?;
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
            irori_core::task::spawn(async move {
                let _ = child.wait().await;
            });
            Ok((None, None))
        }
    }
}

/// Start a long-lived process (a game) without piping its output through
/// memory: stdout/stderr go straight to `log_file` (or are discarded).
pub fn spawn(spec: &CommandSpec, log_file: Option<&Path>) -> Result<Child> {
    tracing::info!(command = %spec, "spawn");
    let mut cmd = to_command(spec, Start::Spawn)?;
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
    let mut cmd = to_command(spec, Start::Run)?;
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

/// Best-effort hint to size a child stdin pipe buffer on Linux (for example
/// shrinking the default 64 KB buffer to reduce PCM playback latency).
/// No-op on macOS and Windows.
#[cfg(target_os = "linux")]
pub fn tune_stdin_pipe_size(stdin: &tokio::process::ChildStdin, bytes: i32) {
    if let Err(err) = nix::fcntl::fcntl(stdin, nix::fcntl::FcntlArg::F_SETPIPE_SZ(bytes)) {
        tracing::debug!(bytes, "F_SETPIPE_SZ on stdin ignored: {err}");
    }
}

/// No-op outside Linux.
#[cfg(not(target_os = "linux"))]
pub fn tune_stdin_pipe_size(_stdin: &tokio::process::ChildStdin, _bytes: i32) {}

/// Start a tool Irori feeds a stream of bytes into (an audio output reading
/// raw PCM on its standard input), with stdin and stderr piped, stdout
/// discarded, and no console window. Killed when the returned child is dropped.
pub fn spawn_fed(spec: &CommandSpec) -> Result<Child> {
    tracing::debug!(command = %spec, "spawn fed");
    let mut cmd = to_command(spec, Start::Run)?;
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

fn pump<R: AsyncRead + Unpin + Send + 'static>(
    reader: R,
    stream: Stream,
    tx: mpsc::Sender<(Stream, String)>,
) -> tokio::task::JoinHandle<()> {
    irori_core::task::spawn_erased(Box::pin(async move {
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
