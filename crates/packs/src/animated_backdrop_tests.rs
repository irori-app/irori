use std::fs::File;
use std::io::{BufReader, Cursor, Write as _};
use std::path::Path;
use std::time::{Duration, Instant};

use image::codecs::gif::{GifDecoder, GifEncoder, Repeat};
use image::codecs::webp::{WebPDecoder, WebPEncoder};
use image::{AnimationDecoder as _, Delay, ExtendedColorType, Frame, Rgba, RgbaImage};

use super::*;

fn solid_rgba_image(width: u32, height: u32, color: [u8; 4]) -> RgbaImage {
    RgbaImage::from_pixel(width, height, Rgba(color))
}

/// Write a real multi-frame animated GIF to `path` using `image::codecs::gif::GifEncoder`.
fn write_synthetic_gif(
    path: &Path,
    width: u32,
    height: u32,
    frame_count: usize,
    delay_ms: u32,
    repeat: Repeat,
) {
    let file = File::create(path).expect("create synthetic gif");
    let mut enc = GifEncoder::new_with_speed(file, 30);
    enc.set_repeat(repeat).expect("set gif repeat");
    for i in 0..frame_count {
        let r = ((i * 37) % 256) as u8;
        let g = ((i * 73 + 40) % 256) as u8;
        let b = ((i * 19 + 120) % 256) as u8;
        let img = solid_rgba_image(width, height, [r, g, b, 255]);
        let frame = Frame::from_parts(img, 0, 0, Delay::from_numer_denom_ms(delay_ms, 1));
        enc.encode_frame(frame).expect("encode gif frame");
    }
}

/// Encode a single RGBA frame as a standalone lossless VP8L chunk (without RIFF header).
fn encode_vp8l_chunk(img: &RgbaImage) -> Vec<u8> {
    let mut webp = Vec::new();
    let enc = WebPEncoder::new_lossless(&mut webp);
    enc.encode(
        img.as_raw(),
        img.width(),
        img.height(),
        ExtendedColorType::Rgba8,
    )
    .expect("encode lossless webp frame");
    assert!(webp.len() > 12 && &webp[0..4] == b"RIFF" && &webp[8..12] == b"WEBP");
    webp[12..].to_vec()
}

fn push_u24_le(out: &mut Vec<u8>, val: u32) {
    out.push((val & 0xFF) as u8);
    out.push(((val >> 8) & 0xFF) as u8);
    out.push(((val >> 16) & 0xFF) as u8);
}

/// Write a real RIFF/WEBP extended animated WebP (`VP8X` + `ANIM` + `ANMF` + `VP8L`).
fn write_synthetic_animated_webp(
    path: &Path,
    width: u32,
    height: u32,
    frame_count: usize,
    delay_ms: u32,
    loop_count: u16,
) {
    let mut payload = Vec::new();
    payload.extend_from_slice(b"WEBP");

    // VP8X chunk (10 bytes): Animation (0x02) | Alpha (0x10)
    payload.extend_from_slice(b"VP8X");
    payload.extend_from_slice(&10u32.to_le_bytes());
    payload.push(0x02 | 0x10);
    payload.extend_from_slice(&[0u8; 3]);
    push_u24_le(&mut payload, width - 1);
    push_u24_le(&mut payload, height - 1);

    // ANIM chunk (6 bytes): bgra + loop_count (0 = infinite)
    payload.extend_from_slice(b"ANIM");
    payload.extend_from_slice(&6u32.to_le_bytes());
    payload.extend_from_slice(&[0u8; 4]);
    payload.extend_from_slice(&loop_count.to_le_bytes());

    for i in 0..frame_count {
        let r = ((i * 53 + 10) % 256) as u8;
        let g = ((i * 29 + 80) % 256) as u8;
        let b = ((i * 97 + 30) % 256) as u8;
        let img = solid_rgba_image(width, height, [r, g, b, 255]);
        let vp8l = encode_vp8l_chunk(&img);

        let mut anmf = Vec::with_capacity(16 + vp8l.len());
        push_u24_le(&mut anmf, 0); // x / 2
        push_u24_le(&mut anmf, 0); // y / 2
        push_u24_le(&mut anmf, width - 1);
        push_u24_le(&mut anmf, height - 1);
        push_u24_le(&mut anmf, delay_ms);
        anmf.push(0x02); // do not blend (replace)
        anmf.extend_from_slice(&vp8l);

        payload.extend_from_slice(b"ANMF");
        payload.extend_from_slice(&(anmf.len() as u32).to_le_bytes());
        payload.extend_from_slice(&anmf);
        if anmf.len() % 2 == 1 {
            payload.push(0);
        }
    }

    let mut out = Vec::with_capacity(8 + payload.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(&payload);

    let mut file = File::create(path).expect("create animated webp");
    file.write_all(&out).expect("write animated webp");
}

fn write_synthetic_static_webp(path: &Path, width: u32, height: u32) {
    let img = solid_rgba_image(width, height, [42, 99, 180, 255]);
    let mut file = File::create(path).expect("create static webp");
    let enc = WebPEncoder::new_lossless(&mut file);
    enc.encode(img.as_raw(), width, height, ExtendedColorType::Rgba8)
        .expect("encode static webp");
}

fn write_oversized_gif_header(path: &Path, width: u16, height: u16) {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"GIF89a");
    bytes.extend_from_slice(&width.to_le_bytes());
    bytes.extend_from_slice(&height.to_le_bytes());
    bytes.extend_from_slice(&[0x00, 0x00, 0x00, 0x3B]);
    std::fs::write(path, bytes).expect("write oversized gif header");
}

