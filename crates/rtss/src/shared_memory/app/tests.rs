//! Independent byte offsets from RTSSSharedMemory.h. No Windows installation,
//! RTSS process, or shared memory objects are needed for these tests.
use super::*;

const BASE: usize = 64;
const SIZE: usize = 9232;
const PID: u32 = 17;

fn header() -> RtssSharedMemoryHeader {
    RtssSharedMemoryHeader {
        dw_signature: 0x5254_5353,
        dw_version: 0x0002_0014,
        dw_app_arr_offset: BASE as u32,
        dw_app_entry_size: SIZE as u32,
        dw_app_arr_size: 1,
        dw_osd_entry_size: 0,
        dw_osd_arr_offset: 0,
        dw_osd_arr_size: 0,
        dw_osd_frame: 0,
    }
}

struct Feed {
    header: RtssSharedMemoryHeader,
    words: Vec<u32>,
    reader: GameFrameReader,
}

impl Feed {
    fn new() -> Self {
        let mut feed = Self {
            header: header(),
            words: vec![0; SIZE / 4],
            reader: GameFrameReader::default(),
        };
        for (byte, value) in [
            (0, PID),
            (264, 7),
            (268, 1000),
            (272, 2000),
            (276, 60),
            (280, 16_667),
            (9224, 1920),
            (9228, 1080),
        ] {
            feed.put(byte, value);
        }
        feed
    }

    fn put(&mut self, byte: usize, value: u32) {
        self.words[byte / 4] = value;
    }

    fn sample(&mut self) -> RtssAppTelemetry {
        let size = self.header.dw_app_entry_size as usize;
        let pid = self.words[0];
        select(
            self.header,
            BASE + size,
            Some(pid),
            Some(&mut self.reader),
            |at| {
                assert!(at + 4 <= BASE + size && at.is_multiple_of(4));
                self.words[(at - BASE) / 4]
            },
        )
        .unwrap()
    }

    fn push(&mut self, n: usize, us: u32) {
        let pos = self.words[5020 / 4] as usize;
        for i in 0..n {
            self.put(924 + (pos + i) % 1024 * 4, us);
        }
        self.put(5020, ((pos + n) % 1024) as u32);
    }
}

#[test]
fn native_tenths_win_over_ring_only_during_live_measurement() {
    let mut feed = Feed::new();
    feed.put(284, 1);
    feed.put(288, 123);
    feed.put(300, 1);
    feed.put(9176, 325);
    let app = feed.sample();
    assert_eq!(app.fps_1_low, None);
    assert_eq!((app.resolution_w, app.resolution_h), (1920, 1080));
    assert_eq!(app.graphics_api, "D3D11");
    assert_eq!((app.fps, app.frametime_ms), (60., 16.667));
    feed.put(296, 99);
    feed.push(99, 20_000);
    assert_eq!(feed.sample().fps_1_low, None);
    feed.put(296, 100);
    feed.push(1, 20_000);
    assert_eq!(feed.sample().fps_1_low, Some(32.5));
    assert_eq!(feed.sample().fps_1_low, None); // frozen even though RECORD is set
    feed.put(296, 180);
    assert_eq!(feed.sample().fps_1_low, Some(32.5));
    feed.put(284, 0);
    feed.put(296, 240);
    assert_eq!(feed.sample().fps_1_low, None);
    feed.push(100, 20_000);
    assert_eq!(feed.sample().fps_1_low, Some(50.));
}

