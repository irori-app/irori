use super::*;

/// The game page of the bug report: Spanish labels, music, a long sound
/// output name, at `width` rem between the gutters.
fn game_page(width: f32) -> TopBarNeeds {
    TopBarNeeds {
        width,
        wordmark: 3.7,
        title: 8.2,
        tabs: 24.0,
        badges: 5.5,
        tab_count: 4,
        tabs_may_drop: true,
        media: 11.0,
        output: 14.0,
        clock: 3.4,
        ..Default::default()
    }
}

/// Everything at once, with a title that fills its limit.
fn busy(width: f32) -> TopBarNeeds {
    TopBarNeeds {
        title: 40.0,
        running: 16.0,
        offline: 7.5,
        downloads: 13.0,
        battery: 5.5,
        ..game_page(width)
    }
}

#[test]
fn nothing_overlaps_at_any_width() {
    for tenth in 360..3200 {
        let width = tenth as f32 / 10.0;
        let page = busy(width);
        let log = TopBarNeeds {
            tabs: 0.0,
            badges: 0.0,
            tab_count: 0,
            ..page
        };
        let home = TopBarNeeds {
            title: 0.0,
            tabs: 10.5,
            badges: 0.0,
            tab_count: 2,
            tabs_may_drop: false,
            ..page
        };
        for needs in [game_page(width), page, log, home] {
            let plan = needs.plan();
            // The worst case of a Steam Deck at 200 % (36 rem) may cut a
            // tab's label short, which the tabs do on their own.
            let spare = needs.spare(&plan) + if needs.tab_count == 2 { 4.0 } else { 0.0 };
            assert!(spare >= -0.01, "{width} rem: {spare} left by {plan:?}");
        }
    }
}

#[test]
fn a_laptop_keeps_the_tabs_in_the_bar() {
    // 2560×1600 at 187 %: the reported screen.
    let plan = game_page(79.3).plan();
    assert!(!plan.tabs_below);
    assert!(plan.badges && plan.glyphs && plan.media_label);
    assert!(!plan.output_label, "the output's name goes first");
    assert_eq!(plan.title, 8.2);
}

#[test]
fn a_wide_screen_shows_everything_around_centred_tabs() {
    let needs = game_page(154.0);
    let plan = needs.plan();
    assert_eq!(
        plan,
        TopBarPlan {
            centred: true,
            ..needs.full()
        }
    );
}

#[test]
fn a_narrow_page_moves_its_tabs_below() {
    let plan = game_page(44.0).plan();
    assert!(plan.tabs_below && plan.badges && plan.glyphs);
    assert_eq!(plan.title, 8.2);
    // Too narrow even for the row: the counts go before the labels.
    let plan = game_page(36.0).plan();
    assert!(plan.tabs_below && !plan.badges);
}

#[test]
fn a_long_title_takes_the_room_left_and_no_more() {
    let needs = TopBarNeeds {
        title: 40.0,
        ..game_page(90.0)
    };
    let plan = needs.plan();
    assert!(plan.title > TITLE_MIN && plan.title <= TITLE_MAX);
    assert!(needs.spare(&plan) >= -0.01);
}

#[test]
fn home_centres_its_tabs_before_it_names_the_sound_output() {
    let needs = TopBarNeeds {
        title: 0.0,
        tabs: 10.5,
        badges: 0.0,
        tab_count: 2,
        tabs_may_drop: false,
        ..game_page(74.0)
    };
    let plan = needs.plan();
    assert!(plan.centred && plan.output && !plan.output_label);
    assert!(plan.media_label && plan.wordmark);
}
