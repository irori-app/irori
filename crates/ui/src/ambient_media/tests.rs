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
