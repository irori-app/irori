use super::*;

#[test]
fn rejects_remote_urls_and_unknown_extensions() {
    assert!(validate_local_path(Path::new("https://cdn/x.mp4"), true).is_err());
    assert!(validate_local_path(Path::new("/tmp/x.exe"), true).is_err());
    assert!(validate_local_path(Path::new("/tmp/x.mp4"), true).is_ok());
    assert!(validate_local_path(Path::new("/tmp/song.flac"), false).is_ok());
    assert!(validate_local_path(Path::new("/tmp/song.aac"), false).is_ok());
}

#[test]
fn omits_stream_loop_when_resuming_from_offset() {
    let req = LocalMediaRequest {
        video_path: None,
        audio_path: Some("/tmp/wii.mp3".into()),
        width: 0,
        start: Duration::from_secs(42),
        volume: Some(0.4),
        loop_single: true,
        fade_in_ms: 600,
        prewarm_silence_ms: 0,
    };
    let args: Vec<String> = build_args(&req, None, false, Some(AudioTarget::Device("pulse")))
        .into_iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert!(!args.contains(&"-stream_loop".into()));
    assert!(args.contains(&"-ss".into()));
    assert!(args.contains(&"-vn".into()));
    assert!(args.iter().any(|a| a.contains("afade=t=in:st=0:d=0.600")));
}

#[test]
fn pairs_video_with_separate_theme_audio_ignoring_embedded() {
    let req = LocalMediaRequest {
        video_path: Some("/tmp/clip.mp4".into()),
        audio_path: Some("/tmp/ost.ogg".into()),
        width: 1280,
        start: Duration::ZERO,
        volume: Some(0.5),
        loop_single: true,
        fade_in_ms: 600,
        prewarm_silence_ms: 0,
    };
    let args: Vec<String> = build_args(
        &req,
        Some((1280, 720)),
        false,
        Some(AudioTarget::Device("pulse")),
    )
    .into_iter()
    .map(|a| a.to_string_lossy().into_owned())
    .collect();
    assert!(args.contains(&"0:v:0".into()));
    assert!(args.contains(&"1:a:0".into()));
    assert!(!args.contains(&"0:a:0".into()));
    assert!(args.contains(&"-stream_loop".into()));
    assert!(args.contains(&"file:/tmp/clip.mp4".into()));
    assert!(args.contains(&"file:/tmp/ost.ogg".into()));
    assert!(
        args.iter()
            .any(|a| a == "scale=1280:720:flags=bilinear,setsar=1,fps=30")
    );
    assert!(!args.contains(&"-y".into()));
}

#[cfg(windows)]
#[test]
fn windows_named_pipe_audio_passes_overwrite_flag_only_for_named_pipes() {
    let pipe = r"\\.\pipe\irori-audio-99-7";
    let video_req = LocalMediaRequest {
        video_path: Some(r"C:\clips\kh.mp4".into()),
        audio_path: None,
        width: 1280,
        start: Duration::ZERO,
        volume: Some(0.5),
        loop_single: true,
        fade_in_ms: 600,
        prewarm_silence_ms: 0,
    };
    let args: Vec<String> = build_args(
        &video_req,
        Some((1280, 720)),
        false,
        Some(AudioTarget::Pcm(pipe)),
    )
    .into_iter()
    .map(|a| a.to_string_lossy().into_owned())
    .collect();
    assert_eq!(
        &args[args.len() - 6..],
        ["-ar", "48000", "-f", "f32le", "-y", pipe]
    );

    let paired_req = LocalMediaRequest {
        audio_path: Some(r"C:\music\theme.mp3".into()),
        ..video_req
    };
    let paired_args: Vec<String> = build_args(
        &paired_req,
        Some((1280, 720)),
        false,
        Some(AudioTarget::Pcm(pipe)),
    )
    .into_iter()
    .map(|a| a.to_string_lossy().into_owned())
    .collect();
    assert_eq!(
        &paired_args[paired_args.len() - 6..],
        ["-ar", "48000", "-f", "f32le", "-y", pipe]
    );

    let audio_only_req = LocalMediaRequest {
        video_path: None,
        audio_path: Some(r"C:\music\theme.mp3".into()),
        width: 0,
        start: Duration::ZERO,
        volume: Some(0.5),
        loop_single: true,
        fade_in_ms: 600,
        prewarm_silence_ms: 0,
    };
    let stdout_args: Vec<String> = build_args(
        &audio_only_req,
        None,
        false,
        Some(AudioTarget::Pcm("pipe:1")),
    )
    .into_iter()
    .map(|a| a.to_string_lossy().into_owned())
    .collect();
    assert_eq!(
        &stdout_args[stdout_args.len() - 5..],
        ["-ar", "48000", "-f", "f32le", "pipe:1"]
    );
    assert!(!stdout_args.contains(&"-y".into()));
}

#[test]
fn parses_native_sar_and_rotated_video_dimensions() {
    let hd = "  Stream #0:0[0x1]: Video: h264, yuv420p, 1920x1080 [SAR 1:1 DAR 16:9], 30 fps\n";
    assert_eq!(parse_video_dimensions(hd), Some((1920, 1080)));

    let retro_anamorphic =
        "  Stream #0:0: Video: mpeg2video, yuv420p, 720x480 [SAR 8:9 DAR 4:3], 29.97 fps\n";
    assert_eq!(parse_video_dimensions(retro_anamorphic), Some((640, 480)));

    let tate = "  Stream #0:0: Video: h264, yuv420p, 240x320, 60 fps\n";
    assert_eq!(parse_video_dimensions(tate), Some((240, 320)));

    let rotated = "  Stream #0:0: Video: h264, yuv420p, 1920x1080, 30 fps\n    Side data:\n      displaymatrix: rotation of -90.00 degrees\n";
    assert_eq!(parse_video_dimensions(rotated), Some((1080, 1920)));

    let attached = "  Stream #0:1: Video: mjpeg, 500x500 (attached pic)\n  Stream #0:0: Video: h264, 640x480, 60 fps\n";
    assert_eq!(parse_video_dimensions(attached), Some((640, 480)));
}

#[test]
fn fits_native_aspect_within_envelope_without_upscaling() {
    assert_eq!(fit_frame_size(1280, Some((1920, 1080))), (1280, 720));
    assert_eq!(fit_frame_size(1280, Some((2560, 1080))), (1280, 540));
    assert_eq!(fit_frame_size(1280, Some((640, 480))), (640, 480));
    assert_eq!(fit_frame_size(1280, Some((320, 240))), (320, 240));
    assert_eq!(fit_frame_size(1280, Some((480, 640))), (480, 640));
    assert_eq!(fit_frame_size(1280, Some((1080, 1920))), (404, 720));
    assert_eq!(fit_frame_size(1280, None), (1280, 720));
}

#[tokio::test]
async fn lists_only_audio_files_sorted() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("b.mp3"), b"").unwrap();
    std::fs::write(dir.path().join("A.FLAC"), b"").unwrap();
    std::fs::write(dir.path().join("readme.txt"), b"").unwrap();
    std::fs::write(dir.path().join("clip.mp4"), b"").unwrap();
    let list = list_audio_folder(dir.path().to_path_buf()).await;
    let names: Vec<String> = list
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["A.FLAC", "b.mp3"]);
}