#[test]
fn ring_handles_wrap_warmup_and_only_the_latest_six_hundred_frames() {
    let mut feed = Feed::new();
    feed.header.dw_version = 0x0002_0005;
    feed.header.dw_app_entry_size = 5028;
    feed.put(5020, 981);
    assert_eq!(feed.sample().fps_1_low, None);
    feed.push(99, 16_667);
    assert_eq!(feed.sample().fps_1_low, None);
    feed.push(1, 40_000);
    assert_eq!(feed.sample().fps_1_low, Some(25.));
    for _ in 0..5 {
        feed.push(99, 16_667);
        feed.push(1, 40_000);
    }
    assert_eq!(feed.sample().fps_1_low, Some(25.));
    feed.push(600, 20_000);
    assert_eq!(feed.sample().fps_1_low, Some(50.));
    assert_eq!(feed.sample().fps_1_low, None);
    feed.push(1, 30_000);
    assert_eq!(feed.sample().fps_1_low, None);
}

#[test]
fn invalid_native_samples_fall_back_and_ring_gaps_require_fresh_frames() {
    let mut feed = Feed::new();
    feed.put(284, 1);
    feed.put(300, 1);
    feed.sample();
    for raw in [0, u32::MAX] {
        feed.put(9176, raw);
        feed.put(296, feed.words[296 / 4] + 100);
        feed.push(100, 10_000);
        assert_eq!(feed.sample().fps_1_low, Some(100.));
    }
    for bad in [0, 50, 5_000_000, u32::MAX] {
        feed.push(1, bad);
        feed.push(99, 20_000);
        assert_eq!(feed.sample().fps_1_low, None);
        feed.push(1, 20_000);
        assert_eq!(feed.sample().fps_1_low, Some(50.));
    }
}

#[test]
fn process_change_and_benchmark_restart_clear_old_frames() {
    let mut feed = Feed::new();
    feed.sample();
    for (field, value) in [(0, 19), (288, 1234), (296, 0)] {
        feed.put(296, 500);
        feed.push(100, 20_000);
        assert_eq!(feed.sample().fps_1_low, Some(50.));
        feed.put(field, value);
        feed.push(20, 10_000);
        assert_eq!(feed.sample().fps_1_low, None);
    }
}

#[test]
fn incompatible_or_short_entries_do_not_expose_optional_fields() {
    for (version, size) in [(4, SIZE), (12, SIZE), (20, 284), (20, 9176)] {
        let mut feed = Feed::new();
        feed.header.dw_version = 0x0002_0000 + version;
        feed.header.dw_app_entry_size = size as u32;
        feed.put(284, 1);
        feed.put(300, 1);
        feed.put(9176, 320);
        feed.sample();
        feed.put(296, 180);
        feed.push(100, 20_000);
        let app = feed.sample();
        assert_eq!(app.fps, 60.);
        assert_eq!(app.resolution_w, 0);
        let expected = (version >= 5 && size >= 5024).then_some(50.);
        assert_eq!(app.fps_1_low, expected);
    }
}

#[test]
fn native_hud_rejects_foreign_or_reused_slots_and_checks_array_bounds() {
    let mut feed = Feed::new();
    let words = |at| feed.words[(at - BASE) / 4];
    assert!(
        select(
            header(),
            BASE + SIZE,
            Some(99),
            Some(&mut feed.reader),
            words
        )
        .is_none()
    );
    assert_eq!(
        select(header(), BASE + SIZE, Some(99), None, words)
            .unwrap()
            .pid,
        PID
    );
    let pid_reads = std::cell::Cell::new(0);
    assert!(
        select(
            header(),
            BASE + SIZE,
            Some(PID),
            Some(&mut feed.reader),
            |at| {
                if at == BASE && pid_reads.replace(1) == 1 {
                    77
                } else {
                    words(at)
                }
            }
        )
        .is_none()
    );
    for (offset, stride) in [
        (64, 280),
        (65, 284),
        (64, 285),
        (64, 9236),
        (u32::MAX - 3, 284),
    ] {
        let mut hdr = header();
        hdr.dw_app_entry_size = stride;
        hdr.dw_app_arr_offset = offset;
        assert!(
            select(hdr, BASE + SIZE, Some(PID), None, |_| panic!(
                "invalid mapping read"
            ))
            .is_none()
        );
    }
}
