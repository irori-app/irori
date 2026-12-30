//! Event-driven WASAPI PCM sink for Windows (`f32le`, 48 kHz, stereo).
//!
//! ffmpeg builds distributed on Windows do not include an audio output device
//! muxer. For audio-only playback, ffmpeg writes `f32le` PCM directly to
//! `pipe:1` (`stdout`). For video + audio, [`PipeSink`] creates a per-session
//! local-only named pipe (`\\.\pipe\irori-audio-<pid>-<seq>`) with
//! `FILE_FLAG_OVERLAPPED | FILE_FLAG_FIRST_PIPE_INSTANCE | PIPE_REJECT_REMOTE_CLIENTS`
//! and waits for ffmpeg on `WaitForMultipleObjects([connect_ev, cancel_ev])`
//! so cancellation never deadlocks or leaks a blocking thread.

use std::ffi::OsStr;
use std::io::Read;
use std::os::windows::ffi::OsStrExt;
use std::ptr::null;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Weak};
use std::time::Duration;

use anyhow::{Context as _, Result, anyhow, bail};
use irori_core::cmd_spec::CancellationToken;
use tokio::io::AsyncReadExt as _;
use tokio::sync::{mpsc, oneshot};
use windows::Win32::Foundation::HANDLE as WinHandle;
use windows::Win32::Media::Audio::{
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, IAudioClient,
    IAudioRenderClient, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, WAVEFORMATEX, eConsole,
    eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, GetLastError, HANDLE,
    INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_INBOUND, ReadFile,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects,
};

use super::Com;
use crate::audio::{GainControl, PCM_CHANNELS, PCM_RATE};

const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
const BYTES_PER_FRAME: usize = PCM_CHANNELS as usize * 4;
const PIPE_BUF_BYTES: u32 = 64 * 1024;
static PIPE_SEQ: AtomicU64 = AtomicU64::new(1);

struct OwnedHandle(HANDLE);
// SAFETY: Win32 pipe/event handles may be closed or waited on from another thread.
unsafe impl Send for OwnedHandle {}
// SAFETY: `SetEvent` and `WaitForMultipleObjects` are thread-safe on a live Win32 event handle.
unsafe impl Sync for OwnedHandle {}
impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            // SAFETY: `self.0` is an owned, valid Win32 kernel handle.
            unsafe { CloseHandle(self.0) };
        }
    }
}

