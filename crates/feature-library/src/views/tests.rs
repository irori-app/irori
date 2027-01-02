use super::*;
use irori_core::Runner;
use irori_services::StoreFilter;

#[test]
fn seeds_built_in_views_once() {
    let mut views = SavedViews::default();
    views.seed();
    assert_eq!(views.views.len(), BuiltinView::SEEDED.len());
    assert_eq!(views.views[0].builtin, Some(BuiltinView::RecentlyAdded));
    assert!(views.trimmed);
    let first = views.views[0].id;
    views.remove(first);
    views.seed();
    assert_eq!(views.views.len(), BuiltinView::SEEDED.len() - 1);
    // Ids are never reused, even after a delete.
    let id = views.add("Mine", &ViewFilter::default(), None).unwrap();
    assert!(views.views.iter().filter(|v| v.id == id).count() == 1);
    assert_ne!(id, first);
}

#[test]
fn saves_criteria_without_the_search_and_finds_the_active_view() {
    let mut views = SavedViews::default();
    let filter = ViewFilter {
        query: "hades".into(),
        store: StoreFilter::Store(Runner::Gog),
        sort: LibrarySort::Playtime,
        group: Grouping::Status,
        ..Default::default()
    };
    let id = views
        .add("  GOG by playtime ", &filter, Some(LibraryLayout::List))
        .unwrap();
    let saved = views.get(id).unwrap();
    assert_eq!(saved.name.as_deref(), Some("GOG by playtime"));
    assert_eq!(saved.layout, Some(LibraryLayout::List));
    assert!(saved.filter.query.is_empty());
    // Typing a search keeps the view active when the layout matches; another
    // layout or sort does not.
    assert_eq!(
        views.active(&filter, LibraryLayout::List).map(|v| v.id),
        Some(id)
    );
    assert!(views.active(&filter, LibraryLayout::Grid).is_none());
    let other = ViewFilter {
        sort: LibrarySort::Title,
        ..filter.clone()
    };
    assert!(views.active(&other, LibraryLayout::List).is_none());
    assert!(views.update_filter(id, &other, Some(LibraryLayout::Grid)));
    assert_eq!(
        views.active(&other, LibraryLayout::Grid).map(|v| v.id),
        Some(id)
    );
    assert!(views.active(&other, LibraryLayout::List).is_none());
}

#[test]
fn names_are_unique_ignoring_case() {
    let mut views = SavedViews::default();
    views.seed();
    let a = views.add("Couch", &ViewFilter::default(), None).unwrap();
    assert_eq!(
        views.add("couch ", &ViewFilter::default(), None),
        Err(NameError::Exists)
    );
    assert_eq!(
        views.add("   ", &ViewFilter::default(), None),
        Err(NameError::Empty)
    );
    // Built-in names count too, in the interface language.
    let builtin = BuiltinView::RecentlyAdded.name().to_string();
    assert_eq!(
        views.add(&builtin, &ViewFilter::default(), None),
        Err(NameError::Exists)
    );
    // Renaming to its own name in another case is fine.
    assert!(views.rename(a, "COUCH").is_ok());
    assert_eq!(views.get(a).unwrap().label(), "COUCH");
}

#[test]
fn reorders_removes_and_restores() {
    let mut views = SavedViews::default();
    let a = views.add("A", &ViewFilter::default(), None).unwrap();
    let b = views.add("B", &ViewFilter::default(), None).unwrap();
    let c = views.add("C", &ViewFilter::default(), None).unwrap();
    let order = |v: &SavedViews| v.views.iter().map(|v| v.id).collect::<Vec<_>>();
    assert!(views.shift(c, -1));
    assert_eq!(order(&views), [a, c, b]);
    assert!(!views.shift(a, -1));
    assert!(!views.shift(b, 1));
    let (at, removed) = views.remove(c).unwrap();
    assert_eq!(order(&views), [a, b]);
    views.restore(at, removed);
    assert_eq!(order(&views), [a, c, b]);
}

