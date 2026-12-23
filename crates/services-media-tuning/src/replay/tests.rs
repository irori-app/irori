use super::*;
use std::ffi::OsString;

fn settings() -> ReplaySettings {
    ReplaySettings {
        enabled: true,
        ..Default::default()
    }
}

#[test]
fn records_the_screen_at_a_constant_bitrate_with_the_desktop_sound() {
    let a = args(&settings(), Path::new("/clips/Hades"), Some("Hades.exe"));
    assert_eq!(
        a.join(" "),
        "-w screen -c mp4 -f 60 -r 60 -bm cbr -q 35000 -v no -a default_output -o /clips/Hades"
    );
}

#[test]
fn audio_capture_and_length_follow_the_settings() {
    let s = ReplaySettings {
        seconds: 99_999,
        quality: "medium".into(),
        audio: "desktop_and_mic".into(),
        capture: "portal".into(),
        ..settings()
    };
    let a = args(&s, Path::new("/c"), None);
    let text = a.join(" ");
    assert!(text.starts_with("-w portal "));
    assert!(text.contains(" -r 1800 "));
    assert!(text.contains(" -q 10000 "));
    assert!(text.contains(" -restore-portal-session yes "));
    // One argument, so both sources mix into one track.
    assert!(a.contains(&"default_output|default_input".to_string()));
    let silent = args(
        &ReplaySettings {
            audio: "none".into(),
            capture: "anything".into(),
            ..settings()
        },
        Path::new("/c"),
        None,
    );
    assert!(!silent.contains(&"-a".to_string()));
    assert_eq!(silent[1], "screen");
}

#[test]
fn frame_rate_codec_size_monitor_and_game_sound_follow_the_settings() {
    let s = ReplaySettings {
        fps: 144,
        codec: "av1".into(),
        resolution: "1920x1080".into(),
        monitor: "DP-2".into(),
        audio: "game".into(),
        ..settings()
    };
    let text = args(&s, Path::new("/c"), Some("Hades.exe")).join(" ");
    assert!(text.starts_with("-w DP-2 "), "{text}");
    assert!(text.contains(" -f 144 "));
    assert!(text.contains(" -k av1 -s 1920x1080 "));
    assert!(text.contains(" -a app:Hades.exe "));
    // Without the game's program name, the desktop's sound.
    let text = args(&s, Path::new("/c"), None).join(" ");
    assert!(text.contains(" -a default_output "));
    // Nothing a setting holds becomes another option.
    let odd = ReplaySettings {
        fps: 9000,
        codec: "--danger".into(),
        resolution: "-1x5".into(),
        monitor: "-o /etc".into(),
        ..settings()
    };
    let text = args(&odd, Path::new("/c"), None).join(" ");
    assert!(text.starts_with("-w screen "));
    assert!(text.contains(" -f 240 "));
    assert!(!text.contains(" -k ") && !text.contains(" -s "));
    // The portal wins over a monitor.
    let portal = ReplaySettings {
        capture: "portal".into(),
        ..s
    };
    assert!(
        args(&portal, Path::new("/c"), None)
            .join(" ")
            .starts_with("-w portal ")
    );
}

#[test]
fn storage_cursor_and_hdr_flags_follow_settings() {
    let disk_hdr = ReplaySettings {
        storage: "disk".into(),
        cursor: false,
        hdr: true,
        codec: "auto".into(),
        ..settings()
    };
    let text = args(&disk_hdr, Path::new("/c"), None).join(" ");
    assert!(text.contains(" -replay-storage disk "), "{text}");
    assert!(text.contains(" -cursor no "), "{text}");
    assert!(text.contains(" -k hevc_hdr "), "{text}");

    let av1_hdr = ReplaySettings {
        hdr: true,
        codec: "av1".into(),
        ..settings()
    };
    assert!(
        args(&av1_hdr, Path::new("/c"), None)
            .join(" ")
            .contains(" -k av1_hdr ")
    );

    // H.264 cannot use HDR; falls back to standard h264.
    let h264_hdr = ReplaySettings {
        hdr: true,
        codec: "h264".into(),
        ..settings()
    };
    let h264_text = args(&h264_hdr, Path::new("/c"), None).join(" ");
    assert!(h264_text.contains(" -k h264 "), "{h264_text}");
    assert!(!h264_text.contains("_hdr"), "{h264_text}");
}

