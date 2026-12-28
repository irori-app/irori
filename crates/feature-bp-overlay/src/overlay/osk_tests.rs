use super::*;
use gpui_kit::TestAppContext;
use irori_core::activity::Origin;
use irori_core::{GameId, Runner};

#[gpui_kit::test]
fn live_keyboard_releases_on_ambiguity_and_relaunch(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let backend = crate::test_support::start_backend();
    let game = GameId::new(Runner::Gog, "one");
    let other = GameId::new(Runner::Steam, "two");
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(), cx);
        irori_ui_bigpicture::register_catalogs();
    });
    let open = |cx: &mut TestAppContext| {
        cx.update(|cx| open_live(OskState::for_in_game(), false, cx).unwrap());
        cx.run_until_parked();
    };
    let passive = backend.session_for_tests(&game, Origin::External).unwrap();
    open(cx);
    cx.read(|cx| assert!(!is_open(cx)));
    drop(passive);
    let launch = backend.session_for_tests(&game, Origin::Recovered).unwrap();
    open(cx);
    cx.read(|cx| assert_eq!(active_target(cx).unwrap().game, game));
    let second = backend
        .session_for_tests(&other, Origin::Recovered)
        .unwrap();
    cx.run_until_parked();
    cx.read(|cx| assert!(!is_open(cx)));
    drop(second);
    open(cx);
    cx.update(toggle_dock_edge);
    cx.read(|cx| assert_eq!(active_target(cx).unwrap().generation, launch.generation()));
    drop(launch);
    let _again = backend.session_for_tests(&game, Origin::Recovered).unwrap();
    cx.run_until_parked();
    cx.read(|cx| assert!(!is_open(cx)));
}
