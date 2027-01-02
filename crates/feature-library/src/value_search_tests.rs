use std::collections::HashMap;

use irori_core::{GameInfo, GameMode, Runner};

use super::*;

fn game(app: &str, genres: &[&str], tags: &[&str], modes: &[GameMode]) -> Arc<GameInfo> {
    Arc::new(
        GameInfo {
            runner: Some(Runner::Steam),
            app_name: app.into(),
            title: app.into(),
            genres: genres.iter().map(|s| s.to_string()).collect(),
            store_tags: tags.iter().map(|s| Arc::from(*s)).collect(),
            game_modes: modes.to_vec(),
            developer: Some("Valve".into()),
            publisher: Some("Devolver".into()),
            ..Default::default()
        }
        .finalize(),
    )
}

fn sample() -> (LibrarySnapshot, UserData) {
    let games = vec![
        game(
            "1",
            &["Role-playing", "Action"],
            &["RPG", "Open World", "Action-RPG"],
            &[GameMode::Single],
        ),
        game("2", &["role-playing "], &["Roguelike"], &[GameMode::Coop]),
        game("3", &["Puzzle"], &["Rogue-like"], &[GameMode::Coop]),
        game("4", &["Puzzle"], &[], &[]),
    ];
    let lib = LibrarySnapshot::new(
        1,
        irori_services::copies::Grouped {
            entries: games,
            ..Default::default()
        },
        HashMap::new(),
    );
    let mut user = UserData::default();
    user.hidden.insert("steam:4".into());
    (lib, user)
}

fn all(lib: &LibrarySnapshot, user: &UserData) -> Vec<Candidate> {
    let labels = Labels {
        system: &|s| s.to_uppercase(),
        status: &|s| format!("{s:?}"),
    };
    candidates(lib, user, &labels)
}

#[test]
fn finds_values_of_every_section_with_counts() {
    let (lib, user) = sample();
    let values = all(&lib, &user);
    let found = find(&values, "rogue");
    let names: Vec<(&str, usize)> = found.iter().map(|c| (c.label.as_str(), c.count)).collect();
    // One tag for both spellings, counted per game.
    assert_eq!(names, [("Roguelike", 2)]);
    // Genres are compared like the genre filter; hidden games don't count.
    let rpg = find(&values, "role play");
    assert_eq!(rpg.len(), 1);
    assert_eq!((rpg[0].label.as_str(), rpg[0].count), ("Role-playing", 2));
    assert!(find(&values, "puzzle").iter().all(|c| c.count == 1));
    // Names that start with the text come before those that hold it.
    let rpg_tags = find(&values, "rpg");
    assert_eq!(rpg_tags[0].label, "RPG");
    assert_eq!(rpg_tags[1].label, "Action-RPG");
    // Removed popover sections (game modes, developers, publishers) stay out.
    assert!(find(&values, "coop").is_empty());
    assert!(find(&values, "valve").is_empty());
    assert!(find(&values, "devolver").is_empty());
    assert!(find(&values, "  ").is_empty());
    assert!(find(&values, "zzz").is_empty());
}

#[test]
fn picking_a_value_ticks_it_as_its_section_does() {
    let (lib, user) = sample();
    let values = all(&lib, &user);
    let mut filter = ViewFilter::default();
    for c in find(&values, "rogue") {
        assert!(!c.value.is_picked(&filter));
        c.value.toggle(&mut filter);
        assert!(c.value.is_picked(&filter));
    }
    assert_eq!(filter.tags.len(), 1);
    let genre = find(&values, "role")[0].value.clone();
    genre.toggle(&mut filter);
    assert!(genre.is_picked(&filter));
    genre.toggle(&mut filter);
    assert!(filter.genres.is_empty());
    let status = Value::Status(EffectiveStatus::NotPlayed);
    status.toggle(&mut filter);
    assert!(status.is_picked(&filter));
    status.toggle(&mut filter);
    assert!(filter.statuses.is_empty());
    let sys = Value::System("snes".into());
    sys.toggle(&mut filter);
    assert!(sys.is_picked(&filter));
    sys.toggle(&mut filter);
    assert!(filter.systems.is_empty());
}

