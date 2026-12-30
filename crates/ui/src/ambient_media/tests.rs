use std::path::PathBuf;

use gpui_kit::SharedString;
use irori_core::{GameId, Runner, StatusKind};
use irori_services::CategoryRef;

use super::*;

#[test]
fn launch_hold_stays_until_game_was_busy_and_finished_or_errored() {
    let mut hold = LaunchHold {
        id: GameId::new(Runner::Steam, "620"),
        seen_busy: false,
    };
    // Stale statuses from a previous run do not release the hold.
    assert!(!launch_over(&mut hold, Some(StatusKind::Done)));
    assert!(!launch_over(&mut hold, None));
    assert!(!launch_over(&mut hold, Some(StatusKind::Launching)));
    assert!(hold.seen_busy);
    assert!(!launch_over(&mut hold, Some(StatusKind::Playing)));
    assert!(launch_over(&mut hold, Some(StatusKind::Done)));

    let mut failed = LaunchHold {
        id: GameId::new(Runner::Steam, "620"),
        seen_busy: false,
    };
    assert!(launch_over(&mut failed, Some(StatusKind::Error)));
}

#[gpui_kit::test]
fn theme_handoff_hold_prevents_collection_bgm_flicker_between_themed_games(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.executor().allow_parking();
    let backend =
        irori_services::Backend::start_for_tests(|_, _| Vec::new()).expect("backend starts");
    cx.update(|cx| {
        gpui_kit::init(cx);
        // Avoid starting desktop watchers that race the GPUI test scheduler.
        crate::state::AppState::install(backend.clone(), cx);
        crate::models::install(cx);
        let ctrl = controller(cx);
        ctrl.update(cx, |this, cx| {
            this.set_surface(Surface::BigPicture, cx);
            this.set_collection(
                Surface::BigPicture,
                Some((
                    CategoryRef::Manual("RPG".into()),
                    PathBuf::from("/tmp/collection.mp3"),
                    SharedString::from("RPG"),
                )),
                cx,
            );
            let prefs = irori_settings_schema::AmbientMediaPrefs {
                theme_music: true,
                preview_sound: true,
                collection_music: true,
                ..Default::default()
            };
            // Normally collection music is desired when no game theme is playing.
            assert!(matches!(
                this.desired_bgm_ignoring_mute(&prefs),
                Some((queue::BgmSource::Collection(_), _, _))
            ));

            // Active game A theme plays.
            this.preview_theme_audio = Some((
                GameId::new(Runner::Steam, "1"),
                PathBuf::from("/tmp/a.mp3"),
                SharedString::from("Game A"),
            ));
            assert!(matches!(
                this.desired_bgm_ignoring_mute(&prefs),
                Some((queue::BgmSource::Theme(_), _, _))
            ));

            // Navigating to game B (also has theme audio) holds collection BGM
            // silent during the dwell period instead of flickering it back on.
            this.arm_game_preview(
                PreviewTarget {
                    id: GameId::new(Runner::Steam, "2"),
                    label: SharedString::from("Game B"),
                    video_path: None,
                    audio_path: Some(PathBuf::from("/tmp/b.mp3")),
                    remote_url: None,
                    width: 960,
                },
                cx,
            );
            assert!(this.theme_handoff_hold);
            assert!(this.desired_bgm_ignoring_mute(&prefs).is_none());

            // Navigating to game C (no theme audio) releases the hold so
            // collection music resumes normally.
            this.arm_game_preview(
                PreviewTarget {
                    id: GameId::new(Runner::Steam, "3"),
                    label: SharedString::from("Game C"),
                    video_path: None,
                    audio_path: None,
                    remote_url: None,
                    width: 960,
                },
                cx,
            );
            assert!(!this.theme_handoff_hold);
            assert!(matches!(
                this.desired_bgm_ignoring_mute(&prefs),
                Some((queue::BgmSource::Collection(_), _, _))
            ));
        });
    });
}
#[test]
fn folder_queue_start_with_main_track_pins_first_and_falls_back_when_missing() {
    let tracks: Vec<PathBuf> = vec![
        PathBuf::from("/ost/01_intro.mp3"),
        PathBuf::from("/ost/02_main.mp3"),
        PathBuf::from("/ost/03_boss.mp3"),
        PathBuf::from("/ost/04_credits.mp3"),
    ];
    let mut q = queue::FolderQueue::new(tracks.clone());

    // Repeated starts always pick the chosen main track first and follow with
    // a distinct track, visiting every track in the folder once per cycle.
    for _ in 0..20 {
        let first = q.start_with_main_track("02_main.mp3").unwrap();
        assert_eq!(first, PathBuf::from("/ost/02_main.mp3"));
        let second = q.next_track().unwrap();
        assert_ne!(second, first);
        // Stepping back from track 2 returns to the main track.
        assert_eq!(q.prev_track().unwrap(), first);
        // Stepping forward again returns to the second track and finishes the cycle.
        assert_eq!(q.next_track().unwrap(), second);
        let third = q.next_track().unwrap();
        let fourth = q.next_track().unwrap();
        let mut cycle = vec![first, second, third, fourth];
        cycle.sort();
        assert_eq!(cycle, tracks);
    }

    // Missing or deleted main track gracefully falls back to normal shuffle.
    let fallback = q.start_with_main_track("deleted_track.mp3").unwrap();
    assert!(tracks.contains(&fallback));
    assert!(!q.contains_file_name("deleted_track.mp3"));
    assert!(q.contains_file_name("02_main.mp3"));
}