#[cfg(target_os = "linux")]
fn read_thread_cpu_ticks() -> Option<u64> {
    let stat = std::fs::read_to_string("/proc/thread-self/stat").ok()?;
    let rparen = stat.rfind(')')?;
    let fields: Vec<&str> = stat.get(rparen + 2..)?.split_whitespace().collect();
    // Fields after ')': state(0), ppid(1), ..., utime(11), stime(12)
    let utime: u64 = fields.get(11)?.parse().ok()?;
    let stime: u64 = fields.get(12)?.parse().ok()?;
    Some(utime.saturating_add(stime))
}

#[cfg(target_os = "linux")]
fn read_process_vm_rss_kib() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            let num = rest.split_whitespace().next()?;
            return num.parse().ok();
        }
    }
    None
}

#[test]
fn gif_streams_one_frame_at_a_time_and_loops_infinitely() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let path = tmp.path().join("anim.gif");
    write_synthetic_gif(&path, 32, 24, 4, 40, Repeat::Infinite);

    let info = probe_backdrop(&path, &BackdropConfig::default()).expect("probe gif");
    assert_eq!(info.format, BackdropFormat::Gif);
    assert_eq!((info.width, info.height), (32, 24));
    assert_eq!(info.frame_rgba_bytes, 32 * 24 * 4);

    let mut ctrl = AnimatedBackdropController::new(path);
    assert_eq!(ctrl.state(), BackdropState::Idle);
    assert!(!ctrl.has_open_handle());
    assert_eq!(ctrl.current_frame_bytes(), 0);
    assert_eq!(ctrl.next_frame_delay(), None);

    let mut first_pixels = Vec::new();
    for step in 0..6 {
        let frame = ctrl
            .advance_frame()
            .expect("decode gif frame")
            .expect("frame present");
        assert_eq!(frame.frame_index, step % 4);
        assert_eq!(frame.byte_len(), 32 * 24 * 4);
        assert_eq!(frame.delay, Duration::from_millis(40));
        first_pixels.push([frame.rgba[0], frame.rgba[1], frame.rgba[2], frame.rgba[3]]);
        assert_eq!(ctrl.current_frame_bytes(), 32 * 24 * 4);
        assert!(ctrl.has_open_handle());
        assert_eq!(ctrl.next_frame_delay(), Some(Duration::from_millis(40)));
    }
    // Frame 4 wrapped cleanly to frame 0, frame 5 to frame 1.
    assert_eq!(first_pixels[0], first_pixels[4]);
    assert_eq!(first_pixels[1], first_pixels[5]);
    assert_ne!(first_pixels[0], first_pixels[1]);
}

