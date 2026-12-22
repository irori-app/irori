//! The replay buffer: while a game Irori started runs, gpu-screen-recorder
//! keeps the last moments of play in memory, and a clip of them is saved on
//! request (a controller chord, the tray, the command palette, a keyboard
//! shortcut or `irori --save-clip`). Linux only.
//!
//! Irori never bundles the recorder. It runs the one on `PATH`, else its
//! Flatpak, and the settings say how to install it when neither is there.
//! The recorder is its own process for the length of one session: Irori
//! itself does no capturing or encoding.
//!
//! A save sends the recorder SIGUSR1. It writes `Replay_<date>_<time>.mp4`
//! into the game's clip folder and prints that path, which Irori renames to
//! `<game> <date> <time>.mp4` and announces. The recorder process is found by
//! its output folder, which belongs to the session, so the Flatpak's process
//! inside its sandbox is found the same way as a native one.
//!
//! A recorder that stops by itself during the session (a GPU reset, a
//! monitor unplugged) is started again a few times, waiting longer each
//! time ([`restart_delay`]), unless the settings say not to. A saved clip is
//! linked in that day's journal note of the game.

pub mod bindings;
pub mod install;
mod shortcut;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, Result};
use chrono::NaiveDateTime;
use irori_core::process::{CancellationToken, CommandSpec, RunOptions, Stream};
use irori_core::settings::ReplaySettings;
use irori_core::{GameId, Notice, NoticeLevel};
use parking_lot::Mutex;

use crate::Backend;

pub use shortcut::{QuickLaunchShortcut, ShortcutState};

/// The recorder's Flathub id.
pub const FLATPAK_ID: &str = "com.dec05eba.gpu_screen_recorder";
/// The recorder's program name, on `PATH` and inside its Flatpak.
const PROGRAM: &str = "gpu-screen-recorder";
/// Clips are MP4: every player and video site takes them.
const CONTAINER: &str = "mp4";
/// How long the recorder gets to stop before its process group is ended.
const STOP_GRACE: Duration = Duration::from_secs(5);
/// A recorder that ran this long before stopping starts its restarts over.
const RAN_WELL: Duration = Duration::from_secs(60);
/// How long the recorder gets to describe itself.
const INFO_TIMEOUT: Duration = Duration::from_secs(5);

/// How long to wait before starting a recorder that stopped by itself for
/// the `attempt`-th time this session (0 first), or `None` to give up: a
/// recorder that can't run on this system would otherwise start forever.
pub fn restart_delay(attempt: u32) -> Option<Duration> {
    [2, 10, 30]
        .get(attempt as usize)
        .map(|s| Duration::from_secs(*s))
}

/// System-scope Flatpak path that `com.dec05eba.gpu_screen_recorder` hardcodes
/// when launching `kms-server-proxy` on the host for KMS capture. A `--user`
/// Flatpak install lacks this path, so KMS capture cannot succeed there.
const SYSTEM_FLATPAK_KMS_PROXY: &str = "/var/lib/flatpak/app/com.dec05eba.gpu_screen_recorder/current/active/files/bin/kms-server-proxy";

/// A gpu-screen-recorder Irori can run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Recorder {
    /// A program on `PATH`.
    Native(PathBuf),
    /// The Flathub package.
    Flatpak,
}

impl Recorder {
    /// Whether this recorder installation can use KMS (`-w screen` / connector)
    /// capture. Native installs support KMS directly; Flatpak installs only
    /// support KMS when installed in `--system` scope where `kms-server-proxy`
    /// lives at `/var/lib/flatpak/...`.
    pub fn supports_kms(&self) -> bool {
        match self {
            Self::Native(_) => true,
            Self::Flatpak => Path::new(SYSTEM_FLATPAK_KMS_PROXY).exists(),
        }
    }
    /// The recorder on this system: on `PATH` first, then the Flatpak (user
    /// or system install). `None` on other systems. Blocking.
    pub fn detect() -> Option<Self> {
        if !cfg!(target_os = "linux") {
            return None;
        }
        let cwd = std::env::current_dir().unwrap_or_default();
        let native = which::which_in(PROGRAM, std::env::var_os("PATH"), &cwd)
            .ok()
            .filter(|p| !p.to_string_lossy().contains("/flatpak/exports/bin/"));
        if let Some(program) = native {
            return Some(Self::Native(program));
        }
        let home = dirs::home_dir().unwrap_or_default();
        [
            home.join(".local/share/flatpak/app"),
            PathBuf::from("/var/lib/flatpak/app"),
        ]
        .iter()
        .any(|root| root.join(FLATPAK_ID).join("current").exists())
        .then_some(Self::Flatpak)
    }