fn wide_nul(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

fn zeroed_overlapped(event: HANDLE) -> OVERLAPPED {
    // SAFETY: `OVERLAPPED` is a plain Win32 C struct where all-zero is valid.
    let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
    ov.hEvent = event;
    ov
}

fn create_event(manual_reset: bool) -> Result<OwnedHandle> {
    // SAFETY: creating an unnamed, unsignaled Win32 event with default security.
    let h = unsafe { CreateEventW(null(), i32::from(manual_reset), 0, null()) };
    if h.is_null() {
        bail!("CreateEventW failed");
    }
    Ok(OwnedHandle(h))
}

fn bridge_cancel(stop: &CancellationToken, cancel_ev: Weak<OwnedHandle>) {
    let stop = stop.clone();
    irori_core::task::spawn(async move {
        stop.cancelled().await;
        if let Some(ev) = cancel_ev.upgrade() {
            // SAFETY: `ev` is a live, valid Win32 event handle kept alive by the `Arc`.
            unsafe {
                SetEvent(ev.0);
            }
        }
    });
}

/// Running Windows named-pipe WASAPI sink for video + audio streams.
pub struct PipeSink {
    pub path: String,
    cancel: CancellationToken,
    cancel_ev: Arc<OwnedHandle>,
}

impl Drop for PipeSink {
    fn drop(&mut self) {
        self.cancel.cancel();
        // SAFETY: `self.cancel_ev` is a live, valid Win32 event handle kept alive by the `Arc`.
        unsafe {
            SetEvent(self.cancel_ev.0);
        }
    }
}

/// Create a local-only named pipe and start its event-driven WASAPI thread
/// before spawning ffmpeg.
pub fn spawn_pipe_sink(gain: GainControl, stop: CancellationToken) -> Result<PipeSink> {
    let seq = PIPE_SEQ.fetch_add(1, Ordering::Relaxed);
    let path = format!(r"\\.\pipe\irori-audio-{}-{seq}", std::process::id());
    let wpath = wide_nul(&path);
    // SAFETY: `wpath` is NUL-terminated; flags create a unique local-only inbound byte pipe.
    let pipe = unsafe {
        CreateNamedPipeW(
            wpath.as_ptr(),
            PIPE_ACCESS_INBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE | FILE_FLAG_OVERLAPPED,
            PIPE_TYPE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            0,
            PIPE_BUF_BYTES,
            0,
            null(),
        )
    };
    if pipe == INVALID_HANDLE_VALUE || pipe.is_null() {
        bail!("CreateNamedPipeW failed");
    }
    let pipe = OwnedHandle(pipe);
    let attempt_stop = stop.child_token();
    let cancel_ev = Arc::new(create_event(true)?);
    bridge_cancel(&attempt_stop, Arc::downgrade(&cancel_ev));
    let thread_stop = attempt_stop.clone();
    let thread_ev = Arc::clone(&cancel_ev);
    std::thread::Builder::new()
        .name("irori-wasapi-pipe".into())
        .spawn(move || {
            if let Err(e) = run_pipe_thread(pipe, thread_ev, gain, thread_stop) {
                tracing::debug!("WASAPI pipe sink ended: {e:#}");
            }
        })
        .context("spawning WASAPI pipe thread")?;
    Ok(PipeSink {
        path,
        cancel: attempt_stop,
        cancel_ev,
    })
}

fn run_pipe_thread(
    pipe: OwnedHandle,
    cancel_ev: Arc<OwnedHandle>,
    gain: GainControl,
    stop: CancellationToken,
) -> Result<()> {
    let connect_ev = create_event(true)?;
    let mut ov = zeroed_overlapped(connect_ev.0);
    // SAFETY: `pipe` and `ov` (with `connect_ev`) remain alive until `WaitForMultipleObjects` finishes.
    let ok = unsafe { ConnectNamedPipe(pipe.0, &mut ov) };
    if ok == 0 {
        // SAFETY: immediately follows failed `ConnectNamedPipe`.
        let err = unsafe { GetLastError() };
        if err == ERROR_IO_PENDING {
            let handles = [connect_ev.0, cancel_ev.0];
            // SAFETY: both handles are valid events owned by this thread.
            let wait = unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, INFINITE) };
            if wait != WAIT_OBJECT_0 || stop.is_cancelled() {
                // SAFETY: cancels pending overlapped connect before `ov` leaves scope.
                unsafe {
                    CancelIoEx(pipe.0, &ov);
                }
                let mut transferred = 0u32;
                // SAFETY: waits for cancelled I/O to settle so `ov` is no longer touched by kernel.
                unsafe {
                    GetOverlappedResult(pipe.0, &ov, &mut transferred, 1);
                }
                return Ok(());
            }
        } else if err != ERROR_PIPE_CONNECTED {
            bail!("ConnectNamedPipe failed ({err})");
        }
    }
    let read_ev = create_event(true)?;
    let mut reader = OverlappedPipeReader {
        pipe: pipe.0,
        read_ev,
        cancel_ev: cancel_ev.0,
    };
    let res = pump_wasapi(&mut reader, cancel_ev.0, &gain, &stop);
    // SAFETY: disconnects client end before closing handle on drop.
    unsafe {
        DisconnectNamedPipe(pipe.0);
    }
    res
}

struct OverlappedPipeReader {
    pipe: HANDLE,
    read_ev: OwnedHandle,
    cancel_ev: HANDLE,
}