#[test]
fn hdr_support_checks_detected_codecs() {
    let hevc_only = RecorderInfo {
        codecs: vec!["h264".into(), "hevc".into(), "hevc_hdr".into()],
        ..Default::default()
    };
    assert!(hevc_only.supports_hdr());
    assert!(hevc_only.supports_hdr_for("auto"));
    assert!(hevc_only.supports_hdr_for("hevc"));
    assert!(!hevc_only.supports_hdr_for("av1"));
    assert!(!hevc_only.supports_hdr_for("h264"));

    let sdr_only = RecorderInfo {
        codecs: vec!["h264".into(), "hevc".into()],
        ..Default::default()
    };
    assert!(!sdr_only.supports_hdr());
    assert!(!sdr_only.supports_hdr_for("auto"));
}

#[test]
fn a_recorder_that_keeps_stopping_is_given_up() {
    assert_eq!(restart_delay(0), Some(Duration::from_secs(2)));
    assert_eq!(restart_delay(2), Some(Duration::from_secs(30)));
    assert_eq!(restart_delay(3), None);
}

#[test]
fn reads_what_the_recorder_says_about_the_system() {
    let info = parse_info(
        "section=system_info\ndisplay_server|wayland\nsupports_app_audio|yes\n\
         gsr_version|5.1.0\nsection=gpu_info\nvendor|amd\nsection=video_codecs\n\
         h264\nhevc\nav1\nh264_software\nsection=capture_options\nwindow\nportal\n\
         DP-1|2560x1440\nHDMI-A-1|1920x1080\nsection=future\nthing|1\n",
    );
    assert_eq!(info.version.as_deref(), Some("5.1.0"));
    assert_eq!(info.app_audio, Some(true));
    assert_eq!(info.codecs, ["h264", "hevc", "av1"]);
    assert_eq!(
        info.monitors,
        [
            ("DP-1".to_string(), "2560x1440".to_string()),
            ("HDMI-A-1".to_string(), "1920x1080".to_string())
        ]
    );
    assert_eq!(parse_info("garbage"), RecorderInfo::default());
}

#[test]
fn a_clip_is_linked_once_in_the_days_note() {
    let note = note_with_clip(Default::default(), "/v/Hades/a.mp4").unwrap();
    assert_eq!(note.screenshots, ["/v/Hades/a.mp4"]);
    assert!(note_with_clip(note.clone(), "/v/Hades/a.mp4").is_none());
    let full = irori_services::journal::JournalEntry {
        text: "Beat the boss".into(),
        screenshots: (0..irori_services::journal::MAX_LINKED_SCREENSHOTS)
            .map(|i| format!("/s/{i}.png"))
            .collect(),
        ..Default::default()
    };
    assert!(note_with_clip(full, "/v/b.mp4").is_none());
}

#[test]
fn the_flatpak_may_write_to_the_clip_folder() {
    let spec = Recorder::Flatpak.command(vec!["-r".into(), "60".into()], Path::new("/v/H"));
    assert_eq!(spec.program, PathBuf::from("flatpak"));
    let args: Vec<_> = spec.args.iter().map(|a| a.to_string_lossy()).collect();
    assert_eq!(
        args,
        [
            "run",
            "--filesystem=/v/H",
            "--command=gpu-screen-recorder",
            FLATPAK_ID,
            "-r",
            "60"
        ]
    );
    let native = Recorder::Native("/usr/bin/gpu-screen-recorder".into())
        .command(vec!["-r".into()], Path::new("/v"));
    assert_eq!(
        native.program,
        PathBuf::from("/usr/bin/gpu-screen-recorder")
    );
    assert_eq!(native.args, [OsString::from("-r")]);
}