#[test]
fn round_trips_through_json() {
    let mut views = SavedViews::default();
    views.seed();
    views
        .add("Mine", &ViewFilter::default(), Some(LibraryLayout::List))
        .unwrap();
    let text = serde_json::to_string(&views).unwrap();
    let back: SavedViews = serde_json::from_str(&text).unwrap();
    assert_eq!(back, views);
    assert!(text.contains("\"builtin\":\"recentlyAdded\""));
    assert!(text.contains("\"layout\":\"list\""));
    // Builtin view omits layout when None.
    assert_eq!(back.views[0].layout, None);
}

#[test]
fn trims_untouched_retired_builtins_once() {
    // An older file with no `trimmed` key still deserializes all 4 builtins.
    let old = SavedViews {
        views: vec![
            SavedView {
                id: 1,
                name: None,
                builtin: Some(BuiltinView::PlayingNow),
                filter: BuiltinView::PlayingNow.filter(),
                layout: None,
            },
            SavedView {
                id: 2,
                name: Some("My Backlog".into()),
                builtin: Some(BuiltinView::Backlog),
                filter: BuiltinView::Backlog.filter(),
                layout: None,
            },
            SavedView {
                id: 3,
                name: None,
                builtin: Some(BuiltinView::ReadyToPlay),
                filter: ViewFilter {
                    favourites_only: true,
                    ..BuiltinView::ReadyToPlay.filter()
                },
                layout: None,
            },
            SavedView {
                id: 4,
                name: None,
                builtin: Some(BuiltinView::RecentlyAdded),
                filter: BuiltinView::RecentlyAdded.filter(),
                layout: None,
            },
            SavedView {
                id: 5,
                name: Some("Custom".into()),
                builtin: None,
                filter: ViewFilter::default(),
                layout: None,
            },
        ],
        seeded: true,
        trimmed: false,
        next_id: 5,
        tab_order: Vec::new(),
        hidden_tabs: BTreeSet::new(),
        tab_prefs: BTreeMap::new(),
        active_tab: None,
        pinned_presets: Vec::new(),
        pinned_sidebar_order: Vec::new(),
    };
    let mut raw = serde_json::to_value(&old).unwrap();
    raw.as_object_mut().unwrap().remove("trimmed");
    let mut views: SavedViews = serde_json::from_value(raw).unwrap();
    assert!(!views.trimmed);

    assert!(views.trim_retired_builtins());
    assert!(views.trimmed);
    // Untouched PlayingNow is gone; renamed Backlog, edited ReadyToPlay,
    // RecentlyAdded and Custom all stay.
    let ids: Vec<u64> = views.views.iter().map(|v| v.id).collect();
    assert_eq!(ids, vec![2, 3, 4, 5]);

    // Never runs a second time, even if an untouched retired builtin reappears.
    views.views.push(SavedView {
        id: 6,
        name: None,
        builtin: Some(BuiltinView::Backlog),
        filter: BuiltinView::Backlog.filter(),
        layout: None,
    });
    assert!(!views.trim_retired_builtins());
    assert!(views.get(6).is_some());
}

#[test]
fn trims_legacy_four_builtin_file_without_trimmed_or_newer_filter_keys() {
    let legacy = r#"{
        "views": [
            {"id": 1, "builtin": "playingNow", "filter": {"statuses": ["playing"], "sort": "LastPlayed"}},
            {"id": 2, "builtin": "backlog", "filter": {"statuses": ["planToPlay", "onHold", "notPlayed"], "sort": "DateAdded", "group": "status"}},
            {"id": 3, "builtin": "readyToPlay", "filter": {"install": "installed", "statuses": ["playing", "planToPlay", "played", "onHold", "notPlayed"], "sort": "LastPlayed"}},
            {"id": 4, "builtin": "recentlyAdded", "filter": {"sort": "DateAdded"}}
        ],
        "seeded": true,
        "nextId": 4
    }"#;
    let mut views: SavedViews = serde_json::from_str(legacy).unwrap();
    assert!(!views.trimmed);
    assert!(views.trim_retired_builtins());
    assert!(views.trimmed);
    assert_eq!(views.views.len(), 1);
    assert_eq!(views.views[0].id, 4);
    assert_eq!(views.views[0].builtin, Some(BuiltinView::RecentlyAdded));
}

