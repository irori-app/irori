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
        crate::init(backend.clone(), cx);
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
            let prefs = irori_core::settings::AmbientMediaPrefs {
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
            let mut prefs = irori_core::settings::AmbientMediaPrefs {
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
