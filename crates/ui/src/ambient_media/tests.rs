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
fn desktop_focus_blur_clear_and_quick_toggle_mute_keep_single_stream_state(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.executor().allow_parking();
    let paths_root =
        std::env::temp_dir().join(format!("irori-ui-ambient-desktop-{}", std::process::id()));
    let _ = irori_core::Paths::init(irori_core::Paths::under(&paths_root));
    let backend =
        irori_services::Backend::start_for_tests(|_, _| Vec::new()).expect("backend starts");
    backend.settings.update_app(|s| {
        s.ambient_media.scope = irori_settings_schema::AmbientMediaScope::Both;
        s.ambient_media.global_music = Some("/tmp/cool_edge.mp3".into());
    });

    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::init(backend.clone(), cx);
        let ctrl = controller(cx);
        ctrl.update(cx, |this, cx| {
            this.set_surface(Surface::Desktop, cx);
            this.set_desktop_route_allowed(true, cx);
            this.set_window_active(Surface::Desktop, true, cx);

            let key = queue::BgmSource::Global.key();
            let path = PathBuf::from("/tmp/cool_edge.mp3");
            let label = SharedString::from("Cool Edge");

            // Seed an active BGM track as if the settle timer fired and started playback.
            this.bgm_pending_key = None;
            let gen1 = this.bgm_gen;
            assert!(
                this.pick_bgm_track(
                    bgm::BgmPick {
                        generation: gen1,
                        source_key: &key,
                        source_path: &path,
                        label: &label,
                        kind: MusicSourceKind::Global,
                        is_dir: false,
                        probed_duration: Some(Duration::from_secs(180)),
                        tracks: Vec::new(),
                        saved: None,
                        main_track: None,
                    },
                    cx,
                )
                .is_some()
            );
            assert!(this.now_playing_pill().is_some());

            // 1. Rapid pause / unpause while active keeps the existing BGM entry
            // and never schedules a duplicate pending stream.
            this.toggle_mute(cx);
            assert!(this.is_muted());
            assert!(this.bgm.is_some());
            assert!(this.bgm_pending_key.is_none());
            this.toggle_mute(cx);
            assert!(!this.is_muted());
            assert!(this.bgm.is_some());
            assert!(this.bgm_pending_key.is_none());

            // 2. Losing window focus (blur / virtual desktop switch) stops BGM,
            // clears the pill, and records SavedPos; returning schedules once.
            this.set_window_active(Surface::Desktop, false, cx);
            assert!(this.bgm.is_none());
            assert!(this.now_playing_pill().is_none());
            assert!(this.saved_positions.contains_key(&key));

            this.set_window_active(Surface::Desktop, true, cx);
            assert_eq!(this.bgm_pending_key.as_deref(), Some(key.as_str()));

            // Repeated blur/focus cycles never accumulate stale active state.
            this.set_window_active(Surface::Desktop, false, cx);
            assert!(this.bgm.is_none());
            assert!(this.bgm_pending_key.is_none());
            this.set_window_active(Surface::Desktop, true, cx);
            assert_eq!(this.bgm_pending_key.as_deref(), Some(key.as_str()));
        });
    });

    // 3. Clearing library music stops BGM and removes any pending schedule.
    backend.settings.update_app(|s| {
        s.ambient_media.global_music = None;
    });
    cx.update(|cx| {
        let settings = crate::models::models(cx).settings.clone();
        settings.update(cx, |m, cx| {
            m.app = backend.settings.app();
            cx.notify();
        });
        let ctrl = controller(cx);
        ctrl.update(cx, |this, cx| {
            this.reconcile(cx);
            assert!(this.bgm.is_none());
            assert!(this.bgm_pending_key.is_none());
            assert!(this.now_playing_pill().is_none());
        });
    });
}
