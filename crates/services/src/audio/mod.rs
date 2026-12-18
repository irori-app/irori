//! The system's volume and a running game's own, for the in-game overlay.
//!
//! - **Linux** (`linux.rs`): PulseAudio's `pactl`, which PipeWire's
//!   `pipewire-pulse` answers too, so one client covers every desktop. The
//!   system volume is the default output's. A game's volume is that of its
//!   streams ("sink inputs"): a stream belongs to the game when the process
//!   that opened it is in the game's process group or descends from the
//!   process Irori started, which is how Wine's and Proton's helper
//!   processes are found. Every command runs with `LC_ALL=C`, because
//!   `pactl` translates its output.
//! - **Windows** (`windows.rs`): Core Audio. The system volume is the
//!   default output's endpoint volume; a game's is that of its audio
//!   sessions on every active output, a session belonging to the game when
//!   its process is the one Irori started or descends from it, started
//!   since the session began (`session_pids`: Windows reuses process ids
//!   and has no process groups).
//! - **macOS** (`macos.rs`): the system volume only, the default output's,
//!   through `osascript` (`get volume settings`). macOS has no per-program
//!   volume, so the game's can't be changed there ([`PER_GAME`]).
//!
//! The overlay, and Big Picture outside a game ([`Backend::set_system_audio_output`]),
//! also switch the sound output ([`Backend::audio_outputs`], [`Backend::set_audio_output`]):
//! `pactl set-default-sink` on Linux, moving the game's streams along (PipeWire leaves a stream
//! on the output it started on when that was chosen for it); Core Audio's default output device
//! on macOS; and on Windows the policy configuration COM object Windows' own sound settings use
//! (`IPolicyConfig`, which Microsoft doesn't document but every output switcher relies on), for every role.
//!
//! The default microphone is read, muted and switched the same ways ([`GameAudio::microphone`],
//! [`Backend::audio_inputs`], [`Backend::set_audio_input`]): `pactl`'s default source (monitors of
//! the outputs left out) on Linux, Core Audio's default input device on macOS (its level through
//! `osascript`), and the default capture endpoint on Windows.

use std::collections::{HashMap, HashSet};

use anyhow::Result;
use irori_core::GameId;
use serde_json::Value;

use crate::Backend;
use crate::follow::Proc;

pub mod sfx;

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod platform;
#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod platform;
#[cfg(windows)]
#[path = "windows.rs"]
mod platform;
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod platform {
    use super::*;

    pub(super) async fn audio(_game: Option<GameProcess>) -> Result<GameAudio> {
        anyhow::bail!("Volume control isn't available on this system")
    }

    pub(super) async fn change(
        _game: Option<GameProcess>,
        _target: VolumeTarget,
        _change: Change,
    ) -> Result<()> {
        anyhow::bail!("Volume control isn't available on this system")
    }

    pub(super) async fn outputs() -> Result<Vec<AudioOutput>> {
        anyhow::bail!("Sound outputs can't be switched on this system")
    }

    pub(super) async fn set_output(_game: Option<GameProcess>, _id: String) -> Result<()> {
        anyhow::bail!("Sound outputs can't be switched on this system")
    }

    pub(super) async fn inputs() -> Result<Vec<AudioOutput>> {
        anyhow::bail!("Microphones can't be switched on this system")
    }

    pub(super) async fn set_input(_id: String) -> Result<()> {
        anyhow::bail!("Microphones can't be switched on this system")
    }
}

/// A name `pactl` gives, unless it is empty or PipeWire's "(null)".
fn shown_name(v: Option<&Value>) -> Option<&str> {
    v.and_then(Value::as_str)
        .map(str::trim)
        .filter(|d| !d.is_empty() && *d != "(null)")
}

/// The outputs in `pactl list sinks short`, for `pactl` without JSON: their
/// names only.
pub fn parse_sinks_short(text: &str, default: &str) -> Vec<AudioOutput> {
    text.lines()
        .filter_map(|line| line.split('\t').nth(1))
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(|name| AudioOutput {
            id: name.to_owned(),
            name: name.to_owned(),
            current: name == default.trim(),
        })
        .collect()
}

/// A sound output the overlay can switch to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioOutput {
    /// The system's id for it (a PulseAudio sink name, a Core Audio device
    /// UID, a Windows endpoint id).
    pub id: String,
    /// The name to show.
    pub name: String,
    /// Sound goes here now.
    pub current: bool,
}