    /// The command that runs the recorder with `args`, letting a Flatpak
    /// write to `dir`.
    pub fn command(&self, args: Vec<String>, dir: &Path) -> CommandSpec {
        match self {
            Self::Native(program) => CommandSpec::new(program).args(args),
            Self::Flatpak => irori_core::host::command(
                CommandSpec::new("flatpak")
                    .arg("run")
                    .arg(format!("--filesystem={}", dir.display()))
                    .arg(format!("--command={PROGRAM}"))
                    .arg(FLATPAK_ID)
                    .args(args),
            ),
        }
    }

    /// The command that asks the recorder about this system (`--info`).
    fn info_command(&self) -> CommandSpec {
        match self {
            Self::Native(program) => CommandSpec::new(program).arg("--info"),
            Self::Flatpak => irori_core::host::command(
                CommandSpec::new("flatpak")
                    .arg("run")
                    .arg(format!("--command={PROGRAM}"))
                    .arg(FLATPAK_ID)
                    .arg("--info"),
            ),
        }
    }
}

/// What the recorder says about itself and this system.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecorderInfo {
    pub version: Option<String>,
    /// Video codecs the GPU encodes (`h264`, `hevc`, `av1`…).
    pub codecs: Vec<String>,
    /// Monitors it can record, by connector name, with their size.
    pub monitors: Vec<(String, String)>,
    /// Whether it can record one program's sound (PipeWire).
    pub app_audio: Option<bool>,
}

impl RecorderInfo {
    /// Whether the recorder reported at least one hardware HDR codec.
    pub fn supports_hdr(&self) -> bool {
        self.codecs
            .iter()
            .any(|c| c == "hevc_hdr" || c == "av1_hdr")
    }

    /// Whether HDR encoding is supported for the chosen `codec` setting.
    pub fn supports_hdr_for(&self, codec: &str) -> bool {
        match codec {
            "h264" => false,
            "av1" => self.codecs.iter().any(|c| c == "av1_hdr"),
            "hevc" => self.codecs.iter().any(|c| c == "hevc_hdr"),
            _ => self.supports_hdr(),
        }
    }
}

/// Read `gpu-screen-recorder --info`: `section=<name>` lines, then a value
/// per line, `key|value` where it has one. Unknown sections and lines are
/// skipped, so a newer recorder's additions don't break it.
pub fn parse_info(text: &str) -> RecorderInfo {
    let mut info = RecorderInfo::default();
    let mut section = "";
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if let Some(name) = line.strip_prefix("section=") {
            section = name;
            continue;
        }
        let (key, value) = line.split_once('|').unwrap_or((line, ""));
        match (section, key) {
            ("system_info", "gsr_version") => info.version = Some(value.to_string()),
            ("system_info", "supports_app_audio") => info.app_audio = Some(value == "yes"),
            ("video_codecs", codec) if !codec.ends_with("_software") => {
                info.codecs.push(codec.to_string())
            }
            // Monitors carry their size; the other capture options
            // (`window`, `portal`, `focused`, `region`) don't.
            ("capture_options", name) if !value.is_empty() => {
                info.monitors.push((name.to_string(), value.to_string()))
            }
            _ => {}
        }
    }
    info
}

/// The bitrate, in kbit/s, of a quality preset. A constant bitrate keeps the
/// buffer's memory the same whatever is on screen, as the recorder advises
/// for replays.
pub fn bitrate_kbps(quality: &str) -> u32 {
    match quality {
        "medium" => 10_000,
        "high" => 20_000,
        "ultra" => 60_000,
        _ => 35_000,
    }
}

/// About how much memory the buffer holds, in MiB.
pub fn buffer_mib(settings: &ReplaySettings) -> u64 {
    // Audio adds 128 kbit/s at most; the encoded video dominates.
    let kbps = u64::from(bitrate_kbps(&settings.quality)) + 128;
    kbps * 1000 / 8 * u64::from(settings.seconds.max(1)) / (1024 * 1024)
}