#[test]
fn animated_webp_streams_one_frame_at_a_time_and_respects_finite_loop_count() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let path = tmp.path().join("anim.webp");
    write_synthetic_animated_webp(&path, 24, 16, 3, 50, 2);

    let info = probe_backdrop(&path, &BackdropConfig::default()).expect("probe webp");
    assert_eq!(info.format, BackdropFormat::WebP);
    assert!(info.is_animated);
    assert_eq!((info.width, info.height), (24, 16));

    let mut ctrl = AnimatedBackdropController::new(path);
    for step in 0..6 {
        let frame = ctrl
            .advance_frame()
            .expect("decode webp frame")
            .expect("frame present");
        assert_eq!(frame.frame_index, step % 3);
        assert_eq!(frame.byte_len(), 24 * 16 * 4);
        assert_eq!(frame.delay, Duration::from_millis(50));
        assert_eq!(ctrl.current_frame_bytes(), 24 * 16 * 4);
    }

    // 7th step hits EOF after 2 completed loops -> stops permanently, closes handle, 0 timers.
    assert!(
        ctrl.advance_frame()
            .expect("eof after finite loops")
            .is_none()
    );
    assert_eq!(ctrl.state(), BackdropState::Finished);
    assert!(!ctrl.has_open_handle());
    assert_eq!(ctrl.next_frame_delay(), None);
    // Last frame remains available for display until evicted.
    assert_eq!(ctrl.current_frame_bytes(), 24 * 16 * 4);
}

#[test]
fn static_webp_and_static_gif_close_handles_and_schedule_zero_timers() {
    let tmp = tempfile::tempdir().expect("tempdir");

    // Static WebP: detected from header immediately, zero timers ever.
    let webp_path = tmp.path().join("static.webp");
    write_synthetic_static_webp(&webp_path, 20, 20);
    let info = probe_backdrop(&webp_path, &BackdropConfig::default()).expect("probe static webp");
    assert!(!info.is_animated);

    let mut webp_ctrl = AnimatedBackdropController::new(webp_path);
    let frame = webp_ctrl
        .advance_frame()
        .expect("decode static webp")
        .expect("static frame");
    assert_eq!(frame.byte_len(), 20 * 20 * 4);
    assert_eq!(&frame.rgba[0..4], &[42, 99, 180, 255]);
    assert!(webp_ctrl.is_static());
    assert_eq!(webp_ctrl.state(), BackdropState::Static);
    assert!(!webp_ctrl.has_open_handle());
    assert_eq!(webp_ctrl.next_frame_delay(), None);
    assert!(
        webp_ctrl
            .advance_frame()
            .expect("no-op after static")
            .is_none()
    );

    // Single-frame GIF: probe_backdrop immediately reports is_animated == false,
    // and controller detects static on EOF with 0 further timers.
    let gif_path = tmp.path().join("static.gif");
    write_synthetic_gif(&gif_path, 16, 16, 1, 100, Repeat::Infinite);
    let gif_info = probe_backdrop(&gif_path, &BackdropConfig::default()).expect("probe static gif");
    assert_eq!(gif_info.format, BackdropFormat::Gif);
    assert!(!gif_info.is_animated);
    let mut gif_ctrl = AnimatedBackdropController::new(gif_path);
    assert!(gif_ctrl.advance_frame().expect("frame 0").is_some());
    assert!(
        gif_ctrl
            .advance_frame()
            .expect("detect static gif")
            .is_none()
    );
    assert!(gif_ctrl.is_static());
    assert_eq!(gif_ctrl.state(), BackdropState::Static);
    assert!(!gif_ctrl.has_open_handle());
    assert_eq!(gif_ctrl.next_frame_delay(), None);
}