#[test]
fn values_are_worked_out_once_per_input() {
    let (lib, user) = sample();
    let user = Arc::new(user);
    let mut cache = ValueCache::default();
    let mut made = 0;
    for _ in 0..3 {
        cache.get(&lib, &user, "en".into(), || {
            made += 1;
            Vec::new()
        });
    }
    cache.get(&lib, &user, "de".into(), || {
        made += 1;
        Vec::new()
    });
    assert_eq!(made, 2);
}

#[test]
fn panel_candidates_find_zero_count_statuses_static_filters_and_sort_group() {
    crate::i18n::register();
    let (lib, user) = sample();
    let sys = |id: &str| id.to_uppercase();
    let status = |s: EffectiveStatus| irori_ui::play_status::label(s).to_string();
    let labels = Labels {
        system: &sys,
        status: &status,
    };
    let all = panel_candidates(&lib, &user, &labels, false, false, false);

    // Even with 0 beaten games, searching "beaten" finds EffectiveStatus::Beaten.
    let beaten = find_for_tab(&all, "beaten", false);
    assert!(
        beaten
            .iter()
            .any(|c| c.value == Value::Status(EffectiveStatus::Beaten)),
        "expected Beaten status in {beaten:?}"
    );

    // Static filters (Install state, Platform, More filters) are searchable.
    assert!(
        find_for_tab(&all, "installed", false)
            .iter()
            .any(|c| c.value == Value::Install(InstallFilter::Installed))
    );
    assert!(
        find_for_tab(&all, "windows", false)
            .iter()
            .any(|c| c.value == Value::Platform(InstallPlatform::Windows))
    );

    // Sort & Group options are searchable and ranked first on the Organize tab.
    let org = find_for_tab(&all, "playtime", true);
    assert!(
        org.first().is_some_and(|c| c.value.section().is_organize()),
        "expected Sort/Group match first on Organize tab: {org:?}"
    );
    assert!(
        org.iter()
            .any(|c| c.value == Value::Sort(LibrarySort::Playtime))
    );
    assert!(
        org.iter()
            .any(|c| c.value == Value::Group(Grouping::Playtime))
    );

    // Toggling Sort and Group updates ViewFilter cleanly.
    let mut filter = ViewFilter::default();
    Value::Sort(LibrarySort::Playtime).toggle(&mut filter);
    assert_eq!(filter.sort, LibrarySort::Playtime);
    Value::Group(Grouping::Store).toggle(&mut filter);
    assert_eq!(filter.group, Grouping::Store);
    Value::Group(Grouping::Store).toggle(&mut filter);
    assert_eq!(filter.group, Grouping::None);
}

#[test]
fn panel_candidates_surfaces_cnc_ddraw_only_when_matching_games_exist() {
    crate::i18n::register();
    let user = UserData::default();
    let system = |id: &str| id.to_owned();
    let status = |s: EffectiveStatus| format!("{s:?}");
    let labels = Labels {
        system: &system,
        status: &status,
    };

    let modern = crate::filter::tests::game(Runner::Steam, "1", "Hades", true);
    let snap_none = crate::filter::tests::snapshot(vec![modern.clone()]);
    let cands_none = panel_candidates(&snap_none, &user, &labels, false, false, false);
    assert!(
        !cands_none
            .iter()
            .any(|c| c.value == Value::Quick(QuickToggle::CncDdraw))
    );

    let mut classic =
        (*crate::filter::tests::game(Runner::Gog, "2", "Command & Conquer: Red Alert 2", true))
            .clone();
    classic.release_date = Some("2000-10-23".into());
    let snap_some = crate::filter::tests::snapshot(vec![modern, std::sync::Arc::new(classic)]);
    let cands_some = panel_candidates(&snap_some, &user, &labels, false, false, false);
    assert!(
        find_for_tab(&cands_some, "ddraw", false)
            .iter()
            .any(|c| c.value == Value::Quick(QuickToggle::CncDdraw))
    );

    let mut filter = ViewFilter::default();
    assert!(!Value::Quick(QuickToggle::CncDdraw).is_picked(&filter));
    Value::Quick(QuickToggle::CncDdraw).toggle(&mut filter);
    assert!(filter.cnc_ddraw_only);
    assert!(Value::Quick(QuickToggle::CncDdraw).is_picked(&filter));
    Value::Quick(QuickToggle::CncDdraw).toggle(&mut filter);
    assert!(!filter.cnc_ddraw_only);
}