/// Whether `name` reads like a monitor's connector (`DP-1`, `HDMI-A-1`,
/// `eDP-1`), so a setting can't pass the recorder another option.
fn is_connector(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// A `WxH` size of plain numbers, as `-s` takes it.
fn size(text: &str) -> Option<String> {
    let (w, h) = text.trim().split_once('x')?;
    let (w, h) = (w.parse::<u32>().ok()?, h.parse::<u32>().ok()?);
    (w >= 320 && h >= 240).then(|| format!("{w}x{h}"))
}

/// Adjust capture settings when the detected recorder cannot run KMS capture
/// (e.g. a `--user` Flatpak install without system `kms-server-proxy`), falling
/// back to XDG Desktop Portal capture instead of failing in a restart loop.
fn effective_settings_for_capture(
    settings: &ReplaySettings,
    supports_kms: bool,
) -> std::borrow::Cow<'_, ReplaySettings> {
    if !supports_kms && settings.capture != "portal" {
        let mut adjusted = settings.clone();
        adjusted.capture = "portal".into();
        std::borrow::Cow::Owned(adjusted)
    } else {
        std::borrow::Cow::Borrowed(settings)
    }
}

/// Fatal recorder startup errors that will fail identically on every retry
/// (e.g. missing host `kms-server-proxy` for KMS capture).
fn is_fatal_start_error(reason: &str) -> bool {
    reason.contains("kms server died or never started") || reason.contains("kms-server-proxy")
}

/// The recorder's arguments for a replay buffer writing into `dir`. `app`
/// is the game's program name, whose sound "game" audio records.
pub fn args(settings: &ReplaySettings, dir: &Path, app: Option<&str>) -> Vec<String> {
    let monitor = settings.monitor.trim();
    let capture = if settings.capture == "portal" {
        "portal"
    } else if is_connector(monitor) {
        monitor
    } else {
        "screen"
    };
    let mut args: Vec<String> = vec![
        "-w".into(),
        capture.into(),
        "-c".into(),
        CONTAINER.into(),
        "-f".into(),
        settings.fps.clamp(10, 240).to_string(),
        "-r".into(),
        settings.seconds.clamp(5, 1800).to_string(),
        "-bm".into(),
        "cbr".into(),
        "-q".into(),
        bitrate_kbps(&settings.quality).to_string(),
        "-v".into(),
        "no".into(),
    ];
    if capture == "portal" {
        // Ask what to record once, not at every game.
        args.extend(["-restore-portal-session".into(), "yes".into()]);
    }
    if settings.storage == "disk" {
        args.extend(["-replay-storage".into(), "disk".into()]);
    }
    if !settings.cursor {
        args.extend(["-cursor".into(), "no".into()]);
    }
    if settings.hdr && settings.codec != "h264" {
        let hdr_codec = if settings.codec == "av1" {
            "av1_hdr"
        } else {
            "hevc_hdr"
        };
        args.extend(["-k".into(), hdr_codec.into()]);
    } else if let codec @ ("h264" | "hevc" | "av1") = settings.codec.as_str() {
        args.extend(["-k".into(), codec.into()]);
    }
    if let Some(size) = size(&settings.resolution) {
        args.extend(["-s".into(), size]);
    }
    match (
        settings.audio.as_str(),
        app.filter(|a| !a.trim().is_empty()),
    ) {
        ("none", _) => {}
        ("desktop_and_mic", _) => args.extend(["-a".into(), "default_output|default_input".into()]),
        // PipeWire names a program's stream after it; Wine's after the
        // `.exe`, as the recorder matches without letter case.
        ("game", Some(app)) => args.extend(["-a".into(), format!("app:{}", app.trim())]),
        _ => args.extend(["-a".into(), "default_output".into()]),
    }
    args.extend(["-o".into(), dir.to_string_lossy().into_owned()]);
    args
}

/// Where clips go: the chosen folder, else `Videos/Irori`.
pub fn clips_root(settings: &ReplaySettings) -> PathBuf {
    let chosen = settings.folder.trim();
    if !chosen.is_empty() {
        return irori_core::paths::expand_home(chosen);
    }
    let home = dirs::home_dir().unwrap_or_else(std::env::temp_dir);
    dirs::video_dir()
        .unwrap_or_else(|| home.join("Videos"))
        .join("Irori")
}

/// The folder of one game's clips.
pub fn game_folder(root: &Path, title: &str) -> PathBuf {
    root.join(irori_core::paths::sanitize(title.trim()))
}