impl Read for OverlappedPipeReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let mut ov = zeroed_overlapped(self.read_ev.0);
        let to_read = buf.len().min(u32::MAX as usize) as u32;
        let mut read = 0u32;
        // SAFETY: `buf` and `ov` stay pinned/alive until `GetOverlappedResult` completes.
        let ok = unsafe { ReadFile(self.pipe, buf.as_mut_ptr(), to_read, &mut read, &mut ov) };
        if ok != 0 {
            return Ok(read as usize);
        }
        // SAFETY: immediately follows failed `ReadFile`.
        let err = unsafe { GetLastError() };
        if err != ERROR_IO_PENDING {
            return Ok(0);
        }
        let handles = [self.read_ev.0, self.cancel_ev];
        // SAFETY: both handles are valid events.
        let wait = unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, INFINITE) };
        if wait != WAIT_OBJECT_0 {
            // SAFETY: cancel pending read before returning so kernel stops writing to `buf`/`ov`.
            unsafe {
                CancelIoEx(self.pipe, &ov);
                GetOverlappedResult(self.pipe, &ov, &mut read, 1);
            }
            return Ok(0);
        }
        // SAFETY: `read_ev` signaled completion of `ov`.
        let done = unsafe { GetOverlappedResult(self.pipe, &ov, &mut read, 0) };
        if done == 0 { Ok(0) } else { Ok(read as usize) }
    }
}

/// Drain an async `stdout` pipe of `f32le` 48 kHz stereo PCM into WASAPI.
pub async fn drain_stdout_pcm(
    mut stdout: tokio::process::ChildStdout,
    gain: GainControl,
    stop: CancellationToken,
) -> Result<()> {
    let (tx, rx) = std::sync::mpsc::sync_channel::<Vec<u8>>(8);
    let cancel_ev = Arc::new(create_event(true)?);
    bridge_cancel(&stop, Arc::downgrade(&cancel_ev));
    let stop_clone = stop.clone();
    let worker = tokio::task::spawn_blocking(move || {
        let mut reader = ChannelReader {
            rx,
            buf: Vec::new(),
            pos: 0,
        };
        pump_wasapi(&mut reader, cancel_ev.0, &gain, &stop_clone)
    });
    loop {
        let mut chunk = vec![0u8; 16 * 1024];
        let n = tokio::select! {
            res = stdout.read(&mut chunk) => match res {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            },
            _ = stop.cancelled() => break,
        };
        chunk.truncate(n);
        if tx.send(chunk).is_err() {
            break;
        }
    }
    drop(tx);
    worker.await.ok();
    Ok(())
}

struct ChannelReader {
    rx: std::sync::mpsc::Receiver<Vec<u8>>,
    buf: Vec<u8>,
    pos: usize,
}

impl Read for ChannelReader {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        while self.pos >= self.buf.len() {
            match self.rx.recv() {
                Ok(next) => {
                    self.buf = next;
                    self.pos = 0;
                }
                Err(_) => return Ok(0),
            }
        }
        let Some(avail) = self.buf.get(self.pos..) else {
            return Ok(0);
        };
        let n = avail.len().min(out.len());
        if let (Some(dst), Some(src)) = (out.get_mut(..n), avail.get(..n)) {
            dst.copy_from_slice(src);
        }
        self.pos += n;
        Ok(n)
    }
}

fn read_exact_or_eof(reader: &mut impl Read, buf: &mut [u8]) -> usize {
    let mut filled = 0;
    while let Some(rest) = buf.get_mut(filled..) {
        if rest.is_empty() {
            break;
        }
        match reader.read(rest) {
            Ok(0) | Err(_) => break,
            Ok(n) => filled += n,
        }
    }
    filled
}

/// Event-driven WASAPI sink for pre-scaled `i16` stereo 48 kHz chunks.
/// Uses a bounded channel (`cap = 2`) to pace the decoder and drains cleanly on
/// [`Self::finish`].
pub struct PcmSink {
    tx: Option<mpsc::Sender<Vec<u8>>>,
    cancel: CancellationToken,
    done: Option<oneshot::Receiver<()>>,
}

