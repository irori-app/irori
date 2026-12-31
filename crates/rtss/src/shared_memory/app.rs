//! Versioned RTSSSharedMemory.h v2 app entries. Use the layout for offsets
//! only. Never copy the entire entry or borrow a slice of the live mapping.
use super::{RtssAppTelemetry, RtssSharedMemoryHeader, decode_rtss_api_label};
use std::mem::offset_of;

// Windows LARGE_INTEGER is aligned to eight bytes in the SDK's default packing.
#[repr(C, align(8))]
struct LargeInteger([u32; 2]);

#[repr(C)]
struct AppEntry {
    dw_process_id: u32,
    sz_name: [u8; 260],
    dw_flags: u32,
    dw_time0: u32,
    dw_time1: u32,
    dw_frames: u32,
    dw_frame_time: u32,
    dw_stat_flags: u32,
    dw_stat_time0: u32,
    dw_stat_time1: u32,
    dw_stat_frames: u32,
    dw_stat_count: u32,
    dw_stat_framerate_min: u32,
    dw_stat_framerate_avg: u32,
    dw_stat_framerate_max: u32,
    dw_osd_x: u32,
    dw_osd_y: u32,
    dw_osd_pixel: u32,
    dw_osd_color: u32,
    dw_osd_frame: u32,
    dw_screen_capture_flags: u32,
    sz_screen_capture_path: [u8; 260],
    dw_osd_bgnd_color: u32,
    dw_video_capture_flags: u32,
    sz_video_capture_path: [u8; 260],
    dw_video_framerate: u32,
    dw_video_framesize: u32,
    dw_video_format: u32,
    dw_video_quality: u32,
    dw_video_capture_threads: u32,
    dw_screen_capture_quality: u32,
    dw_screen_capture_threads: u32,
    dw_audio_capture_flags: u32,
    dw_video_capture_flags_ex: u32,
    dw_audio_capture_flags2: u32,
    dw_stat_frame_time_min: u32,
    dw_stat_frame_time_avg: u32,
    dw_stat_frame_time_max: u32,
    dw_stat_frame_time_count: u32,
    dw_stat_frame_time_buf: [u32; 1024],
    dw_stat_frame_time_buf_pos: u32,
    dw_stat_frame_time_buf_framerate: u32,
    qw_audio_capture_ptt_event_push: LargeInteger,
    qw_audio_capture_ptt_event_release: LargeInteger,
    qw_audio_capture_ptt_event_push2: LargeInteger,
    qw_audio_capture_ptt_event_release2: LargeInteger,
    dw_prerecord_size_limit: u32,
    dw_prerecord_time_limit: u32,
    // v2.13
    qw_stat_total_time: LargeInteger,
    dw_stat_frame_time_low_buf: [u32; 1024],
    dw_stat_framerate_1_low: u32,
    dw_stat_framerate_0_1_low: u32,
    // v2.17 through v2.19
    dw_low_buf_positions: [u32; 2],
    dw_process_perf_counters: [u32; 5],
    qw_latency_marker_present_timestamp: LargeInteger,
    // v2.20
    dw_resolution_x: u32,
    dw_resolution_y: u32,
}

const CAPACITY: usize = 1024;
const WINDOW: usize = 600;
const WARMUP: usize = 100;
const RECORD: u32 = 1;

#[derive(Clone, Copy)]
struct Progress {
    pid: u32,
    start: u32,
    recording: bool,
    frames: u32,
    position: u32,
}

/// One reader per game launch. The RTSS ring itself holds the last 600 frames,
/// so only a cursor and a count of observed frames are needed between ticks.
#[derive(Default)]
pub struct GameFrameReader {
    previous: Option<Progress>,
    observed: usize,
}

impl GameFrameReader {
    #[cfg(windows)]
    pub fn read(&mut self, pid: u32) -> Option<RtssAppTelemetry> {
        let app = super::read_app(Some(pid), Some(self));
        if app.is_none() {
            *self = Self::default();
        }
        app
    }

    fn low(
        &mut self,
        now: Progress,
        native: Option<u32>,
        read: impl Fn(usize) -> u32,
    ) -> Option<f32> {
        let previous = self.previous.replace(now);
        let Some(last) = previous.filter(|p| {
            now.pid == p.pid
                && now.start == p.start
                && now.recording == p.recording
                && now.frames >= p.frames
        }) else {
            self.observed = 0;
            return None;
        };

        // Positions are circular. The frame-time count can be reset by other
        // clients and does not tell us how much of the ring we have observed.
        let delta = now.position.wrapping_sub(last.position) as usize % CAPACITY;
        self.observed = if delta == 0 {
            0
        } else {
            (self.observed + delta).min(WINDOW)
        };

        // RTSS keeps the last benchmark values after recording stops. Only
        // accept native tenths of an FPS while the benchmark itself advances.
        if now.recording
            && now.frames > last.frames
            && now.frames >= WARMUP as u32
            && let Some(tenths @ 1..=200_000) = native
        {
            return Some(tenths as f32 / 10.);
        }
        if self.observed < WARMUP {
            return None;
        }

        // Read backward from the write cursor. Stop at a gap rather than
        // joining two unrelated stretches of frame history.
        let mut times = [0_f32; WINDOW];
        let mut valid = 0;
        for (i, time) in times.iter_mut().take(self.observed).enumerate() {
            let slot = (now.position as usize).wrapping_sub(i + 1) % CAPACITY;
            let us = read(offset_of!(AppEntry, dw_stat_frame_time_buf) + slot * 4);
            if !(51..5_000_000).contains(&us) {
                break;
            }
            *time = us as f32 / 1000.;
            valid += 1;
        }
        self.observed = valid;
        if valid < WARMUP {
            return None;
        }
        irori_runtime::hud::rtss_osd::compute_frametime_stats(times.get(..valid)?)
            .map(|stats| stats.low_1_fps)
    }
}

