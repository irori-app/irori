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
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};
use parking_lot::{Mutex, MutexGuard};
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
use crate::audio::cue_mix::{Command, CueGroup, MIX_CHANNELS, MIX_RATE, PacketMixer, decode_wav};
use crate::audio::cue_queue::{CueQueue, CueRequest, Dispatch, Sound};

/// Sound queued ahead of the device: a new cue starts at most this late.
const QUEUED_FRAMES: u32 = MIX_RATE * 30 / 1000;
/// An output that asks for no data for this long is gone.
const DEVICE_TIMEOUT_MS: u32 = 2_000;
/// At most this often, a command checks whether the default output changed.
const OUTPUT_CHECK: Duration = Duration::from_millis(500);
/// Largest file read into memory.
const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;

static SHARED: Mutex<CueQueue> = Mutex::new(CueQueue::new());
/// Serialize the process-wide PlaySound channel separately from the UI queue.
static FALLBACK: Mutex<Option<CueRequest>> = Mutex::new(None);

/// Open the output ahead of the first cue, or keep it open.
pub fn warm_cues() {
    submit(Command::Warm);
}

/// Associate the work with the current playback generation before spawning it.
pub fn begin_cue(group: CueGroup) -> CueRequest {
    SHARED.lock().request(group)
}

impl CueRequest {
    /// Read and decode on a blocking thread. A stop during either step wins.
    pub fn play_file(self, path: &Path) {
        if !SHARED.lock().accepts(self) {
            return;
        }
        match read_sound(path) {
            Ok(samples) => submit(Command::Play(
                self.group,
                Sound {
                    request: self,
                    samples,
                    path: path.to_path_buf(),
                },
            )),
            Err(e) => {
                tracing::debug!("cue {} left to PlaySound: {e:#}", path.display());
                fallback(self, path);
            }
        }
    }
}

/// Stop only this group, including work still decoding or waiting for WASAPI.
pub fn stop_cues(group: CueGroup) {
    SHARED.lock().stop(group);
    // A worker currently opening a WAV checks for cancellation before it
    // releases FALLBACK. Never make UI input wait for that file to open.
    if let Some(owner) = FALLBACK.try_lock() {
        finish_fallback(owner);
    }
}

fn fallback(request: CueRequest, path: &Path) {
    let mut owner = FALLBACK.lock();
    if SHARED.lock().accepts(request) && play_sound_w(path) {
        *owner = Some(request);
    }
    finish_fallback(owner);
}

fn finish_fallback(mut owner: MutexGuard<'_, Option<CueRequest>>) {
    let queue = SHARED.lock();
    if owner.is_some_and(|request| !queue.accepts(request)) {
        *owner = None;
        drop(queue);
        stop_sound_w();
    } else {
        // Release in this order so a Stop cannot invalidate the generation
        // between the final check and unlocking the fallback channel.
        drop(owner);
        drop(queue);
    }
}

fn read_sound(path: &Path) -> Result<Arc<[f32]>> {
    let size = std::fs::metadata(path)?.len();
    if size > MAX_FILE_BYTES {
        bail!("{size} bytes is too long for a cue");
    }
    decode_wav(&std::fs::read(path)?)
}

fn submit(command: Command<Sound>) {
    let action = SHARED.lock().submit(command, Instant::now());
    match action {
        Dispatch::Done => return,
        Dispatch::Fallback(sound) => return fallback(sound.request, &sound.path),
        Dispatch::Start => {}
    }
    let spawned = std::thread::Builder::new()
        .name("irori-cues".into())
        .spawn(|| {
            if let Err(e) = run() {
                give_up(&e);
            }
        });
    if let Err(e) = spawned {
        give_up(&e.into());
    }
}

fn give_up(error: &anyhow::Error) {
    tracing::warn!("shared cue output unavailable, using PlaySound: {error:#}");
    let waiting = SHARED.lock().failed(Instant::now());
    if let Some(sound) = waiting {
        fallback(sound.request, &sound.path);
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
    let mut mixer = PacketMixer::new(Instant::now());
    let mut retry = true;
    loop {
        let (stream, output_id) = RenderStream::open_for_cues()?;
        match pump(&stream, &output_id, &mut mixer, &mut retry) {
            Ok(Ended::Idle) => return Ok(()),
            Ok(Ended::OutputChanged) => {}
            // Unplugged or reconfigured while open: try the new default once.
            Err(e) if retry => {
                retry = false;
                tracing::debug!("cue output lost, reopening: {e:#}");
            }
            Err(e) => return Err(e),
        }
    }
}

fn pump(
    stream: &RenderStream,
    output_id: &str,
    mixer: &mut PacketMixer,
    retry: &mut bool,
) -> Result<Ended> {
    let queued = QUEUED_FRAMES.min(stream.buffer_frames);
    let mut checked = Instant::now();
    let mut first_event = true;
    loop {
        let now = Instant::now();
        let wanted = {
            let mut shared = SHARED.lock();
            if mixer.finished(now) && shared.close_if_empty() {
                return Ok(Ended::Idle);
            }
            shared.has_pending()
        };
        if wanted && now.saturating_duration_since(checked) >= OUTPUT_CHECK {
            checked = now;
            if default_output_id()? != output_id {
                return Ok(Ended::OutputChanged);
            }
        }
        fill(stream, mixer, queued, now)?;
        // SAFETY: `event` is a live event owned by `stream`.
        if unsafe { WaitForSingleObject(stream.event(), DEVICE_TIMEOUT_MS) } != WAIT_OBJECT_0 {
            bail!("the sound output stopped asking for data");
        }
        if first_event {
            SHARED.lock().ready();
            *retry = true;
            first_event = false;
        }
    }
}

/// Top the device's buffer up to `queued` frames.
fn fill(stream: &RenderStream, mixer: &mut PacketMixer, queued: u32, now: Instant) -> Result<()> {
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
        // Leave commands queued through every fallible operation up to
        // GetBuffer, and roll them back if Windows rejects this packet.
        let batch = SHARED.lock().take();
        let result = mixer.write(&batch, out, now, |audible| {
            let flags = if audible {
                0
            } else {
                AUDCLNT_BUFFERFLAGS_SILENT.0 as u32
            };
            stream
                .render
                .ReleaseBuffer(frames, flags)
                .context("ReleaseBuffer")
        });
        if result.is_err() {
            SHARED.lock().restore(batch);
        }
        result
    }
}

fn play_sound_w(path: &Path) -> bool {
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
    played.as_bool()
}

fn stop_sound_w() {
    // SAFETY: a null sound stops what this process plays through `PlaySoundW`.
    let stopped = unsafe { PlaySoundW(PCWSTR::null(), None, SND_FLAGS(0)) };
    if !stopped.as_bool() {
        tracing::debug!("PlaySound had nothing to stop");
    }
}
