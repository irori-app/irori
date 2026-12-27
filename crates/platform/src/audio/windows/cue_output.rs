//! One shared WASAPI output for Irori's short sounds (Big Picture's
//! navigation cues and startup jingle, the "Surprise me" reel).
//!
//! `PlaySoundW` opens the device for every sound and allows one at a time, so
//! short cues got lost while the hardware woke up and cut each other off. This
//! output stays open between cues (see [`super::super::cue_mix`]) and mixes
//! them. `PlaySoundW` remains the fallback for files the mixer can't decode
//! and for devices WASAPI can't open.
//!
//! The thread exists only while the output is open. It starts and ends under
//! the [`SHARED`] lock, so no command is lost to a thread on its way out.

use std::os::windows::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};
use parking_lot::Mutex;
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, PlaySoundW, SND_ASYNC, SND_FILENAME, SND_FLAGS, SND_NODEFAULT,
};
use windows::core::PCWSTR;
use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
use windows_sys::Win32::System::Threading::{
    GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST, WaitForSingleObject,
};

use super::Com;
use super::wasapi_sink::{RenderStream, default_output_id};
use crate::audio::cue_mix::{
    Command, CueGroup, CueMixer, MIX_CHANNELS, MIX_RATE, decode_wav, latest_per_group,
};

/// Sound queued ahead of the device: a new cue starts at most this late.
const QUEUED_FRAMES: u32 = MIX_RATE * 30 / 1000;
/// An output that asks for no data for this long is gone.
const DEVICE_TIMEOUT_MS: u32 = 2_000;
/// At most this often, a command checks whether the default output changed.
const OUTPUT_CHECK: Duration = Duration::from_millis(500);
/// Largest file read into memory.
const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;

struct Sound {
    samples: Arc<[f32]>,
    path: PathBuf,
}

struct Shared {
    queue: Vec<Command<Sound>>,
    /// The output thread is alive and will read `queue`.
    running: bool,
}

static SHARED: Mutex<Shared> = Mutex::new(Shared {
    queue: Vec::new(),
    running: false,
});

/// Open the output ahead of the first cue, or keep it open. Never blocks.
pub fn warm_cues() {
    submit(Command::Warm);
}

/// Let the output close once the cues sounding now end.
pub fn release_cues() {
    submit(Command::Release);
}

/// Read and play a short WAV file along with whatever sounds. Reads the file
/// on the calling thread, so call it from a blocking one.
pub fn play_cue_file(path: &Path, group: CueGroup) {
    match read_sound(path) {
        Ok(samples) => submit(Command::Play(
            group,
            Sound {
                samples,
                path: path.to_path_buf(),
            },
        )),
        Err(e) => {
            tracing::debug!("cue {} left to PlaySound: {e:#}", path.display());
            play_sound_w(path);
        }
    }
}

/// Stop the cues of `group`.
pub fn stop_cues(group: CueGroup) {
    submit(Command::Stop(group));
    stop_sound_w();
}

fn read_sound(path: &Path) -> Result<Arc<[f32]>> {
    let size = std::fs::metadata(path)?.len();
    if size > MAX_FILE_BYTES {
        bail!("{size} bytes is too long for a cue");
    }
    decode_wav(&std::fs::read(path)?)
}

fn submit(command: Command<Sound>) {
    let mut shared = SHARED.lock();
    if !shared.running && matches!(command, Command::Stop(_) | Command::Release) {
        return;
    }
    if matches!(command, Command::Warm) && matches!(shared.queue.last(), Some(Command::Warm)) {
        return;
    }
    shared.queue.push(command);
    if shared.running {
        return;
    }
    shared.running = true;
    let spawned = std::thread::Builder::new()
        .name("irori-cues".into())
        .spawn(|| {
            if let Err(e) = run() {
                give_up(&e);
            }
        });
    drop(shared);
    if let Err(e) = spawned {
        give_up(&e.into());
    }
}

/// The output can't be used: hand what waits to the system player.
fn give_up(error: &anyhow::Error) {
    tracing::warn!("shared cue output unavailable, using PlaySound: {error:#}");
    let waiting = {
        let mut shared = SHARED.lock();
        shared.running = false;
        std::mem::take(&mut shared.queue)
    };
    for command in waiting {
        if let Command::Play(_, sound) = command {
            play_sound_w(&sound.path);
        }
    }
}