#[test]
fn keeps_facets_a_newer_version_saved() {
    let text = r#"{"views": [{"id": 1, "name": "Couch", "filter": {
        "modes": ["local"], "players": {"min": 2}}}], "seeded": true, "nextId": 1}"#;
    let mut views: SavedViews = serde_json::from_str(text).unwrap();
    let view = views.get(1).unwrap().clone();
    assert_eq!(view.filter.modes, [irori_core::GameMode::Local].into());
    // Applying the view and saving it again keeps what this version
    // can't use, and the view still reads as the one shown.
    assert!(view.shows(&view.filter));
    views.rename(1, "Couch co-op").unwrap();
    let written = serde_json::to_value(&views).unwrap();
    assert_eq!(
        written["views"][0]["filter"]["players"],
        serde_json::json!({"min": 2})
    );
}

#[test]
fn resolved_tabs_reorders_protects_locked_and_hides_optional_tabs() {
    let mut views = SavedViews::default();
    views.seed();
    // Legacy saved views stay out of the top tab strip (command palette only).
    let _custom_id = views.add("Co-op", &ViewFilter::default(), None).unwrap();
    let smart = vec!["s-souls".to_string(), "s-indie".to_string()];

    // Default resolution puts collections right after Favorites, followed by Recently added.
    assert_eq!(
        views.resolved_tabs(&smart),
        vec![
            TabKey::All,
            TabKey::Installed,
            TabKey::Favorites,
            TabKey::Collection("s-souls".into()),
            TabKey::Collection("s-indie".into()),
            TabKey::RecentlyAdded,
        ]
    );

    // Any tab (including All and Installed) can be hidden, while at least one
    // visible tab is always protected.
    assert!(views.set_tab_hidden(&TabKey::Favorites, true, &smart));
    assert!(views.set_tab_hidden(&TabKey::RecentlyAdded, true, &smart));
    assert!(views.set_tab_hidden(&TabKey::All, true, &smart));
    assert!(views.is_tab_hidden(&TabKey::All));
    assert!(!views.visible_tabs(&smart).contains(&TabKey::All));
    assert!(views.set_tab_hidden(&TabKey::All, false, &smart));
    assert!(!views.is_tab_hidden(&TabKey::All));
    let vis = views.visible_tabs(&smart);
    assert!(!vis.contains(&TabKey::Favorites));
    assert!(!vis.contains(&TabKey::RecentlyAdded));
    assert!(vis.contains(&TabKey::Collection("s-souls".into())));

    // Attempting to hide every remaining tab refuses the last one.
    let mut only_one = views.clone();
    assert!(only_one.set_tab_hidden(&TabKey::All, true, &smart));
    assert!(only_one.set_tab_hidden(&TabKey::Installed, true, &smart));
    assert!(only_one.set_tab_hidden(&TabKey::Collection("s-souls".into()), true, &smart));
    assert!(
        !only_one.set_tab_hidden(&TabKey::Collection("s-indie".into()), true, &smart),
        "must refuse hiding the last remaining visible tab"
    );
    assert_eq!(
        only_one.visible_tabs(&smart),
        vec![TabKey::Collection("s-indie".into())]
    );

    // Reordering works across presets (including locked ones) and collections.
    assert!(views.move_tab(&TabKey::Installed, &TabKey::All, &smart));
    assert_eq!(views.resolved_tabs(&smart)[0], TabKey::Installed);
    assert_eq!(views.resolved_tabs(&smart)[1], TabKey::All);
    assert!(views.shift_tab(&TabKey::Collection("s-souls".into()), -1, &smart));
    // Moving across visible tabs skips hidden tabs in one step.
    assert!(views.shift_visible_tab(&TabKey::Collection("s-souls".into()), -1, &smart));
    let vis_after = views.visible_tabs(&smart);
    assert_eq!(vis_after[1], TabKey::Collection("s-souls".into()));
    assert_eq!(vis_after[2], TabKey::All);
    // `Favorites` (hidden) now sits between `All` and `s-indie`; shifting
    // `s-indie` left by 1 skips over hidden `Favorites` past `All` in one step.
    assert!(views.shift_visible_tab(&TabKey::Collection("s-indie".into()), -1, &smart));
    let vis_after_skip = views.visible_tabs(&smart);
    assert_eq!(vis_after_skip[2], TabKey::Collection("s-indie".into()));
    assert_eq!(vis_after_skip[3], TabKey::All);
    // JSON round-trip preserves tab_order and hidden_tabs and drops orphan tabs.
    let json = serde_json::to_string(&views).unwrap();
    let back: SavedViews = serde_json::from_str(&json).unwrap();
    assert_eq!(back, views);
    let fewer_smart = vec!["s-souls".to_string()];
    assert!(
        !back
            .resolved_tabs(&fewer_smart)
            .contains(&TabKey::Collection("s-indie".into()))
    );
}

