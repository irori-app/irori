use super::*;
use irori_packs::desktop::Inheritance as _;
#[test]
fn independent_filters_do_not_require_global_library_selection() {
    let game = |f| accepts(f, false, true, true, false, true);
    for f in [
        Filter::All,
        Filter::Recent,
        Filter::Store,
        Filter::MostPlayed,
        Filter::Favourites,
    ] {
        assert!(game(f));
    }
    for f in [Filter::Unplayed, Filter::Category, Filter::Installed] {
        assert!(!game(f));
    }
}
#[test]
fn ordering_changes_only_with_source_filter_or_seed() {
    let mut p = Part::new(Source::Shelf);
    p.filter = Filter::MostPlayed;
    assert!(distance(&p, None, 99, 0, "one") > distance(&p, None, 22, 0, "two"));
    p.filter = Filter::Recent;
    assert!(
        distance(&p, Some("2026-01-01"), 1, 0, "one")
            > distance(&p, Some("2024-01-01"), 22, 0, "two")
    );
    p.source = Source::Random;
    assert_eq!(
        distance(&p, None, 0, 1, "one"),
        distance(&p, None, 12, 1, "one")
    );
    assert_ne!(
        distance(&p, None, 0, 1, "one"),
        distance(&p, None, 0, 2, "one")
    );
}
#[test]
fn activity_window_ignores_future_and_invalid_records() {
    let now = chrono::Local::now();
    let day = |n| activity_day(&(now - chrono::Duration::days(n)).to_rfc3339());
    assert_eq!(day(0), Some(0));
    assert_eq!(day(50), None);
    assert_eq!(day(-3), None);
    assert_eq!(activity_day("bad"), None);
}

#[test]
fn rediscovery_cutoffs() {
    let date = Some("1970-01-01T00:00:00Z");
    for days in [30, 90, 180] {
        assert!(discover(&days.to_string(), date, 1, None, days * 86400));
        assert!(!discover(
            &days.to_string(),
            date,
            1,
            None,
            days * 86400 - 1
        ));
    }
    assert!(!discover("90", None, 0, None, 99999999));
    assert!(discover("new", None, 0, None, 0));
    assert!(!discover("paused", date, 60, Some((4, 4)), 99999999));
    assert!(discover("near", date, 0, Some((4, 5)), 0));
    assert!(!discover("near", date, 0, Some((5, 5)), 0));
}

#[test]
fn carousels_have_independent_controls() {
    let mut live = Live {
        slide: 7,
        ..Default::default()
    };
    live.advance(3);
    assert_eq!(live.position(0, false), 0);
    assert_eq!(live.position(0, true), 7);
    assert_eq!(live.position(3, false), 1);
    assert_eq!(live.position(3, true), 8);
}

