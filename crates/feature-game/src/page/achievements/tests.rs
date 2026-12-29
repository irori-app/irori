use std::rc::Rc;

use gpui_kit::component::{VirtualListScrollHandle, v_flex, v_virtual_list};
use gpui_kit::{
    Context, IntoElement, ParentElement, Pixels, Size, Styled, Window, div, px, rems, size,
};
use irori_core::achievement_sets::sets;
use irori_core::{Achievement, AchievementGroup};

use super::*;

fn a(id: &str, rarity: f32, unlocked: Option<&str>) -> Achievement {
    Achievement {
        id: id.into(),
        rarity,
        visible: true,
        unlocked_at: unlocked.map(String::from),
        ..Default::default()
    }
}

#[test]
fn order_and_filter() {
    let mut close = a("close", 1.0, None);
    close.progress = Some(0.9);
    let list = vec![
        a("rare", 1.0, None),
        a("old", 50.0, Some("2020-01-01T00:00:00Z")),
        a("common", 80.0, None),
        a("new", 10.0, Some("2024-01-01T00:00:00Z")),
        close,
    ];
    let ids = |f| {
        arrange(&list, f)
            .into_iter()
            .map(|ix| list[ix].id.as_str())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        ids(AchievementFilter::All),
        ["new", "old", "close", "common", "rare"]
    );
    assert_eq!(ids(AchievementFilter::Unlocked), ["new", "old"]);
    assert_eq!(ids(AchievementFilter::Locked), ["close", "common", "rare"]);
}

#[test]
fn summary_counts_points_hidden_and_rarity_tiers() {
    let mut hidden = a("hidden", 90.0, None);
    hidden.visible = false;
    let mut hard = a("hard", 2.0, None);
    hard.hardcore_unlocked_at = Some("2024-02-01T00:00:00Z".into());
    hard.points = 25;
    let mut easy = a("easy", 60.0, Some("2023-01-01T00:00:00Z"));
    easy.points = 5;
    let mut locked = a("locked", 30.0, None);
    locked.points = 10;
    let list = vec![hidden, hard, easy, locked];
    let s = Summary::of(&list);
    assert_eq!((s.total, s.unlocked, s.hardcore, s.hidden), (4, 2, 1, 1));
    assert_eq!((s.points_unlocked, s.points_total), (30, 40));
    assert_eq!(
        s.rarity_counts,
        [
            (RarityTier::UltraRare, 1, 1),
            (RarityTier::Rare, 0, 0),
            (RarityTier::Uncommon, 0, 1),
            (RarityTier::Common, 1, 2),
        ]
    );
    assert_eq!(s.percent(), Some(50.0));
}

#[test]
fn partial_records_keep_rows_without_a_percentage_or_completed_sets() {
    let mut partial = vec![
        in_set(
            a("WIN", 1.0, Some("2024-01-01T00:00:00Z")),
            "1",
            "Base",
            None,
            0,
        ),
        in_set(
            a("BONUS", 2.0, Some("2024-01-01T00:00:00Z")),
            "2",
            "Bonus",
            None,
            1,
        ),
    ];
    for item in &mut partial {
        item.partial_catalogue = true;
    }
    let summary = Summary::of(&partial);
    assert_eq!(summary.unlocked, 2);
    assert_eq!(summary.percent(), None);
    assert!(sets(&partial).is_empty());
    assert_eq!(arrange(&partial, AchievementFilter::Unlocked).len(), 2);
}