impl PcmSink {
    pub async fn open() -> Result<Self> {
        let (tx, rx) = mpsc::channel::<Vec<u8>>(2);
        let (opened_tx, opened_rx) = oneshot::channel::<Result<()>>();
        let (done_tx, done_rx) = oneshot::channel::<()>();
        let cancel = CancellationToken::new();
        let cancel_ev = Arc::new(create_event(true)?);
        bridge_cancel(&cancel, Arc::downgrade(&cancel_ev));
        let stop = cancel.clone();
        std::thread::Builder::new()
            .name("irori-wasapi-music".into())
            .spawn(move || {
                let mut reader = AsyncChannelReader {
                    rx,
                    buf: Vec::new(),
                    pos: 0,
                };
                let gain = GainControl::new(1.0);
                let res =
                    pump_wasapi_with_ready(&mut reader, cancel_ev.0, &gain, &stop, Some(opened_tx));
                if let Err(e) = res {
                    tracing::debug!("WASAPI music sink ended: {e:#}");
                }
                done_tx.send(()).ok();
            })
            .context("spawning WASAPI music thread")?;
        opened_rx
            .await
            .map_err(|_| anyhow!("WASAPI music sink stopped while opening"))??;
        Ok(Self {
            tx: Some(tx),
            cancel,
            done: Some(done_rx),
        })
    }

    pub async fn write(&mut self, samples: Vec<i16>) -> Result<()> {
        let Some(tx) = &self.tx else {
            bail!("WASAPI music sink is closed");
        };
        let mut bytes = Vec::with_capacity(samples.len() * 4);
        for s in samples {
            bytes.extend_from_slice(&(f32::from(s) / 32768.0).to_le_bytes());
        }
        tx.send(bytes)
            .await
            .map_err(|_| anyhow!("WASAPI music sink stopped"))
    }

    pub async fn finish(mut self) {
        self.tx = None;
        if let Some(done) = self.done.take() {
            tokio::time::timeout(Duration::from_secs(3), done)
                .await
                .ok();
        }
    }
}

impl Drop for PcmSink {
    fn drop(&mut self) {
        if self.tx.take().is_some() {
            self.cancel.cancel();
        }
    }
}

struct AsyncChannelReader {
    rx: mpsc::Receiver<Vec<u8>>,
    buf: Vec<u8>,
    pos: usize,
}

impl Read for AsyncChannelReader {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        while self.pos >= self.buf.len() {
            match self.rx.blocking_recv() {
                Some(next) => {
                    self.buf = next;
                    self.pos = 0;
                }
                None => return Ok(0),
            }
        }
        let Some(avail) = self.buf.get(self.pos..) else {
            return Ok(0);
        };
        let n = avail.len().min(out.len());
        if let (Some(dst), Some(src)) = (out.get_mut(..n), avail.get(..n)) {
            dst.copy_from_slice(src);
        }
        self.pos += n;
        Ok(n)
    }
}

/// A started shared-mode stream (`f32le`, 48 kHz, stereo) on the default
/// output. COM must be initialized on the thread that opens and uses it.
pub(super) struct RenderStream {
    // Release the renderer and client before closing the event they use.
    pub(super) render: IAudioRenderClient,
    pub(super) client: IAudioClient,
    audio_ev: OwnedHandle,
    pub(super) buffer_frames: u32,
}

impl RenderStream {
    /// Only cues follow output changes. Keep endpoint ID queries off the
    /// music path, where an unavailable ID must not prevent playback.
    pub(super) fn open_for_cues() -> Result<(Self, String)> {
        let device = default_output()?;
        let id = output_id(&device)?;
        Ok((Self::open(&device)?, id))
    }

    fn open(device: &IMMDevice) -> Result<Self> {
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_IEEE_FLOAT,
            nChannels: PCM_CHANNELS,
            nSamplesPerSec: PCM_RATE,
            nAvgBytesPerSec: PCM_RATE * BYTES_PER_FRAME as u32,
            nBlockAlign: BYTES_PER_FRAME as u16,
            wBitsPerSample: 32,
            cbSize: 0,
        };
        // SAFETY: COM calls on live interfaces that stay on this thread.
        unsafe {
            let client: IAudioClient = device
                .Activate(CLSCTX_ALL, None)
                .context("Activate IAudioClient")?;
            let flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK
                | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
            client
                .Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    flags,
                    // Shared event-driven streams let the audio engine pick
                    // both the buffer duration and period (IAudioClient::Initialize).
                    0,
                    0,
                    &format,
                    None,
                )
                .context("IAudioClient::Initialize")?;
            let audio_ev = create_event(false)?;
            client
                .SetEventHandle(WinHandle(audio_ev.0))
                .context("SetEventHandle")?;
            let buffer_frames = client.GetBufferSize().context("GetBufferSize")?;
            let render: IAudioRenderClient = client
                .GetService()
                .context("GetService IAudioRenderClient")?;
            client.Start().context("IAudioClient::Start")?;
            Ok(Self {
                client,
                audio_ev,
                buffer_frames,
                render,
            })
        }
    }

    /// Event the device signals when it wants data.
    pub(super) fn event(&self) -> HANDLE {
        self.audio_ev.0
    }
}