/// The outputs in `pactl -f json list sinks`, `default` (`pactl
/// get-default-sink`) marked current. `None` when the text isn't that JSON.
pub fn parse_sinks_json(text: &str, default: &str) -> Option<Vec<AudioOutput>> {
    let sinks: Vec<Value> = irori_core::json_store::from_str(text).ok()?;
    Some(devices_of(&sinks, default))
}

/// The microphones in `pactl -f json list sources`, `default` (`pactl
/// get-default-source`) marked current: every source but the monitors,
/// which record what an output plays rather than a microphone. `None` when
/// the text isn't that JSON.
pub fn parse_sources_json(text: &str, default: &str) -> Option<Vec<AudioOutput>> {
    let sources: Vec<Value> = irori_core::json_store::from_str(text).ok()?;
    let microphones: Vec<Value> = sources.into_iter().filter(|s| !is_monitor(s)).collect();
    Some(devices_of(&microphones, default))
}

/// Whether a source of `pactl -f json list sources` is an output's monitor.
fn is_monitor(source: &Value) -> bool {
    let of_sink = source
        .get("monitor_of_sink")
        .and_then(Value::as_str)
        .is_some_and(|sink| !sink.is_empty() && sink != "n/a");
    let class = source
        .get("properties")
        .and_then(|p| p.get("device.class"))
        .and_then(Value::as_str);
    let name = source.get("name").and_then(Value::as_str).unwrap_or("");
    of_sink || class == Some("monitor") || name.ends_with(".monitor")
}

/// The microphones in `pactl list sources short`: their names, monitors
/// left out.
pub fn parse_sources_short(text: &str, default: &str) -> Vec<AudioOutput> {
    parse_sinks_short(text, default)
        .into_iter()
        .filter(|source| !source.id.ends_with(".monitor"))
        .collect()
}

/// Sinks or sources as `pactl -f json` lists them, `default` marked.
fn devices_of(list: &[Value], default: &str) -> Vec<AudioOutput> {
    list.iter()
        .filter_map(|sink| {
            let id = sink.get("name")?.as_str()?.to_owned();
            // PipeWire writes "(null)" for outputs without a description
            // (an AirPlay output, for one); their nickname says more than
            // the sink's name.
            let properties = sink.get("properties");
            let name = shown_name(sink.get("description"))
                .or_else(|| shown_name(properties.and_then(|p| p.get("node.nick"))))
                .unwrap_or(&id)
                .to_owned();
            Some(AudioOutput {
                current: id == default.trim(),
                id,
                name,
            })
        })
        .collect()
}

/// Whether the sound output can be switched on this system.
pub const SWITCHES_OUTPUT: bool = cfg!(any(target_os = "linux", target_os = "macos", windows));

/// Whether a game's own volume can be changed on this system (macOS has no
/// per-program volume).
pub const PER_GAME: bool = !cfg!(target_os = "macos");

/// The process Irori started for a running game, as the platforms look for
/// its sound.
#[derive(Debug, Clone)]
pub(crate) struct GameProcess {
    // macOS has no per-program volume, so it reads no field.
    #[cfg_attr(
        target_os = "macos",
        allow(dead_code, reason = "used only under the complementary cfg target")
    )]
    pub pid: u32,
    /// Additional live PIDs discovered by external watchers (`SteamGameWatch`,
    /// `FolderWatch`, launcher handoffs).
    pub extra_pids: Vec<u32>,
    /// Unix time a second before the session started: a process started
    /// earlier is another program that reused one of the game's ids.
    // Only Windows needs it; Linux has the process group.
    #[cfg_attr(not(windows), allow(dead_code, reason = "used only on Windows"))]
    pub since: u64,
    /// What the started program left running when it handed over and
    /// exited, which keeps track of steps that exited since.
    #[cfg(windows)]
    pub handoff: Option<std::sync::Arc<crate::follow::Handoff>>,
}

/// How far one press of the volume controls moves a volume, in percent.
pub const VOLUME_STEP: i32 = 5;
/// The loudest Irori sets a volume to: past 100% PulseAudio amplifies.
pub const MAX_VOLUME: u32 = 100;

/// A volume and whether it is muted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Volume {
    /// The average of the channels, in percent.
    pub percent: u32,
    pub muted: bool,
}

/// What the overlay shows of the sound.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GameAudio {
    /// The default output; `None` when it couldn't be read.
    pub system: Option<Volume>,
    /// The game's streams together (the loudest of them, and muted when all
    /// of them are); `None` while the game plays no sound.
    pub game: Option<Volume>,
    /// The default microphone's input level; `None` without one, or when it
    /// couldn't be read.
    pub microphone: Option<Volume>,
}

