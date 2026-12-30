//! Linux: PulseAudio's `pactl`, which PipeWire's `pipewire-pulse` answers
//! too (see the parent module).

use super::*;
use anyhow::{Context as _, bail};
use irori_core::cmd_spec::CommandSpec;
use irori_core_io::process::{self, RunOptions};

async fn pactl(args: &[&str]) -> Result<String> {
    let program = irori_core_io::host::find_preferred_program("pactl")
        .await
        .context("pactl isn't installed (it comes with PulseAudio's or PipeWire's tools)")?;
    let spec = irori_core_io::host::preferred_command(
        CommandSpec::new(program)
            .args(args.iter().copied())
            .env("LC_ALL", "C"),
    )
    .await;
    let out = process::run(&spec, RunOptions::default()).await?;
    if !out.success() {
        bail!("pactl: {}", out.error_summary());
    }
    Ok(out.stdout)
}

async fn client_pids() -> HashMap<u32, Vec<u32>> {
    if let Ok(text) = pactl(&["-f", "json", "list", "clients"]).await
        && let Some(map) = parse_clients_json(&text)
    {
        return map;
    }
    pactl(&["list", "clients"])
        .await
        .map(|text| parse_clients_text(&text))
        .unwrap_or_default()
}

async fn sink_inputs() -> Result<Vec<SinkInput>> {
    let mut inputs = if let Ok(text) = pactl(&["-f", "json", "list", "sink-inputs"]).await
        && let Some(list) = parse_sink_inputs_json(&text)
    {
        list
    } else {
        parse_sink_inputs_text(&pactl(&["list", "sink-inputs"]).await?)
    };
    if inputs
        .iter()
        .any(|s| s.pids.is_empty() && s.client.is_some())
    {
        let clients = client_pids().await;
        attach_client_pids(&mut inputs, &clients);
    }
    Ok(inputs)
}

/// Every process's parent and group, from `/proc`.
fn process_table() -> HashMap<u32, (u32, u32)> {
    use std::fmt::Write as _;
    use std::io::Read as _;

    let Ok(dir) = std::fs::read_dir("/proc") else {
        return HashMap::new();
    };
    let mut table = HashMap::new();
    let mut path = String::with_capacity(32);
    let mut buf = [0u8; 512];
    for entry in dir.flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|s| s.parse::<u32>().ok())
        else {
            continue;
        };
        path.clear();
        if write!(&mut path, "/proc/{pid}/stat").is_err() {
            continue;
        }
        let Ok(mut file) = std::fs::File::open(&path) else {
            continue;
        };
        let Ok(n) = file.read(&mut buf) else {
            continue;
        };
        if let Some(slice) = buf.get(..n)
            && let Some(stat) = std::str::from_utf8(slice).ok().or_else(|| {
                // Fallback when comm contains non-UTF-8 bytes: everything after ')' is ASCII.
                let close = slice.iter().rposition(|&b| b == b')')?;
                std::str::from_utf8(slice.get(close..)?).ok()
            })
            && let Some(parsed) = parse_stat(stat)
        {
            table.insert(pid, parsed);
        }
    }
    table
}

async fn streams_of(game: &GameProcess) -> Result<Vec<SinkInput>> {
    let (inputs, procs) = tokio::join!(
        sink_inputs(),
        irori_core::task::spawn_blocking(process_table),
    );
    let inputs = inputs?;
    let procs = procs.unwrap_or_default();
    let mut roots = Vec::with_capacity(1 + game.extra_pids.len());
    roots.push(game.pid);
    roots.extend_from_slice(&game.extra_pids);
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for root in roots {
        for s in game_streams(&inputs, root, &procs) {
            if seen.insert(s.index) {
                out.push(s.clone());
            }
        }
    }
    Ok(out)
}

/// The default output (`sink`) or microphone (`source`).
#[derive(Clone, Copy)]
enum Device {
    Sink,
    Source,
}

impl Device {
    fn name(self) -> &'static str {
        match self {
            Device::Sink => "@DEFAULT_SINK@",
            Device::Source => "@DEFAULT_SOURCE@",
        }
    }

    /// `pactl`'s command for `action` (`get-…-volume`, `set-…-mute`).
    fn command(self, action: &str, what: &str) -> String {
        let kind = match self {
            Device::Sink => "sink",
            Device::Source => "source",
        };
        format!("{action}-{kind}-{what}")
    }
}