#[gpui_kit::test]
fn theme_main_track_restarts_on_fresh_arrival_resumes_after_interruptions_and_switches_games(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.executor().allow_parking();
    let paths_root = std::env::temp_dir().join(format!("irori-ui-ambient-{}", std::process::id()));
    let _ = irori_core::Paths::init(irori_core::Paths::under(&paths_root));
    let backend =
        irori_services::Backend::start_for_tests(|_, _| Vec::new()).expect("backend starts");
    let game_a = GameId::new(Runner::Steam, "101");
    let game_b = GameId::new(Runner::Steam, "202");
    let folder_a = PathBuf::from("/ost/game_a");
    let tracks_a = vec![
        folder_a.join("01_calm.mp3"),
        folder_a.join("02_main.mp3"),
        folder_a.join("03_finale.mp3"),
    ];
    backend.userdata.set_overrides(
        &game_a,
        irori_core::GameOverrides {
            preview_audio: Some(folder_a.to_string_lossy().into_owned()),
            preview_audio_main_track: Some("02_main.mp3".into()),
            ..Default::default()
        },
    );

    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::init(backend.clone(), cx);
        let ctrl = controller(cx);
        ctrl.update(cx, |this, cx| {
            this.set_surface(Surface::BigPicture, cx);
            let key_a = queue::BgmSource::Theme(game_a.clone()).key();
            // Seed a stale saved position on track 3 from an earlier visit.
            this.saved_positions.insert(
                key_a.clone(),
                queue::SavedPos {
                    track: folder_a.join("03_finale.mp3"),
                    offset: Duration::from_secs(42),
                    duration: Some(Duration::from_secs(120)),
                },
            );

            // 1. Fresh arrival at Game A clears SavedPos and updates last_active_source_key.
            this.set_game_page_audio(
                Surface::BigPicture,
                Some((
                    game_a.clone(),
                    folder_a.clone(),
                    SharedString::from("Game A"),
                )),
                cx,
            );
            assert_eq!(this.last_active_source_key.as_deref(), Some(key_a.as_str()));
            assert!(
                !this.saved_positions.contains_key(&key_a),
                "fresh arrival with main track must clear prior SavedPos"
            );

            // pick_bgm_track with main_track always starts 02_main.mp3 at 0:00.
            let generation = this.bgm_gen;
            let picked = this
                .pick_bgm_track(
                    bgm::BgmPick {
                        generation,
                        source_key: &key_a,
                        source_path: &folder_a,
                        label: &SharedString::from("Game A"),
                        kind: MusicSourceKind::Theme(game_a.clone()),
                        is_dir: true,
                        probed_duration: None,
                        tracks: tracks_a.clone(),
                        saved: None,
                        main_track: Some("02_main.mp3"),
                    },
                    cx,
                )
                .expect("main track picked");
            assert_eq!(picked.0, folder_a.join("02_main.mp3"));
            assert_eq!(picked.1, Duration::ZERO);

            // 2. Scene block (launching game), trailer, and mute interruptions
            // preserve last_active_source_key and SavedPos for the same game.
            this.saved_positions.insert(
                key_a.clone(),
                queue::SavedPos {
                    track: folder_a.join("03_finale.mp3"),
                    offset: Duration::from_secs(19),
                    duration: Some(Duration::from_secs(120)),
                },
            );
            this.bgm = None;
            this.bgm_pending_key = None;
            this.trailer_playing = true;
            this.reconcile(cx);
            assert_eq!(this.last_active_source_key.as_deref(), Some(key_a.as_str()));
            this.trailer_playing = false;
            this.reconcile(cx);
            assert!(
                this.saved_positions.contains_key(&key_a),
                "returning after trailer interruption must preserve SavedPos"
            );

            // Leaving the game without a successor clears the active source.
            this.set_game_page_audio(Surface::BigPicture, None, cx);
            assert!(this.last_active_source_key.is_none());
            assert!(this.saved_positions.contains_key(&key_a));

            // Returning to the game is a fresh arrival.
            this.set_game_page_audio(
                Surface::BigPicture,
                Some((
                    game_a.clone(),
                    folder_a.clone(),
                    SharedString::from("Game A"),
                )),
                cx,
            );
            assert_eq!(this.last_active_source_key.as_deref(), Some(key_a.as_str()));
            assert!(
                !this.saved_positions.contains_key(&key_a),
                "returning to Game A from another screen must restart main track"
            );

            // 5. Switching to Game B and back to Game A also restarts Game A's main track.
            this.saved_positions.insert(
                key_a.clone(),
                queue::SavedPos {
                    track: folder_a.join("01_calm.mp3"),
                    offset: Duration::from_secs(10),
                    duration: None,
                },
            );
            this.set_game_page_audio(
                Surface::BigPicture,
                Some((
                    game_b.clone(),
                    PathBuf::from("/ost/game_b.mp3"),
                    SharedString::from("Game B"),
                )),
                cx,
            );
            this.set_game_page_audio(
                Surface::BigPicture,
                Some((
                    game_a.clone(),
                    folder_a.clone(),
                    SharedString::from("Game A"),
                )),
                cx,
            );
            assert!(!this.saved_positions.contains_key(&key_a));
        });
    });
}