/// Whose volume to change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VolumeTarget {
    System,
    Game,
    /// The default microphone: muting it, or its input level.
    Microphone,
}

/// One playing stream, as `pactl` lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SinkInput {
    pub index: u32,
    /// PipeWire/PulseAudio client index (`Client: N`) used to backfill PIDs
    /// when native PipeWire streams omit `application.process.id` on the sink input.
    pub client: Option<u32>,
    /// The process ids the stream names: the client's own, then the one the
    /// server saw (they differ inside a PID namespace).
    pub pids: Vec<u32>,
    pub volume: Volume,
}

fn parse_u32_value(v: Option<&Value>) -> Option<u32> {
    match v? {
        Value::String(s) => s.trim().parse().ok(),
        Value::Number(n) => n.as_u64().and_then(|n| u32::try_from(n).ok()),
        _ => None,
    }
}

/// The streams in `pactl -f json list sink-inputs`; `None` when the text is
/// not that JSON (older `pactl` versions write broken JSON for some
/// streams, and then the text form is read instead).
pub fn parse_sink_inputs_json(text: &str) -> Option<Vec<SinkInput>> {
    let list: Vec<Value> = irori_core::json_store::from_str(text).ok()?;
    Some(
        list.iter()
            .filter_map(|s| {
                let index = parse_u32_value(s.get("index"))?;
                let client = parse_u32_value(s.get("client"));
                let channels: Vec<u32> = s
                    .get("volume")
                    .and_then(Value::as_object)
                    .map(|v| {
                        v.values()
                            .filter_map(|c| c.get("value_percent")?.as_str())
                            .filter_map(parse_percent)
                            .collect()
                    })
                    .unwrap_or_default();
                let props = s.get("properties");
                let prop = |key: &str| parse_u32_value(props.and_then(|p| p.get(key)));
                Some(SinkInput {
                    index,
                    client,
                    pids: pids_of(prop("application.process.id"), prop("pipewire.sec.pid")),
                    volume: Volume {
                        percent: average(&channels)?,
                        muted: s.get("mute").and_then(Value::as_bool).unwrap_or(false),
                    },
                })
            })
            .collect(),
    )
}

/// Client index -> process IDs from `pactl -f json list clients`.
pub fn parse_clients_json(text: &str) -> Option<HashMap<u32, Vec<u32>>> {
    let list: Vec<Value> = irori_core::json_store::from_str(text).ok()?;
    let mut out = HashMap::new();
    for c in &list {
        let Some(index) = parse_u32_value(c.get("index")) else {
            continue;
        };
        let props = c.get("properties");
        let prop = |key: &str| parse_u32_value(props.and_then(|p| p.get(key)));
        let pids = pids_of(prop("application.process.id"), prop("pipewire.sec.pid"));
        if !pids.is_empty() {
            out.insert(index, pids);
        }
    }
    Some(out)
}

/// Client index -> process IDs from `pactl list clients` (text fallback).
pub fn parse_clients_text(text: &str) -> HashMap<u32, Vec<u32>> {
    let mut out = HashMap::new();
    let mut cur: Option<(u32, Option<u32>, Option<u32>)> = None;
    let flush = |out: &mut HashMap<u32, Vec<u32>>,
                 item: Option<(u32, Option<u32>, Option<u32>)>| {
        if let Some((idx, pid, sec_pid)) = item {
            let pids = pids_of(pid, sec_pid);
            if !pids.is_empty() {
                out.insert(idx, pids);
            }
        }
    };
    for line in text.lines().map(str::trim) {
        if let Some(rest) = line.strip_prefix("Client #") {
            flush(&mut out, cur.take());
            cur = rest.trim().parse().ok().map(|i| (i, None, None));
        } else if let Some((_, pid, sec_pid)) = cur.as_mut()
            && let Some((key, value)) = line.split_once(" = ")
        {
            let value = value.trim().trim_matches('"');
            match key.trim() {
                "application.process.id" => *pid = value.parse().ok(),
                "pipewire.sec.pid" => *sec_pid = value.parse().ok(),
                _ => {}
            }
        }
    }
    flush(&mut out, cur);
    out
}