async fn level(device: Device) -> Result<Volume> {
    let vol_cmd = device.command("get", "volume");
    let mute_cmd = device.command("get", "mute");
    let name = device.name();
    let vol_args = [vol_cmd.as_str(), name];
    let mute_args = [mute_cmd.as_str(), name];
    let (volume, mute) = tokio::join!(pactl(&vol_args), pactl(&mute_args));
    let volume = volume?;
    let mute = mute?;
    Ok(Volume {
        // The text format is the same for sinks and sources.
        percent: parse_sink_volume(&volume).context("Could not read the volume")?,
        muted: parse_mute(&mute).unwrap_or(false),
    })
}

async fn system() -> Result<Volume> {
    level(Device::Sink).await
}

async fn change_level(device: Device, change: Change) -> Result<()> {
    let name = device.name();
    match change {
        Change::Step(step) => {
            let now = level(device).await?;
            let next = format!("{}%", stepped(now.percent, step));
            pactl(&[&device.command("set", "volume"), name, &next]).await?;
            if now.muted {
                pactl(&[&device.command("set", "mute"), name, "0"]).await?;
            }
        }
        Change::ToggleMute => {
            pactl(&[&device.command("set", "mute"), name, "toggle"]).await?;
        }
    }
    Ok(())
}

pub(super) async fn audio(game: Option<GameProcess>) -> Result<GameAudio> {
    let (system, microphone, streams) = tokio::join!(system(), level(Device::Source), async {
        match game.as_ref() {
            Some(game) => streams_of(game).await.unwrap_or_default(),
            None => Vec::new(),
        }
    });
    // No microphone is no error: many computers have none.
    let microphone = microphone.ok();
    if let (Err(e), true) = (&system, streams.is_empty()) {
        bail!("{e:#}");
    }
    let refs: Vec<&SinkInput> = streams.iter().collect();
    Ok(GameAudio {
        system: system.ok(),
        game: combined(&refs),
        microphone,
    })
}

pub(super) async fn change(
    game: Option<GameProcess>,
    target: VolumeTarget,
    change: Change,
) -> Result<()> {
    match target {
        VolumeTarget::System => change_level(Device::Sink, change).await?,
        VolumeTarget::Microphone => change_level(Device::Source, change).await?,
        VolumeTarget::Game => {
            let game = game.as_ref().context("The game isn't running")?;
            let streams = streams_of(game).await?;
            let refs: Vec<&SinkInput> = streams.iter().collect();
            let Some(now) = combined(&refs) else {
                bail!("The game isn't playing any sound");
            };
            for stream in &streams {
                let index = stream.index.to_string();
                match change {
                    Change::Step(step) => {
                        let next = format!("{}%", stepped(now.percent, step));
                        pactl(&["set-sink-input-volume", &index, &next]).await?;
                        if stream.volume.muted {
                            pactl(&["set-sink-input-mute", &index, "0"]).await?;
                        }
                    }
                    Change::ToggleMute => {
                        let mute = if now.muted { "0" } else { "1" };
                        pactl(&["set-sink-input-mute", &index, mute]).await?;
                    }
                }
            }
        }
    }
    Ok(())
}

pub(super) async fn outputs() -> Result<Vec<AudioOutput>> {
    let (default_res, json_res) = tokio::join!(
        pactl(&["get-default-sink"]),
        pactl(&["-f", "json", "list", "sinks"]),
    );
    let default = default_res.unwrap_or_default();
    if let Ok(text) = json_res
        && let Some(outputs) = parse_sinks_json(&text, &default)
    {
        return Ok(outputs);
    }
    Ok(parse_sinks_short(
        &pactl(&["list", "sinks", "short"]).await?,
        &default,
    ))
}

pub(super) async fn set_output(game: Option<GameProcess>, id: String) -> Result<()> {
    pactl(&["set-default-sink", &id]).await?;
    // Streams PipeWire placed on an output of their own stay there; move
    // the game's along.
    if let Some(game) = game.as_ref() {
        for stream in streams_of(game).await.unwrap_or_default() {
            let index = stream.index.to_string();
            if let Err(e) = pactl(&["move-sink-input", &index, &id]).await {
                tracing::info!("moving the game's sound to {id}: {e:#}");
            }
        }
    }
    Ok(())
}

pub(super) async fn inputs() -> Result<Vec<AudioOutput>> {
    let (default_res, json_res) = tokio::join!(
        pactl(&["get-default-source"]),
        pactl(&["-f", "json", "list", "sources"]),
    );
    let default = default_res.unwrap_or_default();
    if let Ok(text) = json_res
        && let Some(inputs) = parse_sources_json(&text, &default)
    {
        return Ok(inputs);
    }
    Ok(parse_sources_short(
        &pactl(&["list", "sources", "short"]).await?,
        &default,
    ))
}

pub(super) async fn set_input(id: String) -> Result<()> {
    // Recording streams follow the default source unless they chose one.
    pactl(&["set-default-source", &id]).await?;
    Ok(())
}