#[test]
fn tab_prefs_persist_independently_and_round_trip() {
    let mut views = SavedViews::default();
    let souls = TabKey::Collection("s-souls".into());
    views.update_prefs(&souls, |p| {
        p.layout = Some(LibraryLayout::Grid);
        p.cover_shape = Some(CoverShape::Banner);
        p.tile_size = Some(13.5);
        p.sort = Some(LibrarySort::Score);
        p.score_provider = Some(irori_services::ScoreProvider::Metacritic);
        p.descending = Some(false);
        p.group = Some(Grouping::None);
    });
    views.update_prefs(&TabKey::Installed, |p| {
        p.layout = Some(LibraryLayout::List);
        p.list_row_size = Some(ListRowSize::Large);
        p.sort = Some(LibrarySort::LastPlayed);
        p.group = Some(Grouping::Status);
    });
    views.set_active_tab(Some(souls.clone()));

    let json = serde_json::to_string(&views).unwrap();
    let back: SavedViews = serde_json::from_str(&json).unwrap();
    assert_eq!(back, views);
    assert_eq!(
        back.prefs_for(&souls).and_then(|p| p.cover_shape),
        Some(CoverShape::Banner)
    );
    assert_eq!(
        back.prefs_for(&souls).and_then(|p| p.score_provider),
        Some(irori_services::ScoreProvider::Metacritic)
    );
    assert_eq!(
        back.prefs_for(&TabKey::Installed)
            .and_then(|p| p.list_row_size),
        Some(ListRowSize::Large)
    );
    assert!(back.prefs_for(&TabKey::All).is_none());

    // Deleting a collection drops and can restore its per-tab prefs.
    let saved = views.take_tab_prefs(&souls).expect("prefs existed");
    views.forget_tab(&souls);
    assert!(views.prefs_for(&souls).is_none());
    assert_eq!(views.active_tab, None);
    views.restore_tab_prefs(&souls, saved);
    assert_eq!(
        views.prefs_for(&souls).and_then(|p| p.cover_shape),
        Some(CoverShape::Banner)
    );
}