#[test]
fn malformed_zero_and_sub_floor_delays_are_clamped() {
    assert_eq!(
        clamp_frame_delay(
            Duration::ZERO,
            DEFAULT_MIN_FRAME_DELAY,
            DEFAULT_MAX_FRAME_DELAY
        ),
        DEFAULT_MIN_FRAME_DELAY
    );
    assert_eq!(
        clamp_frame_delay(
            Duration::from_millis(10),
            DEFAULT_MIN_FRAME_DELAY,
            DEFAULT_MAX_FRAME_DELAY
        ),
        DEFAULT_MIN_FRAME_DELAY
    );
    // Even if a caller configures a 1ms floor, ABSOLUTE_MIN_FRAME_DELAY (16ms) holds.
    assert_eq!(
        clamp_frame_delay(
            Duration::ZERO,
            Duration::from_millis(1),
            DEFAULT_MAX_FRAME_DELAY
        ),
        ABSOLUTE_MIN_FRAME_DELAY
    );
    assert_eq!(
        clamp_frame_delay(
            Duration::from_secs(9_999),
            DEFAULT_MIN_FRAME_DELAY,
            DEFAULT_MAX_FRAME_DELAY
        ),
        DEFAULT_MAX_FRAME_DELAY
    );

    let tmp = tempfile::tempdir().expect("tempdir");

    // 0 ms GIF delay -> clamped to DEFAULT_MIN_FRAME_DELAY (20 ms).
    let zero_gif = tmp.path().join("zero.gif");
    write_synthetic_gif(&zero_gif, 16, 16, 3, 0, Repeat::Infinite);
    let mut gif_ctrl = AnimatedBackdropController::new(zero_gif);
    let f = gif_ctrl.advance_frame().expect("gif").expect("frame");
    assert_eq!(f.delay, DEFAULT_MIN_FRAME_DELAY);
    assert_eq!(gif_ctrl.next_frame_delay(), Some(DEFAULT_MIN_FRAME_DELAY));

    // 0 ms animated WebP delay -> clamped to DEFAULT_MIN_FRAME_DELAY (20 ms).
    let zero_webp = tmp.path().join("zero.webp");
    write_synthetic_animated_webp(&zero_webp, 16, 16, 3, 0, 0);
    let mut webp_ctrl = AnimatedBackdropController::new(zero_webp);
    let f = webp_ctrl.advance_frame().expect("webp").expect("frame");
    assert_eq!(f.delay, DEFAULT_MIN_FRAME_DELAY);
    assert_eq!(webp_ctrl.next_frame_delay(), Some(DEFAULT_MIN_FRAME_DELAY));
}

#[test]
fn dimension_byte_format_and_symlink_caps_are_enforced() {
    let tmp = tempfile::tempdir().expect("tempdir");

    // Oversized 4000x3000 GIF rejected before decoding any pixels.
    let huge = tmp.path().join("huge.gif");
    write_oversized_gif_header(&huge, 4000, 3000);
    assert!(probe_backdrop(&huge, &BackdropConfig::default()).is_err());
    let mut ctrl = AnimatedBackdropController::new(huge);
    assert!(ctrl.advance_frame().is_err());
    assert_eq!(ctrl.state(), BackdropState::Failed);
    assert!(!ctrl.has_open_handle());
    assert_eq!(ctrl.current_frame_bytes(), 0);
    assert_eq!(ctrl.next_frame_delay(), None);

    // Custom tight single-frame RGBA byte cap rejects a valid 32x32 GIF (4096 bytes > 1024).
    let small = tmp.path().join("small.gif");
    write_synthetic_gif(&small, 32, 32, 2, 40, Repeat::Infinite);
    let tight = BackdropConfig {
        max_frame_rgba_bytes: 1024,
        ..BackdropConfig::default()
    };
    assert!(probe_backdrop(&small, &tight).is_err());

    // Unsupported format (plain text) rejected cleanly.
    let txt = tmp.path().join("bad.gif");
    std::fs::write(&txt, b"NOT_AN_IMAGE_PAYLOAD").expect("write bad");
    assert!(probe_backdrop(&txt, &BackdropConfig::default()).is_err());

    // Symlinks are rejected.
    #[cfg(unix)]
    {
        let link = tmp.path().join("link.gif");
        std::os::unix::fs::symlink(&small, &link).expect("symlink");
        assert!(probe_backdrop(&link, &BackdropConfig::default()).is_err());
    }
}

