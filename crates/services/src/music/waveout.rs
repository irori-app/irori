//! The sound output on Windows: `waveOut` from winmm. ffmpeg has no sound
//! output on Windows, and `PlaySoundW`, which the navigation sounds use,
//! plays one sound at a time, so the music would cut them or be cut.
//! `waveOut` mixes with both.
//!
//! `waveOut` blocks and its handles may not cross threads, so a thread of
//! its own plays the samples: [`Output`] sends them over a short channel
//! (which keeps the decoder at the pace of the sound), and the thread
//! queues them in a few buffers, waiting for one to come back before
//! reusing it.

#![expect(unsafe_code, reason = "winmm waveOut sound output FFI")]

use std::ptr::addr_of;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, anyhow, bail};
use tokio::sync::{mpsc, oneshot};
use windows::Win32::Media::Audio::{
    CALLBACK_NULL, HWAVEOUT, WAVE_FORMAT_PCM, WAVE_MAPPER, WAVEFORMATEX, WAVEHDR, WHDR_DONE,
    waveOutClose, waveOutOpen, waveOutPrepareHeader, waveOutReset, waveOutUnprepareHeader,
    waveOutWrite,
};
use windows::core::PSTR;

use super::player::{CHANNELS, FRAME_BYTES, RATE};
use crate::media::ffmpeg::Ffmpeg;

/// Buffers queued at once. With a tenth of a second each, the music is at
/// most this many tenths behind the decoder, which keeps fades prompt.
const BUFFERS: usize = 4;
/// How often the thread looks whether a buffer came back.
const POLL: Duration = Duration::from_millis(15);
/// How long the queued sound may take to play before it is cut.
const FINISH_TIMEOUT: Duration = Duration::from_secs(3);
/// `MMSYSERR_NOERROR`.
const OK: u32 = 0;

pub(super) struct Output {
    samples: Option<mpsc::Sender<Vec<i16>>>,
    /// Stop at once, without playing what is queued.
    abort: Arc<AtomicBool>,
    finished: Option<oneshot::Receiver<()>>,
}

impl Output {
    pub(super) async fn open(_ffmpeg: &Ffmpeg) -> Result<Self> {
        let (samples, received) = mpsc::channel(1);
        let (opened, opening) = oneshot::channel();
        let (done, finished) = oneshot::channel();
        let abort = Arc::new(AtomicBool::new(false));
        let thread_abort = Arc::clone(&abort);
        std::thread::Builder::new()
            .name("irori-music".into())
            .spawn(move || {
                play(received, &thread_abort, opened);
                if done.send(()).is_err() {
                    tracing::debug!("game music: nobody waited for the output to finish");
                }
            })
            .context("couldn't start the music thread")?;
        opening
            .await
            .map_err(|_| anyhow!("the sound output stopped while opening"))??;
        Ok(Self {
            samples: Some(samples),
            abort,
            finished: Some(finished),
        })
    }

    /// Queue `samples`; waits while the output is full.
    pub(super) async fn write(&mut self, samples: Vec<i16>) -> Result<()> {
        let Some(sender) = &self.samples else {
            bail!("the sound output is closed");
        };
        sender
            .send(samples)
            .await
            .map_err(|_| anyhow!("the sound output stopped"))
    }

    /// Let what was queued play, then close the output.
    pub(super) async fn finish(mut self) {
        self.samples = None;
        if let Some(finished) = self.finished.take()
            && finished.await.is_err()
        {
            tracing::debug!("game music: the output thread ended early");
        }
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        // After `finish` the thread is done and this changes nothing.
        self.abort.store(true, Ordering::Relaxed);
    }
}

/// The thread's work: open the device, play every chunk received, and
/// close it once the channel closes (after the queued sound, unless
/// aborted).
fn play(
    mut received: mpsc::Receiver<Vec<i16>>,
    abort: &AtomicBool,
    opened: oneshot::Sender<Result<()>>,
) {
    let mut device = match Device::open() {
        Ok(device) => {
            if opened.send(Ok(())).is_err() {
                return;
            }
            device
        }
        Err(e) => {
            if opened.send(Err(e)).is_err() {
                tracing::debug!("game music: nobody waited for the output to open");
            }
            return;
        }
    };
    while let Some(samples) = received.blocking_recv() {
        if abort.load(Ordering::Relaxed) {
            return;
        }
        if let Err(e) = device.queue(samples, abort) {
            tracing::warn!("game music: {e:#}");
            return;
        }
    }
    device.drain(abort);
}

/// One buffer: the samples and the header `waveOut` plays them from. Both
/// stay in place (boxed, never resized) while `waveOut` has them.
struct Buffer {
    header: Box<WAVEHDR>,
    samples: Vec<i16>,
    /// Handed to `waveOut` and not yet taken back (unprepared).
    queued: bool,
}

