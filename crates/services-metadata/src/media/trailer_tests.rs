use super::*;

fn request(volume: Option<f32>, start: u64) -> TrailerRequest {
    TrailerRequest {
        url: "https://cdn.example/movie480.mp4".into(),
        audio_url: None,
        width: 1400,
        start: Duration::from_secs(start),
        volume,
        ..Default::default()
    }
}

fn strings(args: Vec<OsString>) -> Vec<String> {
    args.into_iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect()
}

#[test]
fn sizes_frames_for_the_stage() {
    assert_eq!(frame_size(2560), (1920, 1080));
    assert_eq!(frame_size(1920), (1920, 1080));
    assert_eq!(frame_size(1400), (1400, 786));
    assert_eq!(frame_size(1000), (1000, 562));
    assert_eq!(frame_size(641), (640, 360));
    assert_eq!(frame_size(10), (320, 180));
    let (w, h) = frame_size(853);
    assert!(w % 2 == 0 && h % 2 == 0);
}

#[test]
fn decodes_to_raw_frames_from_the_network_only() {
    let args = strings(trailer_args(&request(None, 0), (960, 540), Some("pulse")));
    let at = |a: &str| args.iter().position(|x| x == a).unwrap();
    assert_eq!(args[at("-protocol_whitelist") + 1], "https,tls,tcp,crypto");
    // Read at its own pace, from the start.
    assert!(at("-re") < at("-i") && !args.contains(&"-ss".into()));
    assert_eq!(args[at("-pix_fmt") + 1], "bgra");
    assert!(
        args[at("-vf") + 1].starts_with("fps=30,scale=960:540")
            && args[at("-vf") + 1].contains("pad=960:540")
    );
    assert_eq!(args.last().unwrap(), "pipe:1");
    // Muted: no sound output at all.
    assert!(!args.contains(&"0:a:0".into()));
}

#[test]
fn plays_sound_through_the_systems_output_and_resumes_where_it_was() {
    let args = strings(trailer_args(
        &request(Some(0.4), 12),
        (960, 540),
        Some("pulse"),
    ));
    let at = |a: &str| args.iter().position(|x| x == a).unwrap();
    assert_eq!(args[at("-ss") + 1], "12.000");
    assert!(at("-ss") < at("-i"));
    assert_eq!(args[at("-af") + 1], "volume=0.40");
    assert_eq!(&args[args.len() - 3..], ["-f", "pulse", "Irori"]);
    let mac = strings(trailer_args(
        &request(Some(2.), 0),
        (960, 540),
        Some("audiotoolbox"),
    ));
    assert_eq!(&mac[mac.len() - 3..], ["-f", "audiotoolbox", "-"]);
    assert!(mac.contains(&"volume=1.00".into()));
    // No output device (Windows): muted whatever the request says.
    let none = strings(trailer_args(&request(Some(0.5), 0), (960, 540), None));
    assert!(!none.contains(&"0:a:0".into()));

    // Separate DASH audio maps input 1 when sound is enabled and omits it when muted.
    let dash = TrailerRequest {
        audio_url: Some("https://cdn.example/audio.m4a".into()),
        ..request(Some(0.7), 5)
    };
    let dash_args = strings(trailer_args(&dash, (960, 540), Some("pulse")));
    assert!(dash_args.contains(&"https://cdn.example/audio.m4a".into()));
    assert!(dash_args.contains(&"1:a:0".into()));
    let dash_muted = TrailerRequest {
        volume: None,
        ..dash
    };
    let dash_muted_args = strings(trailer_args(&dash_muted, (960, 540), Some("pulse")));
    assert!(!dash_muted_args.contains(&"https://cdn.example/audio.m4a".into()));
}

#[test]
fn readrate_pacing_and_threads_flags() {
    let req = TrailerRequest {
        audio_url: Some("https://cdn.example/audio.m4a".into()),
        ..request(Some(0.5), 0)
    };
    let fast = strings(args_with(
        &req,
        (1920, 1080),
        Some("pulse"),
        PROTOCOLS,
        false,
        true,
        None,
    ));
    let i_pos = fast.iter().position(|x| x == "-i").unwrap();
    let t_pos = fast.iter().position(|x| x == "-threads").unwrap();
    assert!(t_pos < i_pos && fast[t_pos + 1] == "2");
    assert!(!fast.contains(&"-re".into()));
    let rr_count = fast
        .windows(4)
        .filter(|w| *w == ["-readrate", "1", "-readrate_initial_burst", "0.1"])
        .count();
    assert_eq!(rr_count, 2);

    let fallback = strings(args_with(
        &req,
        (1920, 1080),
        Some("pulse"),
        PROTOCOLS,
        false,
        false,
        None,
    ));
    assert_eq!(fallback.iter().filter(|x| x.as_str() == "-re").count(), 2);
    assert!(!fallback.contains(&"-readrate".into()));
}