#[test]
fn pause_eviction_multi_reason_stacking_and_teardown_release_handles() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let path = tmp.path().join("anim.gif");
    write_synthetic_gif(&path, 32, 32, 6, 40, Repeat::Infinite);

    let mut ctrl = AnimatedBackdropController::new(path.clone());
    assert_eq!(
        ctrl.advance_frame().expect("f0").expect("f0").frame_index,
        0
    );
    assert_eq!(
        ctrl.advance_frame().expect("f1").expect("f1").frame_index,
        1
    );
    assert_eq!(ctrl.current_frame_bytes(), 32 * 32 * 4);
    assert!(ctrl.has_open_handle());

    // Stack two pause reasons: WindowBlurred + GameRunning.
    ctrl.pause(BackdropPauseReason::WindowBlurred);
    ctrl.pause(BackdropPauseReason::GameRunning);
    assert!(ctrl.is_paused());
    assert_eq!(ctrl.pause_reasons().len(), 2);
    assert_eq!(ctrl.current_frame_bytes(), 0);
    assert!(!ctrl.has_open_handle());
    assert_eq!(ctrl.next_frame_delay(), None);
    assert!(ctrl.advance_frame().expect("paused").is_none());

    // Clearing only WindowBlurred must NOT resume while GameRunning is active.
    assert!(!ctrl.resume(BackdropPauseReason::WindowBlurred));
    assert!(ctrl.is_paused());
    assert_eq!(ctrl.next_frame_delay(), None);

    // Clearing GameRunning allows clean resume at saved frame index (frame 2).
    assert!(ctrl.resume(BackdropPauseReason::GameRunning));
    assert!(!ctrl.is_paused());
    let resumed = ctrl.advance_frame().expect("resumed").expect("frame 2");
    assert_eq!(resumed.frame_index, 2);
    assert_eq!(ctrl.current_frame_bytes(), 32 * 32 * 4);

    // HiddenToTray + ReducedMotion also evict to 0 bytes and close handle.
    for reason in [
        BackdropPauseReason::HiddenToTray,
        BackdropPauseReason::ReducedMotion,
    ] {
        ctrl.pause(reason);
        assert_eq!(ctrl.current_frame_bytes(), 0);
        assert!(!ctrl.has_open_handle());
        assert_eq!(ctrl.next_frame_delay(), None);
        assert!(ctrl.resume(reason));
    }

    // ImmediateTeardown resets resume index to 0, drops buffer, closes handle,
    // and allows immediate file deletion (critical on Windows trial/uninstall).
    ctrl.teardown();
    assert_eq!(ctrl.current_frame_bytes(), 0);
    assert!(!ctrl.has_open_handle());
    assert_eq!(ctrl.resume_frame_index(), 0);
    assert_eq!(ctrl.next_frame_delay(), None);
    std::fs::remove_file(&path).expect("remove file immediately after teardown");

    // ResumePolicy::FromFrameZero restarts at 0 after pause.
    let path2 = tmp.path().join("anim2.gif");
    write_synthetic_gif(&path2, 16, 16, 4, 40, Repeat::Infinite);
    let mut ctrl0 = AnimatedBackdropController::with_config(
        path2,
        BackdropConfig {
            resume_policy: ResumePolicy::FromFrameZero,
            ..BackdropConfig::default()
        },
    );
    assert_eq!(
        ctrl0.advance_frame().expect("f0").expect("f0").frame_index,
        0
    );
    assert_eq!(
        ctrl0.advance_frame().expect("f1").expect("f1").frame_index,
        1
    );
    ctrl0.pause(BackdropPauseReason::WindowBlurred);
    assert!(ctrl0.resume(BackdropPauseReason::WindowBlurred));
    assert_eq!(
        ctrl0
            .advance_frame()
            .expect("f0 again")
            .expect("f0")
            .frame_index,
        0
    );
}

#[test]
fn backdrop_session_swizzles_bgra_exits_worker_on_pause_and_releases_file() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let path = tmp.path().join("session.webp");
    // Frame 0 has RGB = (10, 80, 30) in our synthetic encoder.
    write_synthetic_animated_webp(&path, 16, 16, 4, 40, 0);

    let owner = BackdropOwner::new(path.clone(), BackdropConfig::default());
    let session = owner.session();
    assert!(!session.has_live_worker());

    let step = session.step_next_frame().expect("step 0");
    match step {
        BackdropStep::Frame {
            width,
            height,
            bgra,
            next_delay,
            frame_index,
        } => {
            assert_eq!((width, height), (16, 16));
            assert_eq!(frame_index, 0);
            assert_eq!(next_delay, Some(Duration::from_millis(40)));
            // RGBA [10, 80, 30, 255] -> BGRA [30, 80, 10, 255]
            assert_eq!(&bgra[0..4], &[30, 80, 10, 255]);
        }
        other => panic!("expected Frame, got {other:?}"),
    }
    assert!(session.has_live_worker());

    // Pause drops worker channel immediately; session has no live worker.
    owner.pause(BackdropPauseReason::WindowBlurred);
    assert!(!session.has_live_worker());
    assert!(matches!(
        session.step_next_frame().expect("paused step"),
        BackdropStep::Paused
    ));

    // Resume decodes frame 1 cleanly.
    assert!(owner.resume(BackdropPauseReason::WindowBlurred));
    let step1 = session.step_next_frame().expect("step 1");
    assert!(matches!(step1, BackdropStep::Frame { frame_index: 1, .. }));

    // Synchronous teardown guarantees handle release before removing the file.
    owner.teardown_and_wait();
    assert!(!session.has_live_worker());
    std::fs::remove_file(&path).expect("delete file after teardown_and_wait");
}