impl Buffer {
    fn played(&self) -> bool {
        // SAFETY: the header is boxed and alive; `waveOut` sets the flag
        // from its own thread, so it is read without assuming it is cached.
        let flags = unsafe { std::ptr::read_volatile(addr_of!(self.header.dwFlags)) };
        flags & WHDR_DONE != 0
    }
}

struct Device {
    handle: HWAVEOUT,
    buffers: Vec<Buffer>,
}

impl Device {
    fn open() -> Result<Self> {
        let block = CHANNELS * 2;
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: CHANNELS,
            nSamplesPerSec: RATE,
            nAvgBytesPerSec: RATE * u32::from(block),
            nBlockAlign: block,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        let mut handle = HWAVEOUT(std::ptr::null_mut());
        // SAFETY: `handle` and `format` are valid for the call; with
        // `CALLBACK_NULL` winmm keeps no pointer to either.
        let opened = unsafe {
            waveOutOpen(
                Some(&mut handle),
                WAVE_MAPPER,
                &format,
                None,
                None,
                CALLBACK_NULL,
            )
        };
        if opened != OK {
            bail!("couldn't open the sound output (winmm error {opened})");
        }
        let buffers = (0..BUFFERS)
            .map(|_| Buffer {
                header: Box::default(),
                samples: Vec::new(),
                queued: false,
            })
            .collect();
        Ok(Self { handle, buffers })
    }

    /// Play `samples` after what is queued, once a buffer is free.
    fn queue(&mut self, samples: Vec<i16>, abort: &AtomicBool) -> Result<()> {
        let index = loop {
            if abort.load(Ordering::Relaxed) {
                return Ok(());
            }
            if let Some(free) = self.buffers.iter().position(|b| !b.queued || b.played()) {
                break free;
            }
            std::thread::sleep(POLL);
        };
        let handle = self.handle;
        let Some(buffer) = self.buffers.get_mut(index) else {
            bail!("no sound buffer {index}");
        };
        unprepare(handle, buffer);
        buffer.samples = samples;
        let length = u32::try_from(buffer.samples.len() * size_of::<i16>())
            .context("too many samples at once")?;
        *buffer.header = WAVEHDR {
            lpData: PSTR(buffer.samples.as_mut_ptr().cast()),
            dwBufferLength: length,
            ..WAVEHDR::default()
        };
        let header: *mut WAVEHDR = &mut *buffer.header;
        let size = size_of::<WAVEHDR>() as u32;
        // SAFETY: the header points at `buffer.samples`; both stay where they
        // are, untouched, until `unprepare` takes them back from winmm.
        let written = unsafe {
            let prepared = waveOutPrepareHeader(handle, header, size);
            if prepared == OK {
                buffer.queued = true;
                waveOutWrite(handle, header, size)
            } else {
                prepared
            }
        };
        if written != OK {
            bail!("couldn't play on the sound output (winmm error {written})");
        }
        Ok(())
    }

    /// Wait for the queued buffers to play, a few seconds at most.
    fn drain(&self, abort: &AtomicBool) {
        let start = Instant::now();
        while self.buffers.iter().any(|b| b.queued && !b.played())
            && !abort.load(Ordering::Relaxed)
            && start.elapsed() < FINISH_TIMEOUT
        {
            std::thread::sleep(POLL);
        }
    }
}

/// Take `buffer` back from winmm, if it has it. A playing buffer must be
/// finished or reset first.
fn unprepare(handle: HWAVEOUT, buffer: &mut Buffer) {
    if !buffer.queued {
        return;
    }
    // SAFETY: the header was prepared on `handle`, which is still open, and
    // has played or been reset, so winmm is done with it.
    let released =
        unsafe { waveOutUnprepareHeader(handle, &mut *buffer.header, size_of::<WAVEHDR>() as u32) };
    if released != OK {
        tracing::debug!("game music: winmm error {released} releasing a buffer");
    }
    buffer.queued = false;
}

impl Drop for Device {
    fn drop(&mut self) {
        let handle = self.handle;
        // SAFETY: `handle` is open. Resetting stops the sound and marks every
        // buffer played, so they can all be released before closing.
        let reset = unsafe { waveOutReset(handle) };
        if reset != OK {
            tracing::debug!("game music: winmm error {reset} stopping");
        }
        for buffer in &mut self.buffers {
            unprepare(handle, buffer);
        }
        // SAFETY: no buffer is left with winmm; the handle isn't used again.
        let closed = unsafe { waveOutClose(handle) };
        if closed != OK {
            tracing::debug!("game music: winmm error {closed} closing");
        }
    }
}

// A frame is a 16-bit sample per channel, which `FRAME_BYTES` must agree
// with for the decoder's chunks to be whole frames here too.
const _: () = assert!(FRAME_BYTES == CHANNELS as usize * size_of::<i16>());
