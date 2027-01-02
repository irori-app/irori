use super::*;
#[test]
fn moving_links_preserves_order_and_rejects_unknown_or_duplicate_routes() {
    let mut links = TitleLinks::default();
    for link in NavLink::ALL {
        links = links.place(link, Some(TitleZone::Right), None);
    }
    links = links
        .place(Stores, None, None)
        .place(Stores, Some(TitleZone::Right), None);
    let data = serde_json::to_string(&links).unwrap();
    assert_eq!(
        data,
        r#"["library","downloads","stats","settings","stores"]"#
    );
    assert_eq!(serde_json::from_str::<TitleLinks>(&data).unwrap(), links);
    for bad in [r#"["stores","stores"]"#, r#"["custom"]"#] {
        assert!(serde_json::from_str::<TitleLinks>(bad).is_err());
    }
}

#[test]
fn a_full_bar_can_move_search_without_losing_a_destination() {
    let links = NavLink::ALL
        .into_iter()
        .fold(TitleLinks::default(), |bar, link| {
            bar.place(link, Some(TitleZone::Right), None)
        })
        .place(Search, Some(TitleZone::Left), None);
    let moved = links.place(Search, Some(TitleZone::Right), Some(Stores));
    assert_eq!(
        moved.in_zone(TitleZone::Right).collect::<Vec<_>>(),
        [Library, Downloads, Search, Stores, Stats, Settings]
    );
}

#[test]
fn mixed_zones_roundtrip_and_reorder() {
    use TitleZone::*;
    let links = TitleLinks::default()
        .place(Stores, Some(Right), None)
        .place(Search, Some(Center), None)
        .place(Downloads, Some(Left), None)
        .place(Stores, Some(Left), Some(Downloads));
    assert_eq!(links.in_zone(Left).collect::<Vec<_>>(), [Stores, Downloads]);
    assert_eq!(links.zone(Search), Some(Center));
    assert_eq!(links.in_zone(Right).next(), None);
    assert_eq!(
        serde_json::from_value::<TitleLinks>(serde_json::to_value(links).unwrap()).unwrap(),
        links
    );
    let moved = links.place(Stores, Some(Left), None);
    assert_eq!(moved.in_zone(Left).collect::<Vec<_>>(), [Downloads, Stores]);
    for bad in [
        r#"["stores",{"link":"stores","zone":"left"}]"#,
        r#"[{"link":"search","zone":"side"}]"#,
    ] {
        assert!(serde_json::from_str::<TitleLinks>(bad).is_err());
    }
}
