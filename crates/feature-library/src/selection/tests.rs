use super::*;
use irori_core::Runner;

fn order(n: usize) -> Vec<Arc<GameInfo>> {
    (0..n)
        .map(|i| {
            Arc::new(GameInfo {
                runner: Some(Runner::Gog),
                app_name: i.to_string(),
                title: format!("Game {i}"),
                ..Default::default()
            })
        })
        .collect()
}

fn id(i: usize) -> GameId {
    GameId::new(Runner::Gog, i.to_string())
}

fn picked(s: &Selection, order: &[Arc<GameInfo>]) -> Vec<String> {
    s.games(order).iter().map(|g| g.app_name.clone()).collect()
}

#[test]
fn toggles_and_extends_ranges_from_the_anchor() {
    let order = order(6);
    let mut s = Selection::default();
    assert!(!s.is_active());
    s.toggle(&id(1));
    assert!(s.is_active());
    s.extend_to(&id(4), &order);
    assert_eq!(picked(&s, &order), ["1", "2", "3", "4"]);
    // Backwards from the same anchor adds, never removes.
    s.extend_to(&id(0), &order);
    assert_eq!(picked(&s, &order), ["0", "1", "2", "3", "4"]);
    s.toggle(&id(2));
    assert_eq!(picked(&s, &order), ["0", "1", "3", "4"]);
}

#[test]
fn shift_click_without_an_anchor_picks_one() {
    let order = order(3);
    let mut s = Selection::default();
    s.extend_to(&id(2), &order);
    assert_eq!(picked(&s, &order), ["2"]);
}

#[test]
fn shift_steps_pick_a_range_that_follows_the_focus() {
    let order = order(8);
    let mut s = Selection::default();
    // A pick made before the range stays.
    s.toggle(&id(7));
    s.end_range();
    s.extend_range(&id(2), &id(3), &order);
    assert_eq!(picked(&s, &order), ["2", "3", "7"]);
    s.extend_range(&id(3), &id(5), &order);
    assert_eq!(picked(&s, &order), ["2", "3", "4", "5", "7"]);
    // Stepping back unpicks what the range leaves, past its start too.
    s.extend_range(&id(5), &id(1), &order);
    assert_eq!(picked(&s, &order), ["1", "2", "7"]);
    // A plain move ends the range: the next one begins where it is.
    s.end_range();
    s.extend_range(&id(5), &id(6), &order);
    assert_eq!(picked(&s, &order), ["1", "2", "5", "6", "7"]);
    // Ticking one game ends it too.
    s.toggle(&id(0));
    s.extend_range(&id(3), &id(4), &order);
    assert_eq!(picked(&s, &order), ["0", "1", "2", "3", "4", "5", "6", "7"]);
    assert!(s.is_active());
}

#[test]
fn hidden_games_drop_out_and_end_resets() {
    let all = order(4);
    let mut s = Selection::default();
    s.select_all(&all);
    assert_eq!(s.len(), 4);
    s.keep_shown(&all[..2]);
    assert_eq!(picked(&s, &all), ["0", "1"]);
    s.clear();
    assert!(s.is_empty() && s.is_active());
    s.end();
    assert!(!s.is_active());
}

#[test]
fn every_change_to_the_picks_moves_the_revision() {
    let all = order(4);
    let mut s = Selection::default();
    let mut last = s.revision();
    let mut changed = |s: &Selection| {
        let moved = s.revision() != last;
        last = s.revision();
        moved
    };
    s.toggle(&id(0));
    assert!(changed(&s));
    s.select_all(&all);
    assert!(changed(&s));
    s.keep_shown(&all);
    assert!(!changed(&s), "nothing dropped");
    s.keep_shown(&all[..1]);
    assert!(changed(&s));
    s.end();
    assert!(changed(&s));
}
