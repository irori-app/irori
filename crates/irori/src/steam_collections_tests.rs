use super::*;

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| (*s).to_string()).collect()
}

#[test]
fn auto_sync_only_imports_new_items_and_respects_user_removals() {
    let mut state = SyncState::default();
    let raw_fav = set(&["620", "70", "999"]);
    let listed_fav = set(&["620", "70"]);
    let raw_cols = BTreeMap::from([("RPG".into(), set(&["620", "999"]))]);
    let listed_cols = BTreeMap::from([("RPG".into(), set(&["620"]))]);

    let (favs, cols) = select_for_import(
        &mut state,
        &raw_fav,
        &listed_fav,
        &raw_cols,
        &listed_cols,
        true,
    );
    assert_eq!(
        favs,
        vec![
            GameId::new(Runner::Steam, "620"),
            GameId::new(Runner::Steam, "70")
        ]
    );
    assert_eq!(cols["RPG"], vec![GameId::new(Runner::Steam, "620")]);
    // Unlisted app 999 was not recorded as seen yet.
    assert!(!state.favourites.contains("999"));

    // Running again produces nothing (if user unfavourited 620 in Irori, it stays unfavourited).
    let (favs2, cols2) = select_for_import(
        &mut state,
        &raw_fav,
        &listed_fav,
        &raw_cols,
        &listed_cols,
        true,
    );
    assert!(favs2.is_empty());
    assert!(cols2.is_empty());

    // When app 999 enters Irori's library, auto-sync picks it up.
    let listed_fav_with_999 = set(&["620", "70", "999"]);
    let listed_cols_with_999 = BTreeMap::from([("RPG".into(), set(&["620", "999"]))]);
    let (favs3, cols3) = select_for_import(
        &mut state,
        &raw_fav,
        &listed_fav_with_999,
        &raw_cols,
        &listed_cols_with_999,
        true,
    );
    assert_eq!(favs3, vec![GameId::new(Runner::Steam, "999")]);
    assert_eq!(cols3["RPG"], vec![GameId::new(Runner::Steam, "999")]);

    // Removing 70 in Steam prunes it from seen; re-adding it in Steam later imports it again.
    let raw_without_70 = set(&["620", "999"]);
    let listed_without_70 = set(&["620", "999"]);
    let (favs4, _) = select_for_import(
        &mut state,
        &raw_without_70,
        &listed_without_70,
        &raw_cols,
        &listed_cols_with_999,
        true,
    );
    assert!(favs4.is_empty());
    assert!(!state.favourites.contains("70"));

    let (favs5, _) = select_for_import(
        &mut state,
        &raw_fav,
        &listed_fav_with_999,
        &raw_cols,
        &listed_cols_with_999,
        true,
    );
    assert_eq!(favs5, vec![GameId::new(Runner::Steam, "70")]);
}

#[test]
fn manual_import_returns_all_listed_items_even_if_previously_seen() {
    let mut state = SyncState {
        favourites: set(&["620"]),
        collections: BTreeMap::from([("RPG".into(), set(&["620"]))]),
        ..Default::default()
    };
    let raw_fav = set(&["620", "70"]);
    let raw_cols = BTreeMap::from([("RPG".into(), set(&["620"]))]);

    let (favs, cols) =
        select_for_import(&mut state, &raw_fav, &raw_fav, &raw_cols, &raw_cols, false);
    assert_eq!(favs.len(), 2);
    assert_eq!(cols["RPG"], vec![GameId::new(Runner::Steam, "620")]);
    assert!(state.favourites.contains("70"));
}

#[test]
fn auto_sync_skips_excluded_collections_and_favourites_but_syncs_new_ones() {
    let mut state = SyncState {
        exclude_favourites: true,
        excluded_collections: BTreeSet::from(["Ignored".to_owned()]),
        ..Default::default()
    };
    let raw_fav = set(&["620"]);
    let raw_cols = BTreeMap::from([
        ("Ignored".into(), set(&["620"])),
        ("Brand New".into(), set(&["70"])),
    ]);

    let (favs, cols) =
        select_for_import(&mut state, &raw_fav, &raw_fav, &raw_cols, &raw_cols, true);
    assert!(favs.is_empty());
    assert!(!cols.contains_key("Ignored"));
    assert_eq!(cols["Brand New"], vec![GameId::new(Runner::Steam, "70")]);
}