#[test]
fn a_tab_sort_from_a_newer_irori_reads_as_none() {
    let prefs: TabViewPrefs =
        serde_json::from_str(r#"{"sort": "SomethingNewer", "descending": true}"#).unwrap();
    assert_eq!(prefs.sort, None);
    assert_eq!(prefs.descending, Some(true));
    let prefs: TabViewPrefs = serde_json::from_str(r#"{"sort": "RecentActivity"}"#).unwrap();
    assert_eq!(prefs.sort, Some(LibrarySort::RecentActivity));
    let prefs: TabViewPrefs = serde_json::from_str(r#"{"sort": null}"#).unwrap();
    assert_eq!(prefs.sort, None);
}

#[test]
fn pinned_presets_dedup_unpin_and_reject_non_presets() {
    let mut views = SavedViews::default();
    assert!(!views.is_preset_pinned(&TabKey::Installed));
    assert!(views.set_preset_pinned(&TabKey::Installed, true));
    assert!(views.is_preset_pinned(&TabKey::Installed));
    // Re-pinning is a no-op.
    assert!(!views.set_preset_pinned(&TabKey::Installed, true));
    assert!(views.set_preset_pinned(&TabKey::All, true));
    assert_eq!(views.pinned_presets, vec![TabKey::Installed, TabKey::All]);

    // Collections and legacy views are ignored here (collections use CategoryLook.pinned).
    assert!(!views.set_preset_pinned(&TabKey::Collection("smart-1".into()), true));
    assert!(!views.set_preset_pinned(&TabKey::ManualCollection("RPG".into()), true));
    assert!(!views.set_preset_pinned(&TabKey::View(1), true));

    // Unpinning removes only the requested preset.
    assert!(views.set_preset_pinned(&TabKey::Installed, false));
    assert!(!views.is_preset_pinned(&TabKey::Installed));
    assert_eq!(views.pinned_presets, vec![TabKey::All]);
}

#[test]
fn library_look_reads_only_the_active_tab_and_preserves_fallbacks() {
    let mut model = ViewsModel {
        views: SavedViews::default(),
        _save: None,
    };
    model
        .views
        .update_prefs(&TabKey::All, |p| p.layout = Some(LibraryLayout::Focus));
    model.views.update_prefs(&TabKey::Installed, |p| {
        p.cover_shape = Some(CoverShape::Square)
    });
    let all = crate::chips::PresetChip::All.filter();
    let installed = crate::chips::PresetChip::Installed.filter();
    let custom = ViewFilter {
        store: StoreFilter::Store(Runner::Gog),
        ..Default::default()
    };
    assert_eq!(model.views.active_tab, None);
    assert_eq!(
        model.look_for_filter(&all, &[]).layout,
        Some(LibraryLayout::Focus)
    );
    assert_eq!(model.look_for_filter(&all, &[]).shape, None);
    model.views.set_active_tab(Some(TabKey::Installed));
    assert_eq!(model.look_for_filter(&installed, &[]).layout, None);
    assert_eq!(
        model.look_for_filter(&installed, &[]).shape,
        Some(CoverShape::Square)
    );
    model.views.set_active_tab(None);
    assert_eq!(model.look_for_filter(&custom, &[]), Default::default());
}

#[test]
fn emulated_physical_media_tab_pref_round_trips_and_prunes_when_cleared() {
    let mut views = SavedViews::default();
    views.update_prefs(&TabKey::Emulated, |p| {
        p.emulated_physical_media = Some(true);
    });
    assert!(views.prefs_for(&TabKey::All).is_none());
    assert_eq!(
        views
            .prefs_for(&TabKey::Emulated)
            .and_then(|p| p.emulated_physical_media),
        Some(true)
    );

    let json = serde_json::to_string(&views).unwrap();
    assert!(json.contains("\"emulatedPhysicalMedia\":true"));
    let mut back: SavedViews = serde_json::from_str(&json).unwrap();
    assert_eq!(back, views);

    // Clearing the per-tab override prunes the empty TabViewPrefs entry.
    back.update_prefs(&TabKey::Emulated, |p| {
        p.emulated_physical_media = None;
    });
    assert!(back.prefs_for(&TabKey::Emulated).is_none());
}

#[test]
fn compact_art_survives_saved_tab_round_trip_and_pruning() {
    let mut views = SavedViews::default();
    let tab = TabKey::Collection("a".into());
    views.update_prefs(&tab, |p| {
        p.grid_icons = Some(true);
        p.list_icons = Some(false);
        p.focus_sidebar_mode = Some(FocusSidebarMode::Icons);
        p.grid_icon_style = Some(IconStyle {
            size: FocusCoverSize::Small,
            hide_titles: true,
        });
        p.focus_icon_style = Some(IconStyle::default());
    });
    let mut saved: SavedViews =
        serde_json::from_slice(&serde_json::to_vec(&views).unwrap()).unwrap();
    assert_eq!(saved.prefs_for(&tab), views.prefs_for(&tab));
    assert!(saved.prefs_for(&TabKey::All).is_none());
    saved.update_prefs(&tab, |p| *p = Default::default());
    assert!(saved.prefs_for(&tab).is_none());
}