#[test]
fn query_ranges_alternatives_exclusions_and_parameters() {
    let q: Query=serde_json::from_value(serde_json::json!({
        "all":{"favourite":true,"installed":true,"idle_days":"rest","achievements_min":80,"achievements_max":99},
        "any":[{"genre":"RPG"},{"store":"steam"}],"exclude":[{"minutes_min":1800}],"limit":4,"order":"achievements"
    })).unwrap();
    let mut k = Kit::default();
    k.params.insert("rest".to_owned(), 30);
    assert!(!q.resolved(None));
    assert!(q.resolved(Some(&k)));
    let mut f = Facts {
        favourite: true,
        installed: true,
        idle_days: Some(30),
        achievements: Some(80),
        store: "steam",
        ..Default::default()
    };
    assert!(q.accepts(&f, Some(&k)));
    for pct in [None, Some(100), Some(79)] {
        f.achievements = pct;
        assert!(!q.accepts(&f, Some(&k)));
    }
    f.achievements = Some(99);
    f.minutes = 1800;
    assert!(!q.accepts(&f, Some(&k)));
    f.minutes = 1799;
    f.idle_days = Some(29);
    assert!(!q.accepts(&f, Some(&k)));
    assert_eq!(percentage(5, 0), None);
    assert_eq!(percentage(17, 20), Some(85));
    assert_eq!(
        days_since(Some("1970-01-01T00:00:00Z"), 86400 * 31),
        Some(31)
    );
}
#[test]
fn bounded_query_on_empty_single_and_ten_thousand_games() {
    use crate::host::models::{CategoryIndex, LibrarySnapshot, UserData};
    let mut library = LibrarySnapshot::default();
    let mut user = UserData::default();
    let cats = CategoryIndex::default();
    let p:Part=serde_json::from_value(serde_json::json!({"source":"shelf","binding":{"query":{"all":{"installed":true},"limit":4,"order":"title"}}})).unwrap();
    let scan = |lib: &LibrarySnapshot, user: &UserData| {
        let mut r = Reading::default();
        scan::Projection {
            games: lib,
            user,
            cats: &cats,
            trophies: None,
            kit: None,
            now: 0,
            seed: 0,
        }
        .run(&p, None, &mut r);
        r
    };
    assert_eq!(scan(&library, &user).count, 0);
    for i in (0..10000).rev() {
        let g = Arc::new(GameInfo {
            runner: Some(crate::host::Runner::Steam),
            app_name: i.to_string(),
            title: format!("g{i:05}"),
            is_installed: true,
            ..Default::default()
        });
        if i == 0 {
            user.hidden.insert(g.id().key());
        }
        library.games.push(g);
        if i == 9999 {
            assert_eq!(scan(&library, &user).games.len(), 1);
        }
    }
    let r = scan(&library, &user);
    assert_eq!(r.count, 9999);
    assert_eq!(
        r.games.iter().map(|g| g.title.as_str()).collect::<Vec<_>>(),
        ["g00001", "g00002", "g00003", "g00004"]
    );
}
#[test]
fn overrides_keep_local_cell_and_receive_updates() {
    let original:Panel=serde_json::from_value(serde_json::json!({"version":1,"rows":1,"desk":{"kit":{"namespace":"example"}},"tiles":[{"id":"clock","span":1,"parts":[{"source":"clock"}]}]})).unwrap();
    let mut local = original.clone();
    local.base = Some(Box::new(original.snapshot()));
    local.tiles[0].layout.cell = Some(3);
    let mut new = original;
    new.tiles[0].span = 2;
    new.desk.search.width = 42;
    let mut extra = Tile::new(Source::Count);
    extra.id = "stats".into();
    new.tiles.push(extra);
    let local = Arc::new(local);
    let result = Panel::resolve(Some(&local), Some(&Arc::new(new.clone()))).unwrap();
    assert_eq!(result.tiles[0].layout.cell, Some(3));
    assert_eq!(result.tiles[0].span, 2);
    assert_eq!(result.desk.search.width, 42);
    assert_eq!(result.tiles.len(), 2);
    new.desk.kit.as_mut().unwrap().namespace = "other".into();
    let next = Arc::new(new);
    assert!(Arc::ptr_eq(
        &next,
        &Panel::resolve(Some(&local), Some(&next)).unwrap()
    ));
}
#[test]
fn closed_author_contract_and_legacy_layout() {
    let legacy = Panel::default();
    let value = serde_json::to_value(&legacy).unwrap();
    assert_eq!(value, serde_json::json!({"version":1,"rows":1,"tiles":[]}));
    for binding in [
        serde_json::json!({"click":"exec"}),
        serde_json::json!({"query":{"limit":7}}),
        serde_json::json!({"query":{"any":vec![serde_json::json!({});9]}}),
        serde_json::json!({"format":"a".repeat(181)}),
    ] {
        let raw = serde_json::json!({"version":1,"rows":1,"tiles":[{"span":1,"parts":[{"source":"shelf","binding":binding}]}]});
        assert!(serde_json::from_value::<Panel>(raw).is_err());
    }
    let mut p = Panel::default();
    let mut tile = Tile::new(Source::Shelf);
    tile.id = "duplicate".into();
    p.tiles = vec![tile; 2];
    assert!(!p.valid());
}