fn default_output() -> Result<IMMDevice> {
    // SAFETY: plain COM activation and call, with COM initialized by the caller.
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                .context("MMDeviceEnumerator")?;
        enumerator
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .context("GetDefaultAudioEndpoint")
    }
}

fn output_id(device: &IMMDevice) -> Result<String> {
    // SAFETY: `GetId` returns a NUL-terminated string this function owns and
    // frees once, after copying it.
    unsafe {
        let raw = device.GetId().context("IMMDevice::GetId")?;
        let id = raw.to_string();
        CoTaskMemFree(Some(raw.as_ptr().cast()));
        id.context("IMMDevice::GetId")
    }
}

/// Endpoint id of the output Windows plays on now.
pub(super) fn default_output_id() -> Result<String> {
    output_id(&default_output()?)
}

fn pump_wasapi(
    reader: &mut impl Read,
    cancel_ev: HANDLE,
    gain: &GainControl,
    stop: &CancellationToken,
) -> Result<()> {
    pump_wasapi_with_ready(reader, cancel_ev, gain, stop, None)
}

fn pump_wasapi_with_ready(
    reader: &mut impl Read,
    cancel_ev: HANDLE,
    gain: &GainControl,
    stop: &CancellationToken,
    mut opened: Option<oneshot::Sender<Result<()>>>,
) -> Result<()> {
    let _com = Com::init();
    let stream = match default_output().and_then(|device| RenderStream::open(&device)) {
        Ok(ready) => {
            if let Some(tx) = opened.take() {
                tx.send(Ok(())).ok();
            }
            ready
        }
        Err(e) => {
            if let Some(tx) = opened.take() {
                tx.send(Err(anyhow!("{e:#}"))).ok();
            }
            return Err(e);
        }
    };
    let RenderStream {
        client,
        audio_ev,
        buffer_frames,
        render,
        ..
    } = &stream;
    let buffer_frames = *buffer_frames;
    // SAFETY: COM is initialized on this thread; interfaces stay on this thread.
    unsafe {
        let mut scratch = vec![0u8; buffer_frames as usize * BYTES_PER_FRAME];
        let handles = [audio_ev.0, cancel_ev];
        loop {
            let wait = WaitForMultipleObjects(2, handles.as_ptr(), 0, INFINITE);
            if wait != WAIT_OBJECT_0 || stop.is_cancelled() {
                break;
            }
            let padding = client.GetCurrentPadding().unwrap_or(buffer_frames);
            let avail = buffer_frames.saturating_sub(padding) as usize;
            if avail == 0 {
                continue;
            }
            let need = avail * BYTES_PER_FRAME;
            let Some(slice) = scratch.get_mut(..need) else {
                break;
            };
            let got = read_exact_or_eof(reader, slice);
            let frames = got / BYTES_PER_FRAME;
            if frames == 0 {
                break;
            }
            let ptr = render.GetBuffer(frames as u32).context("GetBuffer")?;
            let dst =
                std::slice::from_raw_parts_mut(ptr.cast::<f32>(), frames * PCM_CHANNELS as usize);
            let g = gain.get();
            for (sample, bytes) in dst.iter_mut().zip(scratch.chunks_exact(4)) {
                let raw = f32::from_le_bytes([
                    *bytes.first().unwrap_or(&0),
                    *bytes.get(1).unwrap_or(&0),
                    *bytes.get(2).unwrap_or(&0),
                    *bytes.get(3).unwrap_or(&0),
                ]);
                *sample = raw * g;
            }
            render.ReleaseBuffer(frames as u32, 0).ok();
            if got < need {
                break;
            }
        }
        client.Stop().ok();
    }
    Ok(())
}