/// The file name of a clip of `title` saved at local time `at`, which the
/// album reads the time back from.
pub fn clip_name(title: &str, at: NaiveDateTime, ext: &str) -> String {
    let title = irori_core::paths::sanitize(title.trim());
    format!("{title} {}.{ext}", at.format("%Y-%m-%d %H-%M-%S"))
}

/// `name` in `dir`, numbered when a file of that name is already there.
#[expect(clippy::expect_used, reason = "some number is free")]
pub(crate) fn free_path(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let (stem, ext) = name.rsplit_once('.').unwrap_or((name, ""));
    (2..)
        .map(|n| dir.join(format!("{stem} ({n}).{ext}")))
        .find(|p| !p.exists())
        .expect("some number is free")
}

/// What the recorder printed on its standard output.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Output {
    Saved(PathBuf),
    SaveFailed,
    Other,
}

fn parse_output(line: &str) -> Output {
    let line = line.trim();
    if line.starts_with("gsr error:") && line.contains("replay") {
        Output::SaveFailed
    } else if line.starts_with('/') && line.ends_with(&format!(".{CONTAINER}")) {
        Output::Saved(PathBuf::from(line))
    } else {
        Output::Other
    }
}

/// The replay buffer of the session it records.
struct Active {
    id: GameId,
    title: String,
    dir: PathBuf,
    seconds: u32,
    /// What it records, for its status.
    settings: ReplaySettings,
    cancel: CancellationToken,
    /// The user asked it to stop (the session ended): an exit is no failure.
    stopping: Arc<std::sync::atomic::AtomicBool>,
    task: tokio::task::JoinHandle<()>,
}

/// The replay buffer's state, owned by the backend.
#[derive(Default)]
pub(crate) struct ReplayState {
    active: Mutex<Option<Active>>,
    pub(crate) shortcut: shortcut::Shortcut,
}

/// A replay buffer that is recording.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplayInfo {
    pub game: GameId,
    pub title: String,
    pub seconds: u32,
    /// The settings it records with.
    pub settings: ReplaySettings,
}

/// A clip linked in a journal note: `entry` (the day's whole-day note, or a
/// new one) with `clip` among its pictures, or `None` when it is there
/// already or the note links all it can.
pub fn note_with_clip(
    mut entry: crate::journal::JournalEntry,
    clip: &str,
) -> Option<crate::journal::JournalEntry> {
    if entry.pictures().any(|p| p == clip)
        || entry.screenshots.len() >= crate::journal::MAX_LINKED_SCREENSHOTS
    {
        return None;
    }
    entry.screenshots.push(clip.to_string());
    Some(entry)
}

impl Backend {
    /// The replay buffer recording now, if any.
    pub fn replay(&self) -> Option<ReplayInfo> {
        self.replay.active.lock().as_ref().map(|a| ReplayInfo {
            game: a.id.clone(),
            title: a.title.clone(),
            seconds: a.seconds,
            settings: a.settings.clone(),
        })
    }

    /// The recorder on this system and what it can do, or `None` when there
    /// is none. Runs it once (`--info`), so the settings ask only when shown.
    pub async fn replay_recorder_info(&self) -> Option<(Recorder, RecorderInfo)> {
        let recorder = self.spawn_blocking(Recorder::detect).await.ok().flatten()?;
        let spec = recorder.info_command();
        let info =
            match tokio::time::timeout(INFO_TIMEOUT, irori_core::process::output(&spec)).await {
                Ok(Ok(text)) => parse_info(&text),
                Ok(Err(e)) => {
                    tracing::debug!("gpu-screen-recorder --info: {e:#}");
                    RecorderInfo::default()
                }
                Err(_) => RecorderInfo::default(),
            };
        Some((recorder, info))
    }

    /// Start a replay buffer for a session of `title`, when the game's
    /// settings turn it on and nothing records yet. Problems are told as a
    /// notice; the game plays regardless. Looking for the recorder takes a
    /// lookup on `PATH` and two `stat`s, so the buffer is known to record
    /// (or not) when this returns.
    pub(crate) fn start_replay(
        &self,
        id: &GameId,
        title: &str,
        settings: &ReplaySettings,
        app: Option<String>,
    ) {
        if !settings.enabled || !cfg!(target_os = "linux") || self.replay.active.lock().is_some() {
            return;
        }
        let b = self.clone();
        self.spawn(async move { b.listen_for_clip_shortcut().await });
        let not_recording = |message: Notice| message.game(id.clone());
        let Some(recorder) = Recorder::detect() else {
            self.bus.notice(not_recording(
                Notice::new(NoticeLevel::Warning, "The replay buffer isn't recording").keys(
                    "shell.notice.replay_not_recording",
                    Some("shell.notice.replay_missing"),
                    &[],
                ),
            ));
            return;
        };
        if let Err(e) = self.run_replay(recorder, id, title, settings, app.as_deref()) {
            tracing::warn!("replay buffer for {id}: {e:#}");
            self.bus.notice(not_recording(
                Notice::new(NoticeLevel::Warning, "The replay buffer isn't recording")
                    .message(format!("{e:#}"))
                    .keys("shell.notice.replay_not_recording", None, &[]),
            ));
        }
    }