#[test]
fn rarity_tier_classifies_and_filters_views() {
    assert_eq!(RarityTier::classify(0.5), RarityTier::UltraRare);
    assert_eq!(RarityTier::classify(9.9), RarityTier::UltraRare);
    assert_eq!(RarityTier::classify(10.0), RarityTier::Rare);
    assert_eq!(RarityTier::classify(24.9), RarityTier::Rare);
    assert_eq!(RarityTier::classify(25.0), RarityTier::Uncommon);
    assert_eq!(RarityTier::classify(49.9), RarityTier::Uncommon);
    assert_eq!(RarityTier::classify(50.0), RarityTier::Common);
    assert_eq!(RarityTier::classify(0.0), RarityTier::Common);

    let list = vec![
        a("ultra", 4.5, None),
        a("rare", 18.0, Some("2024-01-01T00:00:00Z")),
        a("uncommon", 38.1, Some("2024-02-01T00:00:00Z")),
        a("common", 75.0, None),
    ];
    let view = ListView {
        rarity: Some(RarityTier::UltraRare),
        ..ListView::default()
    };
    let out: Vec<&str> = arrange_view(&list, &view, |_| true)
        .into_iter()
        .map(|ix| list[ix].id.as_str())
        .collect();
    assert_eq!(out, ["ultra"]);
}

#[test]
fn latest_unlocked_and_next_up_pick_expected_achievements() {
    let mut hidden = a("hidden", 95.0, None);
    hidden.visible = false;
    let mut unearnable = a("dlc", 90.0, None);
    unearnable.group = Some(AchievementGroup {
        id: "dlc".into(),
        name: "DLC".into(),
        achievable: Some(false),
        ..Default::default()
    });
    let mut progress = a("progress", 12.0, None);
    progress.progress = Some(0.6);
    let list = vec![
        hidden,
        unearnable,
        a("old", 40.0, Some("2022-05-01T00:00:00Z")),
        a("newest", 38.1, Some("2024-08-10T12:00:00Z")),
        a("common-locked", 72.0, None),
        progress,
    ];
    assert_eq!(
        latest_unlocked(&list).map(|x| x.id.as_str()),
        Some("newest")
    );
    assert_eq!(
        next_up_achievement(&list).map(|x| x.id.as_str()),
        Some("progress")
    );

    let only_locked = vec![a("hard", 5.0, None), a("easy", 65.0, None)];
    assert_eq!(latest_unlocked(&only_locked), None);
    assert_eq!(
        next_up_achievement(&only_locked).map(|x| x.id.as_str()),
        Some("easy")
    );
}

fn in_set(mut a: Achievement, id: &str, name: &str, dlc: Option<&str>, order: u32) -> Achievement {
    a.group = Some(AchievementGroup {
        id: id.into(),
        name: name.into(),
        dlc_app_id: dlc.map(String::from),
        order,
        ..Default::default()
    });
    a
}