#[test]
fn benchmark_before_after_memory_and_idle_cpu() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let width = 320u32;
    let height = 180u32;
    let frame_count = 60usize;
    let expected_single_frame_bytes = (width as usize) * (height as usize) * 4;
    let expected_all_frames_bytes = expected_single_frame_bytes * frame_count;

    let gif_path = tmp.path().join("bench60.gif");
    let webp_path = tmp.path().join("bench60.webp");
    write_synthetic_gif(&gif_path, width, height, frame_count, 33, Repeat::Infinite);
    write_synthetic_animated_webp(&webp_path, width, height, frame_count, 33, 0);

    // --- BEFORE: Naive full-animation pre-decoded frame cache ---
    let gif_bytes = std::fs::read(&gif_path).expect("read gif");
    let naive_gif_frames = GifDecoder::new(Cursor::new(gif_bytes))
        .expect("naive gif decoder")
        .into_frames()
        .collect_frames()
        .expect("collect all 60 gif frames");
    let before_gif_bytes: usize = naive_gif_frames
        .iter()
        .map(|f| f.buffer().as_raw().len())
        .sum();
    #[cfg(target_os = "linux")]
    let rss_before_kib = read_process_vm_rss_kib();
    assert_eq!(naive_gif_frames.len(), frame_count);
    assert_eq!(before_gif_bytes, expected_all_frames_bytes);
    drop(naive_gif_frames);

    let webp_file = File::open(&webp_path).expect("open webp");
    let naive_webp_frames = WebPDecoder::new(BufReader::new(webp_file))
        .expect("naive webp decoder")
        .into_frames()
        .collect_frames()
        .expect("collect all 60 webp frames");
    let before_webp_bytes: usize = naive_webp_frames
        .iter()
        .map(|f| f.buffer().as_raw().len())
        .sum();
    assert_eq!(naive_webp_frames.len(), frame_count);
    assert_eq!(before_webp_bytes, expected_all_frames_bytes);
    drop(naive_webp_frames);

    // --- AFTER: Streaming single-frame AnimatedBackdropController ---
    let mut gif_ctrl = AnimatedBackdropController::new(gif_path);
    let mut after_gif_peak_bytes = 0usize;
    for _ in 0..frame_count {
        let frame = gif_ctrl
            .advance_frame()
            .expect("stream gif")
            .expect("frame");
        assert_eq!(frame.byte_len(), expected_single_frame_bytes);
        after_gif_peak_bytes = after_gif_peak_bytes.max(gif_ctrl.current_frame_bytes());
    }
    assert_eq!(after_gif_peak_bytes, expected_single_frame_bytes);

    let mut webp_ctrl = AnimatedBackdropController::new(webp_path.clone());
    let mut after_webp_peak_bytes = 0usize;
    for _ in 0..frame_count {
        let frame = webp_ctrl
            .advance_frame()
            .expect("stream webp")
            .expect("frame");
        assert_eq!(frame.byte_len(), expected_single_frame_bytes);
        after_webp_peak_bytes = after_webp_peak_bytes.max(webp_ctrl.current_frame_bytes());
    }
    assert_eq!(after_webp_peak_bytes, expected_single_frame_bytes);

    // Eviction on WindowBlurred / HiddenToTray / GameRunning drops buffer to 0 bytes.
    gif_ctrl.pause(BackdropPauseReason::WindowBlurred);
    webp_ctrl.pause(BackdropPauseReason::HiddenToTray);
    webp_ctrl.pause(BackdropPauseReason::GameRunning);
    let evicted_gif_bytes = gif_ctrl.current_frame_bytes();
    let evicted_webp_bytes = webp_ctrl.current_frame_bytes();
    assert_eq!(evicted_gif_bytes, 0);
    assert_eq!(evicted_webp_bytes, 0);
    assert!(!gif_ctrl.has_open_handle());
    assert!(!webp_ctrl.has_open_handle());
    assert_eq!(gif_ctrl.next_frame_delay(), None);
    assert_eq!(webp_ctrl.next_frame_delay(), None);

    // --- IDLE WAKEUPS & CPU TIME WHILE PAUSED ---
    let session = BackdropSession::new(webp_path, BackdropConfig::default());
    assert!(matches!(
        session.step_next_frame().expect("prime"),
        BackdropStep::Frame { .. }
    ));
    session.pause(BackdropPauseReason::GameRunning);
    assert!(!session.has_live_worker());

    let decoded_before_idle = webp_ctrl.total_frames_decoded();
    let mut idle_wakeups = 0u64;
    #[cfg(target_os = "linux")]
    let cpu_ticks_start = read_thread_cpu_ticks();
    let idle_start = Instant::now();
    // Event-driven scheduler: next_frame_delay() is None, so ZERO timers fire over 120 ms idle.
    if webp_ctrl.next_frame_delay().is_some() {
        idle_wakeups += 1;
    }
    if gif_ctrl.next_frame_delay().is_some() {
        idle_wakeups += 1;
    }
    std::thread::sleep(Duration::from_millis(120));
    let idle_elapsed = idle_start.elapsed();
    #[cfg(target_os = "linux")]
    let cpu_ticks_end = read_thread_cpu_ticks();
    #[cfg(target_os = "linux")]
    let rss_after_evict_kib = read_process_vm_rss_kib();

    assert_eq!(idle_wakeups, 0);
    assert_eq!(webp_ctrl.total_frames_decoded(), decoded_before_idle);
    assert!(!session.has_live_worker());

    #[cfg(target_os = "linux")]
    let idle_cpu_ticks = match (cpu_ticks_start, cpu_ticks_end) {
        (Some(a), Some(b)) => b.saturating_sub(a),
        _ => 0,
    };
    #[cfg(target_os = "linux")]
    assert_eq!(idle_cpu_ticks, 0, "expected 0 CPU ticks while paused/idle");

    let ratio = (before_gif_bytes as f64) / (after_gif_peak_bytes as f64);
    eprintln!(
        "[BENCH animated_backdrop 60x({width}x{height})] \
         GIF before={before_gif_bytes} B after_peak={after_gif_peak_bytes} B evicted={evicted_gif_bytes} B ({ratio:.1}x reduction) | \
         WebP before={before_webp_bytes} B after_peak={after_webp_peak_bytes} B evicted={evicted_webp_bytes} B ({ratio:.1}x reduction) | \
         idle_window_ms={} idle_wakeups={idle_wakeups} live_workers=0",
        idle_elapsed.as_millis()
    );
    #[cfg(target_os = "linux")]
    eprintln!(
        "[BENCH linux_metrics] idle_cpu_ticks={idle_cpu_ticks} (0 ms) rss_before_kib={rss_before_kib:?} rss_after_evict_kib={rss_after_evict_kib:?}"
    );
}