    fn run_replay(
        &self,
        recorder: Recorder,
        id: &GameId,
        title: &str,
        settings: &ReplaySettings,
        app: Option<&str>,
    ) -> Result<()> {
        let dir = game_folder(&clips_root(settings), title);
        std::fs::create_dir_all(&dir)
            .with_context(|| format!("Could not create {}", dir.display()))?;
        let supports_kms = recorder.supports_kms();
        if !supports_kms && settings.capture != "portal" {
            tracing::info!(
                "replay buffer of {id}: user-scope Flatpak lacks system kms-server-proxy; falling back to portal capture"
            );
        }
        let effective = effective_settings_for_capture(settings, supports_kms);
        let spec = recorder.command(args(&effective, &dir, app), &dir);
        let cancel = CancellationToken::new();
        let stopping = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (journal, restart) = (settings.journal, settings.restart);
        let on_line = {
            let (b, game, name) = (self.clone(), id.clone(), title.to_owned());
            Arc::new(move |stream: Stream, line: &str| {
                if stream != Stream::Stdout {
                    return;
                }
                match parse_output(line) {
                    Output::Saved(path) => b.clip_saved(&game, &name, path, journal),
                    Output::SaveFailed => b.bus.notice(
                        Notice::new(NoticeLevel::Error, "The clip wasn't saved")
                            .keys("shell.notice.clip_failed", None, &[])
                            .game(game.clone()),
                    ),
                    Output::Other => {}
                }
            })
        };
        // Held until the buffer is registered, so a recorder that fails at
        // once finds it to clear.
        let mut active = self.replay.active.lock();
        let task = {
            let (b, id, cancel, stopping) =
                (self.clone(), id.clone(), cancel.clone(), stopping.clone());
            self.spawn_erased(Box::pin(async move {
                let mut attempt = 0;
                let reason = loop {
                    let on_line = on_line.clone();
                    let options = RunOptions::default()
                        .on_line(move |stream, line| on_line(stream, line))
                        .cancel(cancel.clone());
                    let started = std::time::Instant::now();
                    let result = irori_core::process::run(&spec, options).await;
                    let stopped = stopping.load(std::sync::atomic::Ordering::Relaxed);
                    let reason = match result {
                        Ok(r) if stopped || r.success() || cancel.is_cancelled() => None,
                        Ok(r) => Some(r.error_summary()),
                        Err(e) => Some(format!("{e:#}")),
                    };
                    let Some(reason) = reason else { break None };
                    if started.elapsed() >= RAN_WELL {
                        attempt = 0;
                    }
                    if is_fatal_start_error(&reason) {
                        break Some(reason);
                    }
                    let Some(delay) = restart.then(|| restart_delay(attempt)).flatten() else {
                        break Some(reason);
                    };
                    attempt += 1;
                    tracing::warn!(
                        "the replay buffer of {id} stopped ({reason}); starting it again in {}s",
                        delay.as_secs()
                    );
                    tokio::select! {
                        () = tokio::time::sleep(delay) => {}
                        () = cancel.cancelled() => break None,
                    }
                    if stopping.load(std::sync::atomic::Ordering::Relaxed) {
                        break None;
                    }
                };
                {
                    let mut active = b.replay.active.lock();
                    if active.as_ref().is_some_and(|a| a.id == id) {
                        *active = None;
                    }
                }
                let Some(reason) = reason else { return };
                tracing::warn!("the replay buffer of {id} stopped: {reason}");
                b.bus.notice(
                    Notice::new(NoticeLevel::Warning, "The replay buffer stopped")
                        .message(reason)
                        .keys("shell.notice.replay_stopped", None, &[])
                        .game(id),
                );
            }))
        };
        tracing::info!("replay buffer of {id} records into {}", dir.display());
        *active = Some(Active {
            id: id.clone(),
            title: title.to_owned(),
            dir,
            seconds: settings.seconds,
            settings: settings.clone(),
            cancel,
            stopping,
            task,
        });
        Ok(())
    }