/// Fill missing stream PIDs from `pactl list clients` (native PipeWire clients
/// such as Proton/Wine expose `application.process.id` on the client, not the sink input).
pub fn attach_client_pids(inputs: &mut [SinkInput], clients: &HashMap<u32, Vec<u32>>) {
    for input in inputs {
        if let Some(cid) = input.client
            && let Some(cpids) = clients.get(&cid)
        {
            for &pid in cpids {
                if !input.pids.contains(&pid) {
                    input.pids.push(pid);
                }
            }
        }
    }
}

/// The streams in `pactl list sink-inputs`, written with `LC_ALL=C`.
pub fn parse_sink_inputs_text(text: &str) -> Vec<SinkInput> {
    let mut out = Vec::new();
    let mut block: Option<(u32, Vec<&str>)> = None;
    for line in text.lines().map(str::trim) {
        if let Some(rest) = line.strip_prefix("Sink Input #") {
            out.extend(block.take().and_then(text_block));
            block = rest.trim().parse().ok().map(|i| (i, Vec::new()));
        } else if let Some((_, lines)) = block.as_mut() {
            lines.push(line);
        }
    }
    out.extend(block.and_then(text_block));
    out
}

/// One `Sink Input #N` block of the text form, its lines trimmed.
fn text_block((index, lines): (u32, Vec<&str>)) -> Option<SinkInput> {
    let mut client = None;
    let mut volume = None;
    let mut muted = false;
    let mut pid = None;
    let mut sec_pid = None;
    for line in lines {
        if let Some(rest) = line.strip_prefix("Client:") {
            client = rest.trim().parse().ok();
        } else if let Some(rest) = line.strip_prefix("Volume:") {
            volume = parse_volume_line(rest);
        } else if let Some(rest) = line.strip_prefix("Mute:") {
            muted = rest.trim() == "yes";
        } else if let Some((key, value)) = line.split_once(" = ") {
            let value = value.trim().trim_matches('"');
            match key.trim() {
                "application.process.id" => pid = value.parse().ok(),
                "pipewire.sec.pid" => sec_pid = value.parse().ok(),
                _ => {}
            }
        }
    }
    Some(SinkInput {
        index,
        client,
        pids: pids_of(pid, sec_pid),
        volume: Volume {
            percent: volume?,
            muted,
        },
    })
}

fn pids_of(first: Option<u32>, second: Option<u32>) -> Vec<u32> {
    let mut pids: Vec<u32> = first.into_iter().collect();
    if let Some(pid) = second.filter(|p| !pids.contains(p)) {
        pids.push(pid);
    }
    pids
}

/// The volume in `pactl get-sink-volume` (`Volume: front-left: 26214 /  40% /
/// -23.88 dB,   front-right: …`): the average of the channels.
pub fn parse_sink_volume(text: &str) -> Option<u32> {
    text.lines()
        .find_map(|line| line.trim().strip_prefix("Volume:"))
        .and_then(parse_volume_line)
}

/// Whether `pactl get-sink-mute` (`Mute: yes`) says muted.
pub fn parse_mute(text: &str) -> Option<bool> {
    let value = text
        .lines()
        .find_map(|line| line.trim().strip_prefix("Mute:"))?;
    match value.trim() {
        "yes" => Some(true),
        "no" => Some(false),
        _ => None,
    }
}

/// The average of the `NN%` channel volumes on one `Volume:` line.
fn parse_volume_line(rest: &str) -> Option<u32> {
    let channels: Vec<u32> = rest
        .split('/')
        .map(str::trim)
        .filter(|part| part.ends_with('%'))
        .filter_map(parse_percent)
        .collect();
    average(&channels)
}

fn parse_percent(text: &str) -> Option<u32> {
    text.trim().strip_suffix('%')?.trim().parse().ok()
}

fn average(channels: &[u32]) -> Option<u32> {
    if channels.is_empty() {
        return None;
    }
    let sum: u64 = channels.iter().map(|&c| u64::from(c)).sum();
    u32::try_from((sum + channels.len() as u64 / 2) / channels.len() as u64).ok()
}

/// The parent and process group in a `/proc/<pid>/stat` line. The command
/// name is in parentheses and may hold spaces and parentheses itself, so
/// the fields are read after the last `)`.
pub fn parse_stat(text: &str) -> Option<(u32, u32)> {
    let rest = &text[text.rfind(')')? + 1..];
    let mut fields = rest.split_whitespace();
    let _state = fields.next()?;
    let ppid = fields.next()?.parse().ok()?;
    let pgrp = fields.next()?.parse().ok()?;
    Some((ppid, pgrp))
}