#[test]
fn video_filter_skips_scale_on_native_match_and_uses_fast_bilinear_otherwise() {
    let req = request(None, 0);
    let vf_of = |stage: (u32, u32), source: Option<(u32, u32)>| {
        let args = strings(args_with(&req, stage, None, PROTOCOLS, false, true, source));
        let pos = args.iter().position(|x| x == "-vf").unwrap();
        args[pos + 1].clone()
    };

    assert_eq!(vf_of((1920, 1080), Some((1920, 1080))), "fps=30");

    let expected_scaled = "fps=30,scale=1920:1080:force_original_aspect_ratio=decrease:\
                           flags=fast_bilinear,pad=1920:1080:(ow-iw)/2:(oh-ih)/2";
    assert_eq!(vf_of((1920, 1080), None), expected_scaled);
    assert_eq!(vf_of((1920, 1080), Some((1280, 720))), expected_scaled);
}

#[test]
fn windows_named_pipe_audio_passes_overwrite_flag() {
    let pipe = r"\\.\pipe\irori-audio-42-1";
    let args = strings(args_with(
        &request(Some(0.6), 0),
        (1280, 720),
        Some(pipe),
        PROTOCOLS,
        false,
        true,
        None,
    ));
    assert_eq!(
        &args[args.len() - 6..],
        ["-ar", "48000", "-f", "f32le", "-y", pipe]
    );

    for dev in ["pulse", "audiotoolbox"] {
        let non_pipe = strings(args_with(
            &request(Some(0.6), 0),
            (1280, 720),
            Some(dev),
            PROTOCOLS,
            false,
            true,
            None,
        ));
        assert!(
            !non_pipe.contains(&"-y".into()),
            "unexpected -y for device {dev}"
        );
    }
}

#[test]
fn refuses_addresses_that_arent_secure() {
    crate::tests::isolate_paths();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _enter = rt.enter();
    let ffmpeg = Arc::new(Ffmpeg {
        program: "ffmpeg".into(),
        host: false,
        audio_output: None,
        supports_readrate: false,
    });
    for url in ["file:///etc/passwd", "http://cdn/x.mp4", "concat:a|b"] {
        let req = TrailerRequest {
            url: url.into(),
            ..request(None, 0)
        };
        assert!(play(ffmpeg.clone(), req).is_err());
    }
}

/// Runs where the computer has ffmpeg: the arguments decode a trailer it
/// makes itself into whole BGRA frames, it starts over at its end, and
/// dropping it ends ffmpeg. Sound is asked for and, the clip having
/// none, left out.
#[test]
fn plays_loops_and_stops() {
    crate::tests::isolate_paths();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let Some(ffmpeg) = rt.block_on(super::super::ffmpeg::find()) else {
        return;
    };
    // A local file stands in for the store's stream, so this test alone
    // lets ffmpeg read files.
    let dir = tempfile::tempdir().unwrap();
    let clip = dir.path().join("t.mp4");
    let make = ffmpeg.command([
        "-hide_banner",
        "-loglevel",
        "error",
        "-f",
        "lavfi",
        "-i",
        "testsrc=duration=1:size=320x180:rate=30",
        "-pix_fmt",
        "yuv420p",
        "-y",
        clip.to_str().unwrap(),
    ]);
    let made = rt
        .block_on(process::run(&make, process::RunOptions::default()))
        .unwrap();
    if !made.success() {
        return;
    }
    let req = TrailerRequest {
        url: clip.to_string_lossy().into_owned(),
        audio_url: None,
        width: 320,
        start: Duration::from_millis(500),
        volume: Some(0.5),
        ..Default::default()
    };
    let (w, h) = frame_size(320);
    let positions = rt.block_on(async {
        let interactive_req = TrailerRequest {
            speed: Some(1.0),
            ..req.clone()
        };
        let mut once = start(ffmpeg.clone(), interactive_req, "file");
        let first = once.events.recv().await.unwrap();
        assert!(matches!(first, TrailerEvent::Frame(_)));
        once.stop.pause(true);
        tokio::time::sleep(Duration::from_millis(80)).await;
        once.stop.volume(0.2);
        once.stop.pause(false);
        tokio::time::timeout(Duration::from_secs(4), async {
            while let Some(e) = once.events.recv().await {
                assert!(matches!(e, TrailerEvent::Frame(_)));
            }
        })
        .await
        .unwrap();

        let mut trailer = start(ffmpeg, req, "file");
        let mut positions = Vec::new();
        while positions.len() < 30 {
            match tokio::time::timeout(Duration::from_secs(20), trailer.events.recv()).await {
                Ok(Some(TrailerEvent::Frame(f))) => {
                    assert_eq!((f.width, f.height), (w, h));
                    assert_eq!(f.bgra.len(), (w * h * 4) as usize);
                    // testsrc isn't black: the frame has colour.
                    assert!(f.bgra.iter().any(|b| *b > 16));
                    positions.push(f.position);
                }
                other => panic!("no frame: {other:?}"),
            }
        }
        drop(trailer);
        positions
    });
    // From half a second in to the end, then from the start again.
    assert!(positions[0] >= Duration::from_millis(500));
    assert!(positions.windows(2).any(|p| p[1] < p[0]));
}