#[gpui_kit::test]
fn pack_ambient_is_lowest_priority_respects_pref_blur_game_ducking_and_stop_immediate(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.executor().allow_parking();
    let backend =
        irori_services::Backend::start_for_tests(|_, _| Vec::new()).expect("backend starts");
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::init(backend.clone(), cx);
        let ctrl = controller(cx);
        ctrl.update(cx, |this, cx| {
            this.set_surface(Surface::BigPicture, cx);
            this.set_pack_ambient(
                Some((
                    "community.ember".into(),
                    PathBuf::from("/tmp/pack/sounds/ambient.ogg"),
                    SharedString::from("Ember Dusk"),
                )),
                cx,
            );
            let mut prefs = irori_settings_schema::AmbientMediaPrefs {
                theme_music: true,
                preview_sound: true,
                collection_music: true,
                global_music: None,
                music_volume: 80,
                ..Default::default()
            };

            // 1. Lowest priority: plays when no Theme/Collection/Global is active.
            let sel = this.desired_bgm_ignoring_mute(&prefs);
            assert!(matches!(
                sel,
                Some((queue::BgmSource::PackAmbient(ref id), _, _)) if id == "community.ember"
            ));
            assert_eq!(sel.unwrap().0.kind(), MusicSourceKind::PackAmbient);

            // 2. Global music overrides PackAmbient.
            prefs.global_music = Some("/tmp/library.ogg".into());
            assert!(matches!(
                this.desired_bgm_ignoring_mute(&prefs),
                Some((queue::BgmSource::Global, _, _))
            ));
            prefs.global_music = None;

            // 3. Collection overrides PackAmbient.
            this.set_collection(
                Surface::BigPicture,
                Some((
                    CategoryRef::Manual("RPG".into()),
                    PathBuf::from("/tmp/rpg.mp3"),
                    SharedString::from("RPG"),
                )),
                cx,
            );
            assert!(matches!(
                this.desired_bgm_ignoring_mute(&prefs),
                Some((queue::BgmSource::Collection(_), _, _))
            ));
            this.set_collection(Surface::BigPicture, None, cx);

            // 4. `BigPicturePrefs::pack_ambient_enabled = false` suppresses PackAmbient.
            this.pack_ambient_enabled = false;
            assert!(this.desired_bgm_ignoring_mute(&prefs).is_none());
            this.pack_ambient_enabled = true;
            assert!(matches!(
                this.desired_bgm_ignoring_mute(&prefs),
                Some((queue::BgmSource::PackAmbient(_), _, _))
            ));

            // 5. Window blur and running game suppress PackAmbient.
            this.set_window_active(Surface::BigPicture, false, cx);
            assert!(this.desired_bgm_ignoring_mute(&prefs).is_none());
            this.set_window_active(Surface::BigPicture, true, cx);

            this.game_running = true;
            assert!(this.desired_bgm_ignoring_mute(&prefs).is_none());
            this.game_running = false;

            // 6. Ducking scales effective music gain cleanly.
            this.set_duck_factor(0.25, cx);
            assert!((this.effective_music_gain(&prefs) - 0.20).abs() < 1e-4);
            this.set_duck_factor(1.0, cx);
            assert!((this.effective_music_gain(&prefs) - 0.80).abs() < 1e-4);

            // 7. `stop_bgm_immediate` clears active BGM state and bumps generation with zero fade-out.
            let gen_before = this.bgm_gen;
            this.bgm_pending_key = Some("pack_ambient:community.ember".into());
            this.stop_bgm_immediate();
            assert!(this.bgm.is_none());
            assert!(this.bgm_pending_key.is_none());
            assert!(this.bgm_gen > gen_before);
        });
    });
}