/// Whether `pid` belongs to the game Irori started as `game`: it is in the
/// game's process group or descends from it. `procs` maps every process to
/// its parent and process group.
pub fn belongs_to(pid: u32, game: u32, procs: &HashMap<u32, (u32, u32)>) -> bool {
    let mut current = pid;
    // A loop in a stale table can't hang this: the depth is bounded.
    for _ in 0..64 {
        if current == game {
            return true;
        }
        let Some(&(ppid, pgrp)) = procs.get(&current) else {
            return false;
        };
        if pgrp == game {
            return true;
        }
        if ppid == 0 || ppid == current {
            return false;
        }
        current = ppid;
    }
    false
}

/// The streams of the game started as `game`.
pub fn game_streams<'a>(
    inputs: &'a [SinkInput],
    game: u32,
    procs: &HashMap<u32, (u32, u32)>,
) -> Vec<&'a SinkInput> {
    inputs
        .iter()
        .filter(|s| s.pids.iter().any(|&pid| belongs_to(pid, game, procs)))
        .collect()
}

/// The game's streams as one volume: the loudest, muted when all are.
pub fn combined(streams: &[&SinkInput]) -> Option<Volume> {
    combine(streams.iter().map(|s| s.volume))
}

/// Several volumes as one: the loudest, muted when all are.
pub fn combine(volumes: impl IntoIterator<Item = Volume>) -> Option<Volume> {
    let mut out: Option<Volume> = None;
    for v in volumes {
        out = Some(match out {
            None => v,
            Some(o) => Volume {
                percent: o.percent.max(v.percent),
                muted: o.muted && v.muted,
            },
        });
    }
    out
}

/// `current` moved by `step`, kept within `0..=MAX_VOLUME`.
pub fn stepped(current: u32, step: i32) -> u32 {
    let next = i64::from(current) + i64::from(step);
    next.clamp(0, i64::from(MAX_VOLUME)) as u32
}

/// A Core Audio level (0.0 to 1.0) in percent.
pub fn level_percent(level: f32) -> u32 {
    (level.clamp(0.0, 1.0) * 100.0).round() as u32
}

/// The processes of the game started as `root` (Windows, which has no
/// process groups): `root` itself and everything descending from it,
/// through processes that exited too, started at `since` or later, so a
/// process id another program reused doesn't count.
// Used on Windows; the selection itself is tested everywhere.
#[cfg_attr(not(windows), allow(dead_code, reason = "used only on Windows"))]
pub(crate) fn session_pids(table: &[Proc], root: u32, since: u64) -> HashSet<u32> {
    let mut known: HashMap<u32, Option<u64>> = [(root, None)].into();
    let mut pids: HashSet<u32> = crate::follow::descendants(table, &mut known, since)
        .into_iter()
        .collect();
    if table.iter().any(|p| p.pid == root && p.start >= since) {
        pids.insert(root);
    }
    pids
}

/// The game's own volume, from `osascript`'s `get volume settings`
/// (`output volume:44, input volume:50, alert volume:100, output
/// muted:false`). `None` when the output has no volume (`missing value`,
/// as for some digital outputs).
// Used on macOS; the parser is tested everywhere.
#[cfg_attr(
    not(target_os = "macos"),
    allow(dead_code, reason = "used only on macOS")
)]
pub(crate) fn parse_volume_settings(text: &str) -> Option<Volume> {
    let mut percent = None;
    let mut muted = false;
    for part in text.trim().split(',') {
        let Some((key, value)) = part.split_once(':') else {
            continue;
        };
        match key.trim() {
            "output volume" => percent = value.trim().parse().ok(),
            "output muted" => muted = value.trim() == "true",
            _ => {}
        }
    }
    Some(Volume {
        percent: percent?,
        muted,
    })
}

/// The microphone's input level in `osascript`'s `get volume settings`;
/// `None` without an input (`missing value`).
// Used on macOS; the parser is tested everywhere.
#[cfg_attr(
    not(target_os = "macos"),
    allow(dead_code, reason = "used only on macOS")
)]
pub(crate) fn parse_input_volume(text: &str) -> Option<u32> {
    text.trim().split(',').find_map(|part| {
        let (key, value) = part.split_once(':')?;
        (key.trim() == "input volume")
            .then(|| value.trim().parse().ok())
            .flatten()
    })
}