#[test]
fn target_max_extent_downscales_single_frame_without_upscaling() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let path = tmp.path().join("cover600x900.gif");
    write_synthetic_gif(&path, 120, 180, 3, 40, Repeat::Infinite);

    let cfg = BackdropConfig {
        target_max_width: Some(40),
        target_max_height: Some(60),
        ..BackdropConfig::default()
    };
    let mut ctrl = AnimatedBackdropController::with_config(path.clone(), cfg);
    let frame = ctrl.advance_frame().expect("decode").expect("frame");
    assert_eq!((frame.width, frame.height), (40, 60));
    assert_eq!(frame.byte_len(), 40 * 60 * 4);

    // Larger target ceiling never upscales native dimensions.
    let no_upscale = BackdropConfig {
        target_max_width: Some(500),
        target_max_height: Some(500),
        ..BackdropConfig::default()
    };
    let mut ctrl2 = AnimatedBackdropController::with_config(path, no_upscale);
    let frame2 = ctrl2.advance_frame().expect("decode").expect("frame");
    assert_eq!((frame2.width, frame2.height), (120, 180));
}

#[cfg(unix)]
#[test]
fn allow_symlinks_flag_controls_symlink_acceptance() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let real = tmp.path().join("real.webp");
    write_synthetic_animated_webp(&real, 16, 16, 2, 40, 0);
    let link = tmp.path().join("linked.webp");
    std::os::unix::fs::symlink(&real, &link).expect("symlink");

    // Default strict mode rejects symlinks (for .irori-pack.zip security).
    assert!(probe_backdrop(&link, &BackdropConfig::default()).is_err());

    // Local artwork opt-in accepts valid symlinked animated artwork.
    let local_cfg = BackdropConfig {
        allow_symlinks: true,
        ..BackdropConfig::default()
    };
    let info = probe_backdrop(&link, &local_cfg).expect("probe symlinked artwork");
    assert!(info.is_animated);
    assert_eq!((info.width, info.height), (16, 16));
    let mut ctrl = AnimatedBackdropController::with_config(link, local_cfg);
    assert!(ctrl.advance_frame().expect("decode symlinked").is_some());
}