#[test]
fn folder_queue_never_repeats_last_track_across_reshuffle() {
    let tracks: Vec<PathBuf> = (0..3).map(|i| PathBuf::from(format!("/{i}.mp3"))).collect();
    let mut q = queue::FolderQueue::new(tracks);
    let mut prev = None;
    for _ in 0..30 {
        let cur = q.next_track().unwrap();
        assert_ne!(prev.as_ref(), Some(&cur));
        prev = Some(cur);
    }
}

#[gpui_kit::test]
fn video_audition_pumps_frames_and_clears_on_finish_and_stop(cx: &mut gpui_kit::TestAppContext) {
    cx.executor().allow_parking();
    let backend =
        irori_services::Backend::start_for_tests(|_, _| Vec::new()).expect("backend starts");
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::state::AppState::install(backend.clone(), cx);
        crate::models::install(cx);
        let ctrl = controller(cx);
        let label = SharedString::from("settings-art-video-kh");
        let other = SharedString::from("settings-art-video-other");
        let make_frame = |r: u8| irori_services::media::Frame {
            width: 2,
            height: 2,
            bgra: vec![r; 2 * 2 * 4],
            position: Duration::ZERO,
        };
        ctrl.update(cx, |this, cx| {
            this.audition_gen += 1;
            let gen1 = this.audition_gen;
            this.audition_label = Some(label.clone());
            assert!(this.audition_frame(&label).is_none());

            // Frame arrival populates `audition_frame` only for the matching label.
            assert!(this.push_audition_frame(gen1, make_frame(42), cx));
            assert!(this.audition_frame(&label).is_some());
            assert!(this.audition_frame(&other).is_none());

            // A second frame rotates the first into `audition_retired` cleanly.
            assert!(this.push_audition_frame(gen1, make_frame(99), cx));
            assert!(this.audition_frame(&label).is_some());
            assert!(this.audition_retired.is_some());

            // Finishing audition clears frame, retired image, and label.
            this.finish_audition(gen1, cx);
            assert!(this.audition_label().is_none());
            assert!(this.audition_frame(&label).is_none());
            assert!(this.audition_retired.is_none());

            // `stop_audition` bumps generation so stale frames are rejected.
            this.audition_gen += 1;
            let gen2 = this.audition_gen;
            this.audition_label = Some(label.clone());
            assert!(this.push_audition_frame(gen2, make_frame(7), cx));
            this.stop_audition(cx);
            assert!(this.audition_frame(&label).is_none());
            assert!(!this.push_audition_frame(gen2, make_frame(8), cx));
            assert!(this.audition_frame(&label).is_none());
        });
    });
}

#[test]
fn media_picker_audition_request_separates_video_from_audio() {
    use crate::media_picker::{MediaKind, audition_request, is_video_path};

    let video_path = r"C:\clips\kh_final_mix.mp4";
    assert!(is_video_path(std::path::Path::new(video_path)));
    let video = audition_request(MediaKind::Video, video_path, 0.5);
    assert_eq!(
        video.video_path.as_deref(),
        Some(std::path::Path::new(video_path))
    );
    assert!(video.audio_path.is_none());
    assert_eq!(video.width, 640);
    assert!(video.loop_single);
    assert_eq!(video.volume, Some(0.5));

    let audio_path = r"C:\music\dearly_beloved.mp3";
    assert!(!is_video_path(std::path::Path::new(audio_path)));
    let audio = audition_request(MediaKind::Audio, audio_path, 0.4);
    assert!(audio.video_path.is_none());
    assert_eq!(
        audio.audio_path.as_deref(),
        Some(std::path::Path::new(audio_path))
    );
    assert_eq!(audio.width, 0);
    assert!(!audio.loop_single);
    assert_eq!(audio.volume, Some(0.4));
}