impl Backend {
    /// The process Irori started for the running game `id`.
    pub(crate) fn game_process(&self, id: &GameId) -> Option<GameProcess> {
        let (pid, watch, _handoff) = {
            let guard = self.running.lock();
            let r = guard.get(id)?;
            (r.pid, r.watch.clone(), r.handoff.clone())
        };
        let extra_pids = {
            let pids = watch.map(|w| w.live_pids()).unwrap_or_default();
            #[cfg(windows)]
            let mut pids = pids;
            #[cfg(windows)]
            if let Some(h) = &_handoff {
                pids.extend(h.pids());
            }
            pids
        };
        let elapsed = self.playing_for(id).unwrap_or_default();
        let since = std::time::SystemTime::now()
            .checked_sub(elapsed)
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs().saturating_sub(1));
        Some(GameProcess {
            pid,
            extra_pids,
            since,
            #[cfg(windows)]
            handoff: _handoff,
        })
    }

    /// The system's volume and the running game's.
    pub async fn audio(&self, id: &GameId) -> Result<GameAudio> {
        platform::audio(self.game_process(id)).await
    }

    /// Move a volume by `step` percent (a game's streams all together) and
    /// unmute it; returns the sound as it is then.
    pub async fn change_volume(
        &self,
        id: &GameId,
        target: VolumeTarget,
        step: i32,
    ) -> Result<GameAudio> {
        let game = self.game_process(id);
        platform::change(game.clone(), target, Change::Step(step)).await?;
        platform::audio(game).await
    }

    /// Mute a volume, or unmute it when it is muted.
    pub async fn toggle_mute(&self, id: &GameId, target: VolumeTarget) -> Result<GameAudio> {
        let game = self.game_process(id);
        platform::change(game.clone(), target, Change::ToggleMute).await?;
        platform::audio(game).await
    }

    /// The sound outputs, the one in use marked.
    pub async fn audio_outputs(&self) -> Result<Vec<AudioOutput>> {
        platform::outputs().await
    }

    /// Send sound to `output` (an [`AudioOutput::id`]): the system's
    /// default, and the running game `id`'s sound with it.
    pub async fn set_audio_output(&self, id: &GameId, output: &str) -> Result<()> {
        platform::set_output(self.game_process(id), output.to_owned()).await
    }

    /// The microphones, the one in use marked.
    pub async fn audio_inputs(&self) -> Result<Vec<AudioOutput>> {
        platform::inputs().await
    }

    /// Record from `input` (an [`AudioOutput::id`] of
    /// [`Self::audio_inputs`]): the system's default microphone, which games
    /// follow unless they picked their own.
    pub async fn set_audio_input(&self, input: &str) -> Result<()> {
        platform::set_input(input.to_owned()).await
    }

    /// Move the system's volume by `step` percent for the controller's
    /// volume shortcut and unmute it; returns the volume as it is then, for
    /// the level shown over the game. No window shows a failure, so it is
    /// announced, and `None` comes back.
    pub async fn change_system_volume(&self, step: i32) -> Option<Volume> {
        let changed = async {
            platform::change(None, VolumeTarget::System, Change::Step(step)).await?;
            platform::audio(None).await
        };
        match changed.await {
            Ok(audio) => audio.system,
            Err(e) => {
                self.volume_failed(&e);
                None
            }
        }
    }

    fn volume_failed(&self, e: &anyhow::Error) {
        tracing::warn!("changing the volume: {e:#}");
        self.bus.notice(
            irori_core::Notice::new(irori_core::NoticeLevel::Error, "The volume wasn't changed")
                .message(format!("{e:#}"))
                .keys("shell.notice.volume_failed", None, &[]),
        );
    }

    /// Send sound to `output` from outside a game's overlay (Big Picture's
    /// home): the system's default, and a running game's sound with it.
    pub async fn set_system_audio_output(&self, output: &str) -> Result<()> {
        let game = self
            .running_games()
            .iter()
            .find_map(|id| self.game_process(id));
        platform::set_output(game, output.to_owned()).await
    }

    /// Move the system's volume by `step` percent, for the controller's
    /// volume shortcut (no window shows it, so a failure is announced).
    pub fn step_system_volume(&self, step: i32) {
        let b = self.clone();
        self.spawn(async move {
            if let Err(e) = platform::change(None, VolumeTarget::System, Change::Step(step)).await {
                b.volume_failed(&e);
            }
        });
    }
}

#[derive(Debug, Clone, Copy)]
enum Change {
    Step(i32),
    ToggleMute,
}

#[cfg(test)]
mod tests;