/// Why [`pump`] stopped without an error.
enum Ended {
    /// Nothing needs the output any more; `running` is already false.
    Idle,
    /// Another output became the default.
    OutputChanged,
}

fn run() -> Result<()> {
    let _com = Com::init();
    // SAFETY: changes the priority of the calling thread through its pseudo handle.
    if unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) } == 0 {
        tracing::debug!("the cue thread keeps its normal priority");
    }
    let mut mixer = CueMixer::new(Instant::now());
    loop {
        let stream = RenderStream::open()?;
        let mut rendered = false;
        match pump(&stream, &mut mixer, &mut rendered) {
            Ok(Ended::Idle) => return Ok(()),
            Ok(Ended::OutputChanged) => {}
            // Unplugged or reconfigured while open: try the new default once.
            Err(e) if rendered => tracing::debug!("cue output lost, reopening: {e:#}"),
            Err(e) => return Err(e),
        }
    }
}

fn pump(stream: &RenderStream, mixer: &mut CueMixer, rendered: &mut bool) -> Result<Ended> {
    let queued = QUEUED_FRAMES.min(stream.buffer_frames);
    let mut checked = Instant::now();
    loop {
        let now = Instant::now();
        let commands = {
            let mut shared = SHARED.lock();
            if shared.queue.is_empty() && mixer.finished(now) {
                shared.running = false;
                return Ok(Ended::Idle);
            }
            std::mem::take(&mut shared.queue)
        };
        let wanted = !commands.is_empty();
        for command in latest_per_group(commands) {
            let command = match command {
                Command::Play(group, sound) => Command::Play(group, sound.samples),
                Command::Warm => Command::Warm,
                Command::Stop(group) => Command::Stop(group),
                Command::Release => Command::Release,
            };
            mixer.apply(command, now);
        }
        if wanted && now.saturating_duration_since(checked) >= OUTPUT_CHECK {
            checked = now;
            if default_output_id()? != stream.output_id {
                return Ok(Ended::OutputChanged);
            }
        }
        fill(stream, mixer, queued, now)?;
        *rendered = true;
        // SAFETY: `event` is a live event owned by `stream`.
        if unsafe { WaitForSingleObject(stream.event(), DEVICE_TIMEOUT_MS) } != WAIT_OBJECT_0 {
            bail!("the sound output stopped asking for data");
        }
    }
}

/// Top the device's buffer up to `queued` frames.
fn fill(stream: &RenderStream, mixer: &mut CueMixer, queued: u32, now: Instant) -> Result<()> {
    // SAFETY: COM calls on live interfaces of this thread. `GetBuffer` returns
    // room for `frames` stereo `f32` frames, valid until `ReleaseBuffer`.
    unsafe {
        let padding = stream
            .client
            .GetCurrentPadding()
            .context("GetCurrentPadding")?;
        let frames = queued.saturating_sub(padding);
        if frames == 0 {
            return Ok(());
        }
        let buffer = stream.render.GetBuffer(frames).context("GetBuffer")?;
        let out =
            std::slice::from_raw_parts_mut(buffer.cast::<f32>(), frames as usize * MIX_CHANNELS);
        let flags = if mixer.render(out, now) {
            0
        } else {
            AUDCLNT_BUFFERFLAGS_SILENT.0 as u32
        };
        stream
            .render
            .ReleaseBuffer(frames, flags)
            .context("ReleaseBuffer")
    }
}

fn play_sound_w(path: &Path) {
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: `wide` is NUL-terminated and outlives the call; `SND_ASYNC`
    // copies the path before returning.
    let played = unsafe {
        PlaySoundW(
            PCWSTR::from_raw(wide.as_ptr()),
            None,
            SND_FILENAME | SND_ASYNC | SND_NODEFAULT,
        )
    };
    if !played.as_bool() {
        tracing::debug!("PlaySound refused {}", path.display());
    }
}

fn stop_sound_w() {
    // SAFETY: a null sound stops what this process plays through `PlaySoundW`.
    let stopped = unsafe { PlaySoundW(PCWSTR::null(), None, SND_FLAGS(0)) };
    if !stopped.as_bool() {
        tracing::debug!("PlaySound had nothing to stop");
    }
}