#[test]
fn groups_rows_by_set_with_progress() {
    let list = vec![
        in_set(
            a("dlc-locked", 5.0, None),
            "2",
            "The Island",
            Some("1500"),
            1,
        ),
        in_set(
            a("base-old", 50.0, Some("2020-01-01T00:00:00Z")),
            "1",
            "Base game",
            None,
            0,
        ),
        in_set(
            a("dlc-done", 9.0, Some("2024-01-01T00:00:00Z")),
            "2",
            "The Island",
            Some("1500"),
            1,
        ),
        in_set(a("base-locked", 70.0, None), "1", "Base game", None, 0),
        a("loose", 1.0, None),
    ];
    let sets = sets(&list);
    let summary: Vec<_> = sets
        .iter()
        .map(|s| {
            (
                s.group.as_ref().map(|g| g.name.as_str()),
                s.unlocked,
                s.total,
            )
        })
        .collect();
    assert_eq!(
        summary,
        [
            (Some("Base game"), 1, 2),
            (Some("The Island"), 1, 2),
            (None, 0, 1)
        ]
    );
    let ids = |f| {
        rows(&list, &ListView::of(f), &sets, |_| true)
            .into_iter()
            .map(|r| match r {
                Row::Set(s) => format!("#{s}"),
                Row::Item(ix) => list[ix].id.clone(),
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        ids(AchievementFilter::All),
        [
            "#0",
            "base-old",
            "base-locked",
            "#1",
            "dlc-done",
            "dlc-locked",
            "#2",
            "loose"
        ]
    );
    // A set the filter empties loses its heading too.
    assert_eq!(
        ids(AchievementFilter::Unlocked),
        ["#0", "base-old", "#1", "dlc-done"]
    );
    assert!(!sets[0].complete());
}

#[test]
fn marks_sets_the_player_cant_earn_or_completed() {
    let owned = |a: Achievement, completed_at: Option<&str>| {
        let mut a = in_set(a, "1", "Base game", None, 0);
        let g = a.group.as_mut().unwrap();
        g.achievable = Some(true);
        g.completed_at = completed_at.map(String::from);
        a
    };
    let not_owned = |a: Achievement| {
        let mut a = in_set(a, "2", "The Island", Some("1500"), 1);
        a.group.as_mut().unwrap().achievable = Some(false);
        a
    };
    let mut close = a("dlc-close", 80.0, None);
    close.progress = Some(0.9);
    let list = vec![
        owned(
            a("base", 50.0, Some("2024-01-01T00:00:00Z")),
            Some("2024-01-01T00:00:00Z"),
        ),
        owned(a("base-left", 1.0, None), Some("2024-01-01T00:00:00Z")),
        not_owned(close),
        not_owned(a("dlc-old", 9.0, Some("2020-01-01T00:00:00Z"))),
    ];
    let sets = sets(&list);
    assert_eq!(sets.len(), 2);
    assert!(sets[0].complete() && !sets[0].unearnable());
    assert_eq!(sets[0].completed_at(), Some("2024-01-01T00:00:00Z"));
    assert!(sets[1].unearnable() && !sets[1].complete());
    assert_eq!((sets[1].unlocked, sets[1].total), (1, 2));
    assert!(list[2].is_unearnable() && !list[3].is_unearnable());

    let s = Summary::of(&list);
    assert_eq!((s.total, s.unlocked, s.unearnable), (4, 2, 1));
    assert_eq!(
        next_up_achievement(&list).map(|x| x.id.as_str()),
        Some("base-left")
    );
    assert_eq!(
        rows(
            &list,
            &ListView::of(AchievementFilter::Locked),
            &sets,
            |_| true
        ),
        [Row::Set(0), Row::Item(1), Row::Set(1), Row::Item(2)]
    );
}

#[test]
fn one_set_or_none_keeps_a_plain_list() {
    let plain = vec![a("x", 1.0, None), a("y", 2.0, Some("2024-01-01T00:00:00Z"))];
    assert!(sets(&plain).is_empty());
    assert_eq!(
        rows(&plain, &ListView::of(AchievementFilter::All), &[], |_| true),
        [Row::Item(1), Row::Item(0)]
    );
    let base_only: Vec<_> = plain
        .into_iter()
        .map(|x| in_set(x, "1", "Base game", None, 0))
        .collect();
    assert!(sets(&base_only).is_empty());
}

#[test]
fn searches_and_sorts_without_spoiling_hidden_ones() {
    let mut boss = a("boss", 2.0, Some("2024-01-01T00:00:00Z"));
    boss.name = "Beat the Boss".into();
    boss.points = 5;
    let mut secret = a("secret", 0.0, None);
    secret.name = "Boss Rush".into();
    secret.visible = false;
    let mut common = a("common", 70.0, None);
    common.name = "Arrive".into();
    common.description = "Reach the boss's door".into();
    common.points = 20;
    let list = vec![boss, secret, common];
    let covered = |a: &Achievement| a.visible || a.is_unlocked();
    let ids = |view: &ListView, shows: &dyn Fn(&Achievement) -> bool| {
        arrange_view(&list, view, shows)
            .into_iter()
            .map(|ix| list[ix].id.as_str())
            .collect::<Vec<_>>()
    };
    let search = |query: &str, sort| ListView {
        query: query.into(),
        sort,
        ..ListView::default()
    };
    assert_eq!(
        ids(&search(" BOSS ", AchievementSort::Suggested), &covered),
        ["boss", "common"],
        "name or description, any case; the covered one stays out"
    );
    assert_eq!(
        ids(&search("boss", AchievementSort::Suggested), &|_| true),
        ["boss", "common", "secret"],
        "revealed, it is found"
    );
    assert_eq!(
        ids(&search("", AchievementSort::Name), &covered),
        ["common", "boss", "secret"],
        "covered names sort last"
    );
    assert_eq!(
        ids(&search("", AchievementSort::Rarest), &covered),
        ["boss", "common", "secret"],
        "unknown rarity last"
    );
    assert_eq!(
        ids(&search("", AchievementSort::Common), &covered),
        ["common", "boss", "secret"]
    );
    assert_eq!(
        ids(&search("", AchievementSort::Points), &covered),
        ["common", "boss", "secret"]
    );
}

#[gpui_kit::test]
fn scrolling_overflowing_achievement_list_does_not_scroll_outer_page(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::{
        InteractiveElement as _, Render, ScrollDelta, ScrollHandle, ScrollWheelEvent,
        StatefulInteractiveElement as _, TouchPhase, VisualTestContext, point,
    };

    struct NestedScrollHarness {
        outer: ScrollHandle,
        inner: VirtualListScrollHandle,
        row_count: usize,
        sizes: Rc<Vec<Size<Pixels>>>,
    }

    impl Render for NestedScrollHarness {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let list_rems = self.row_count.min(VISIBLE_ROWS) as f32 * ROW_REMS;
            let rows = v_virtual_list(
                cx.entity(),
                "achievement-rows-test",
                self.sizes.clone(),
                |_, range, _, _| {
                    range
                        .map(|ix| div().h(rems(ROW_REMS)).child(format!("row {ix}")))
                        .collect::<Vec<_>>()
                },
            )
            .track_scroll(&self.inner)
            .size_full();
            let frame = achievement_list_frame(list_rems, self.row_count > VISIBLE_ROWS, rows, cx)
                .debug_selector(|| "achievement-list-frame".into());
            let _ = window;
            div()
                .id("game-page-scroll-test")
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&self.outer)
                .child(v_flex().w_full().child(frame).child(div().h(px(1200.))))
        }
    }

    cx.update(gpui_kit::component::init);

    let run_case = |cx: &mut gpui_kit::TestAppContext, row_count: usize| -> (Pixels, Pixels) {
        let outer = ScrollHandle::new();
        let inner = VirtualListScrollHandle::new();
        let window = cx.open_window(size(px(600.), px(500.)), |window, _| {
            let row_h = window.rem_size() * ROW_REMS;
            NestedScrollHarness {
                outer: outer.clone(),
                inner: inner.clone(),
                row_count,
                sizes: Rc::new(vec![size(px(0.), row_h); row_count]),
            }
        });
        let mut vcx = VisualTestContext::from_window(window.into(), cx);
        vcx.update(|window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        });
        vcx.run_until_parked();

        let bounds = vcx
            .debug_bounds("achievement-list-frame")
            .expect("achievement list frame rendered");
        vcx.simulate_event(ScrollWheelEvent {
            position: bounds.center(),
            delta: ScrollDelta::Pixels(point(px(0.), px(-120.))),
            modifiers: gpui_kit::Modifiers::none(),
            touch_phase: TouchPhase::Moved,
        });
        vcx.update(|window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        });
        vcx.run_until_parked();
        (inner.offset().y, outer.offset().y)
    };

    let (inner_y, outer_y) = run_case(cx, VISIBLE_ROWS + 6);
    assert!(
        inner_y < px(0.),
        "expected inner achievement list to scroll, got {inner_y:?}"
    );
    assert_eq!(
        outer_y,
        px(0.),
        "outer game page must not scroll while scrolling the achievement list"
    );

    let (inner_y_short, outer_y_short) = run_case(cx, 3);
    assert!(
        inner_y_short >= px(-2.),
        "short achievement list should not scroll beyond its 2px border slack, got {inner_y_short:?}"
    );
    assert!(
        outer_y_short < px(-50.),
        "outer game page should scroll when the achievement list fits without overflow, got {outer_y_short:?}"
    );
}
