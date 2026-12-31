use super::*;
use gpui_kit::{point, px, size};

#[test]
fn detects_browser_games_only_when_present() {
    let pc = crate::filter::tests::game(Runner::Steam, "1", "Hades", true);
    let snap = crate::filter::tests::snapshot(vec![pc.clone()]);
    assert!(!library_has_browser_games(&snap));

    let mut web = (*crate::filter::tests::game(Runner::Sideload, "2", "GeForce NOW", true)).clone();
    web.browser_url = Some("https://play.geforcenow.com".into());
    let snap_web = crate::filter::tests::snapshot(vec![pc, std::sync::Arc::new(web)]);
    assert!(library_has_browser_games(&snap_web));
}

#[test]
fn detects_cnc_ddraw_games_only_when_1990_to_2003_supported_title_present() {
    let modern = crate::filter::tests::game(Runner::Steam, "1", "Hades", true);
    let mut remaster = (*crate::filter::tests::game(
        Runner::Steam,
        "2",
        "Age of Empires II: Definitive Edition",
        true,
    ))
    .clone();
    remaster.release_date = Some("2019-11-14".into());
    let snap_none =
        crate::filter::tests::snapshot(vec![modern.clone(), std::sync::Arc::new(remaster)]);
    assert!(!library_has_cnc_ddraw_games(&snap_none));

    let mut classic =
        (*crate::filter::tests::game(Runner::Gog, "3", "Command & Conquer: Red Alert 2", true))
            .clone();
    classic.release_date = Some("2000-10-23".into());
    let snap_some = crate::filter::tests::snapshot(vec![modern, std::sync::Arc::new(classic)]);
    assert!(library_has_cnc_ddraw_games(&snap_some));
}

#[test]
fn filters_fit_under_their_button_or_fall_back_near_bottom() {
    let rem = px(16.);
    let chrome = rem * PANEL_CHROME_REM;
    let visible = Bounds::new(point(px(0.), px(0.)), size(px(1000.), px(800.)));
    assert_eq!(
        filters_body_height(visible, Some(px(100.)), rem),
        px(800.) - px(100.) - chrome
    );
    assert_eq!(
        filters_body_height(visible, Some(px(700.)), rem),
        px(400.) - chrome
    );
    let short = Bounds::new(point(px(0.), px(0.)), size(px(1000.), px(200.)));
    assert!(filters_body_height(short, None, rem) <= px(200.));
}

#[test]
fn filters_fit_1080p_below_trigger_including_top_sections() {
    let rem = px(16.);
    let chrome = rem * PANEL_CHROME_REM;
    for anchor_bottom in [px(140.), px(440.), px(560.)] {
        for height in [px(1080.), px(1032.)] {
            let visible = Bounds::new(point(px(0.), px(0.)), size(px(1920.), height));
            let max_h = filters_body_height(visible, Some(anchor_bottom), rem);
            assert!(
                max_h >= rem * 10.,
                "unexpectedly cramped for anchor={anchor_bottom:?} height={height:?}: {max_h:?}"
            );
            assert!(
                anchor_bottom + max_h + chrome <= visible.bottom(),
                "overflows {height:?} (would push popover over trigger): anchor={anchor_bottom:?} max_h={max_h:?}"
            );
        }
    }
}

#[test]
fn persisted_part_ignores_query() {
    let a = ViewFilter {
        query: "a".into(),
        ..Default::default()
    };
    let b = ViewFilter {
        query: "b".into(),
        ..Default::default()
    };
    assert_eq!(
        ViewFilter {
            query: String::new(),
            ..a
        },
        ViewFilter {
            query: String::new(),
            ..b
        }
    );
}