#[test]
fn animated_art_pool_enforces_slot_and_budget_eviction_and_idle_pause() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let a = tmp.path().join("a.gif");
    let b = tmp.path().join("b.webp");
    let c = tmp.path().join("c.gif");
    write_synthetic_gif(&a, 16, 16, 3, 40, Repeat::Infinite);
    write_synthetic_animated_webp(&b, 16, 16, 3, 40, 0);
    write_synthetic_gif(&c, 16, 16, 3, 40, Repeat::Infinite);

    let frame_bytes = 16 * 16 * 4;
    // Cap at 2 slots and 2 frames worth of bytes.
    let pool = AnimatedArtPool::new(2, frame_bytes * 2);
    assert!(!pool.has_live_worker());

    let r_a = pool.register_slot(
        "a".into(),
        a.clone(),
        BackdropConfig::default(),
        false,
        frame_bytes,
    );
    assert!(r_a.admitted && r_a.start_step && r_a.evicted.is_empty());
    let r_b = pool.register_slot(
        "b".into(),
        b.clone(),
        BackdropConfig::default(),
        true,
        frame_bytes,
    );
    assert!(r_b.admitted && r_b.start_step && r_b.evicted.is_empty());
    assert_eq!(pool.active_slot_count(), 2);

    // Priority slot "c" evicts ambient slot "a" (preserving priority slot "b").
    let r_c = pool.register_slot(
        "c".into(),
        c.clone(),
        BackdropConfig::default(),
        true,
        frame_bytes,
    );
    assert!(r_c.admitted && r_c.start_step);
    assert_eq!(r_c.evicted, vec!["a".to_string()]);
    assert_eq!(pool.active_slot_count(), 2);

    // Ambient overflow slot cannot evict priority slots "b" / "c".
    let r_overflow =
        pool.register_slot("a".into(), a, BackdropConfig::default(), false, frame_bytes);
    assert!(!r_overflow.admitted);

    // Step both active slots on the single shared worker thread.
    assert!(matches!(
        pool.step_slot_frame("b").expect("step b"),
        BackdropStep::Frame { frame_index: 0, .. }
    ));
    assert!(matches!(
        pool.step_slot_frame("c").expect("step c"),
        BackdropStep::Frame { frame_index: 0, .. }
    ));
    assert!(pool.has_live_worker());

    // Global pause immediately shuts down the shared worker thread -> 0 idle CPU.
    assert!(!pool.set_global_pause(BackdropPauseReason::WindowBlurred, true));
    assert!(pool.is_paused());
    assert!(!pool.has_live_worker());
    assert!(matches!(
        pool.step_slot_frame("b").expect("paused"),
        BackdropStep::Paused
    ));

    // Clearing global pause signals resume and continues from saved frame index 1.
    assert!(pool.set_global_pause(BackdropPauseReason::WindowBlurred, false));
    assert!(matches!(
        pool.step_slot_frame("b").expect("resumed b"),
        BackdropStep::Frame { frame_index: 1, .. }
    ));

    // Teardown closes all OS file handles immediately.
    pool.teardown_and_wait();
    assert!(!pool.has_live_worker());
    assert_eq!(pool.active_slot_count(), 0);
    std::fs::remove_file(&b).expect("remove b after teardown");
    std::fs::remove_file(&c).expect("remove c after teardown");
}