#[test]
fn clips_are_named_after_the_game_and_the_moment() {
    let at = chrono::NaiveDate::from_ymd_opt(2026, 11, 4)
        .unwrap()
        .and_hms_opt(19, 15, 5)
        .unwrap();
    assert_eq!(
        clip_name("Hades II", at, "mp4"),
        "Hades II 2026-11-04 19-15-05.mp4"
    );
    assert_eq!(
        clip_name(" Half-Life: Alyx ", at, "mp4"),
        "Half-Life_ Alyx 2026-11-04 19-15-05.mp4"
    );
    assert_eq!(
        game_folder(Path::new("/v"), "../.."),
        PathBuf::from("/v/.._..")
    );
    assert_eq!(game_folder(Path::new("/v"), ".."), PathBuf::from("/v/_"));
}

#[test]
fn a_taken_name_is_numbered() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(free_path(dir.path(), "a b.mp4"), dir.path().join("a b.mp4"));
    std::fs::write(dir.path().join("a b.mp4"), "").unwrap();
    std::fs::write(dir.path().join("a b (2).mp4"), "").unwrap();
    assert_eq!(
        free_path(dir.path(), "a b.mp4"),
        dir.path().join("a b (3).mp4")
    );
}

#[test]
fn reads_saved_paths_and_failures_from_the_recorder() {
    assert_eq!(
        parse_output("/home/u/Videos/Irori/Hades/Replay_2026-11-04_19-15-05.mp4\n"),
        Output::Saved("/home/u/Videos/Irori/Hades/Replay_2026-11-04_19-15-05.mp4".into())
    );
    assert_eq!(
        parse_output("gsr error: Failed to save replay"),
        Output::SaveFailed
    );
    assert_eq!(parse_output("update fps: 60"), Output::Other);
}

#[test]
fn finds_the_recorder_not_its_sandbox() {
    let dir = std::ffi::OsStr::new("/v/Hades");
    let cmd = |words: &[&str]| -> Vec<OsString> { words.iter().map(OsString::from).collect() };
    assert!(is_recorder_for(
        &cmd(&[
            "/app/bin/gpu-screen-recorder",
            "-w",
            "screen",
            "-o",
            "/v/Hades"
        ]),
        dir
    ));
    assert!(!is_recorder_for(
        &cmd(&["bwrap", "--args", "gpu-screen-recorder", "-o", "/v/Hades"]),
        dir
    ));
    assert!(!is_recorder_for(
        &cmd(&["gpu-screen-recorder", "-o", "/v/Hades II"]),
        dir
    ));
}

#[test]
fn memory_follows_length_and_quality() {
    assert_eq!(buffer_mib(&settings()), 251);
    let short = ReplaySettings {
        seconds: 30,
        quality: "medium".into(),
        ..settings()
    };
    assert_eq!(buffer_mib(&short), 36);
}

#[test]
fn user_flatpak_without_kms_falls_back_to_portal_capture() {
    let mut s = settings();
    s.capture = "screen".into();
    s.monitor = "DP-1".into();

    let with_kms = effective_settings_for_capture(&s, true);
    let kms_args = args(&with_kms, Path::new("/v/Hades"), None);
    assert!(kms_args.windows(2).any(|w| w == ["-w", "DP-1"]));
    assert!(!kms_args.iter().any(|a| a == "-restore-portal-session"));

    let without_kms = effective_settings_for_capture(&s, false);
    let portal_args = args(&without_kms, Path::new("/v/Hades"), None);
    assert!(portal_args.windows(2).any(|w| w == ["-w", "portal"]));
    assert!(
        portal_args
            .windows(2)
            .any(|w| w == ["-restore-portal-session", "yes"])
    );
}

#[test]
fn fatal_kms_startup_errors_do_not_retry() {
    assert!(is_fatal_start_error(
        "gsr error: gsr_kms_client_init: kms server died or never started, exit code: 1"
    ));
    assert!(is_fatal_start_error(
        "Failed to execute child process \"/var/lib/flatpak/.../kms-server-proxy\""
    ));
    assert!(!is_fatal_start_error("exit code: 1"));
}