/// Select the exact PID for the native HUD. The external OSD retains its
/// "last active app" fallback and never polls the frame-time ring.
pub(super) fn select(
    hdr: RtssSharedMemoryHeader,
    mapped_size: usize,
    wanted: Option<u32>,
    tracker: Option<&mut GameFrameReader>,
    word: impl Fn(usize) -> u32,
) -> Option<RtssAppTelemetry> {
    let count = hdr.dw_app_arr_size.min(256) as usize;
    let stride = hdr.dw_app_entry_size as usize;
    let start = hdr.dw_app_arr_offset as usize;
    if hdr.dw_version >> 16 != 2
        || !start.is_multiple_of(4)
        || !stride.is_multiple_of(4)
        || start < size_of::<RtssSharedMemoryHeader>()
        || stride < offset_of!(AppEntry, dw_frame_time) + 4
        || start.checked_add(count.checked_mul(stride)?)? > mapped_size
    {
        return None;
    }
    let mut selected = None;
    let mut best_time = 0;
    for index in 0..count {
        let base = start + index * stride;
        let pid = word(base);
        if pid == 0 {
            continue;
        }
        if Some(pid) == wanted {
            selected = Some((base, pid));
            break;
        }
        if tracker.is_none() {
            let time = word(base + offset_of!(AppEntry, dw_time1));
            if time >= best_time {
                selected = Some((base, pid));
                best_time = time;
            }
        }
    }
    let (base, pid) = selected?;
    let read = |field| word(base + field);
    let supports = |minor: u32, last_field: usize| {
        hdr.dw_version >= 0x0002_0000 + minor && stride >= last_field + 4
    };
    let ft_ms = read(offset_of!(AppEntry, dw_frame_time)) as f32 / 1000.;
    let elapsed =
        read(offset_of!(AppEntry, dw_time1)).saturating_sub(read(offset_of!(AppEntry, dw_time0)));
    let frames = read(offset_of!(AppEntry, dw_frames));
    let fps = if elapsed > 0 && frames > 0 {
        frames as f32 * 1000. / elapsed as f32
    } else if ft_ms > 0.05 {
        1000. / ft_ms
    } else {
        0.
    };
    let mut app = RtssAppTelemetry {
        pid,
        fps,
        frametime_ms: ft_ms,
        graphics_api: decode_rtss_api_label(read(offset_of!(AppEntry, dw_flags))).to_string(),
        ..Default::default()
    };
    if supports(20, offset_of!(AppEntry, dw_resolution_y)) {
        app.resolution_w = read(offset_of!(AppEntry, dw_resolution_x));
        app.resolution_h = read(offset_of!(AppEntry, dw_resolution_y));
    }

    if let Some(tracker) = tracker {
        if supports(5, offset_of!(AppEntry, dw_stat_frame_time_buf_pos)) && fps > 0. && ft_ms > 0. {
            let progress = Progress {
                pid,
                start: read(offset_of!(AppEntry, dw_stat_time0)),
                recording: read(offset_of!(AppEntry, dw_stat_flags)) & RECORD != 0,
                frames: read(offset_of!(AppEntry, dw_stat_frames)),
                position: read(offset_of!(AppEntry, dw_stat_frame_time_buf_pos)),
            };
            let native = (supports(13, offset_of!(AppEntry, dw_stat_framerate_1_low))
                && read(offset_of!(AppEntry, dw_stat_count)) > 0)
                .then(|| read(offset_of!(AppEntry, dw_stat_framerate_1_low)));
            let low = tracker.low(progress, native, read);
            if read(offset_of!(AppEntry, dw_stat_time0)) == progress.start
                && (read(offset_of!(AppEntry, dw_stat_flags)) & RECORD != 0) == progress.recording
            {
                app.fps_1_low = low;
            } else {
                *tracker = GameFrameReader::default();
            }
        } else {
            *tracker = GameFrameReader::default();
        }
    }
    // Discard a slot reassigned to another process while it was being read.
    (word(base) == pid).then_some(app)
}

#[cfg(test)]
mod tests;