    /// Stop the replay buffer of `id`'s session without saving.
    pub(crate) async fn stop_replay(&self, id: &GameId) {
        let active = {
            let mut active = self.replay.active.lock();
            match active.as_ref() {
                Some(a) if a.id == *id => active.take(),
                _ => None,
            }
        };
        let Some(active) = active else { return };
        active
            .stopping
            .store(true, std::sync::atomic::Ordering::Relaxed);
        // SIGINT stops a replay buffer without saving it.
        let dir = active.dir.clone();
        let _ = self
            .spawn_blocking(move || signal_recorder(&dir, sysinfo::Signal::Interrupt))
            .await;
        let mut task = active.task;
        if tokio::time::timeout(STOP_GRACE, &mut task).await.is_err() {
            active.cancel.cancel();
            let _ = task.await;
        }
    }

    /// Save the replay buffer as a clip. The result arrives as a notice:
    /// the clip, or why there is none.
    pub fn save_clip(&self) {
        let b = self.clone();
        self.spawn(async move {
            let Some(dir) = b.replay.active.lock().as_ref().map(|a| a.dir.clone()) else {
                b.bus.notice(
                    Notice::new(NoticeLevel::Info, "The replay buffer isn't recording").keys(
                        "shell.notice.replay_not_recording",
                        Some("shell.notice.replay_turn_on"),
                        &[],
                    ),
                );
                return;
            };
            let sent = b
                .spawn_blocking(move || signal_recorder(&dir, sysinfo::Signal::User1))
                .await
                .unwrap_or(false);
            if !sent {
                b.bus.notice(
                    Notice::new(NoticeLevel::Error, "The clip wasn't saved").keys(
                        "shell.notice.clip_failed",
                        None,
                        &[],
                    ),
                );
            }
        });
    }

    /// Give the clip the recorder wrote its final name, link it in today's
    /// journal note of the game when `journal`, and say so.
    fn clip_saved(&self, id: &GameId, title: &str, path: PathBuf, journal: bool) {
        let at = chrono::Local::now().naive_local();
        let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let target = free_path(&dir, &clip_name(title, at, CONTAINER));
        let path = match std::fs::rename(&path, &target) {
            Ok(()) => target,
            Err(e) => {
                tracing::warn!("renaming the clip {}: {e}", path.display());
                path
            }
        };
        tracing::info!("clip of {id} saved to {}", path.display());
        let shown = path.display().to_string();
        if journal {
            let day = at.date();
            let note =
                crate::journal::day_note(self.userdata.snapshot().journal_day(&id.key(), day));
            if let Some(note) = note_with_clip(note, &shown) {
                self.userdata.set_journal_entry(id, day, note);
            }
        }
        self.bus.notice(
            Notice::new(NoticeLevel::Success, format!("Clip of {title} saved"))
                .message(shown)
                .keys("shell.notice.clip_saved", None, &[("title", title)])
                .game(id.clone()),
        );
    }
}

/// Send `signal` to the recorder writing into `dir`. Returns whether one was
/// found. Blocking.
fn signal_recorder(dir: &Path, signal: sysinfo::Signal) -> bool {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    let Ok(mut sys) =
        System::new().inspect_err(|e| tracing::warn!("listing processes to signal recorder: {e}"))
    else {
        return false;
    };
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_cmd(UpdateKind::Always),
    );
    let dir = dir.as_os_str();
    let mut found = false;
    for process in sys.processes().values() {
        if is_recorder_for(process.cmd(), dir) {
            found |= process.kill_with(signal).unwrap_or(false);
        }
    }
    found
}

/// Whether a command line is the recorder's own (not `flatpak run` or
/// `bwrap`, whose arguments hold the same words) writing into `dir`.
fn is_recorder_for(cmd: &[std::ffi::OsString], dir: &std::ffi::OsStr) -> bool {
    let program = cmd
        .first()
        .and_then(|p| Path::new(p).file_name())
        .is_some_and(|name| name == PROGRAM);
    program && cmd.windows(2).any(|w| w[0] == "-o" && w[1] == dir)
}

#[cfg(test)]
mod tests;
