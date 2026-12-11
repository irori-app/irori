use super::chip_split;
use irori_core::GameMode;

#[test]
fn tag_chips_leave_out_what_genres_and_modes_say() {
    crate::i18n::register();
    let tags: Vec<String> = [
        "Roguelike",
        "Action",
        "Co-op",
        "Singleplayer",
        "Great Soundtrack",
    ]
    .map(String::from)
    .to_vec();
    let genres = vec!["action".to_string()];
    assert_eq!(
        super::tag_chips(&tags, &genres, &[GameMode::Single, GameMode::Coop]),
        ["Roguelike", "Great Soundtrack"]
    );
    // A mode the page doesn't show keeps its tag.
    assert_eq!(
        super::tag_chips(&tags, &[], &[GameMode::Single]),
        ["Roguelike", "Action", "Co-op", "Great Soundtrack"]
    );
}

#[test]
fn links_name_the_pages_sources_found() {
    use crate::hooks::{CompatibilityInfo, ReviewScore};
    assert!(super::known_links(None, None, None).is_empty());
    let info = CompatibilityInfo {
        pcgamingwiki_url: Some("https://www.pcgamingwiki.com/wiki/?curid=1".into()),
        protondb_url: Some("https://www.protondb.com/search?q=Hades".into()),
        scores: vec![ReviewScore::new(
            "IGDB",
            90,
            Some("https://www.igdb.com/games/hades".into()),
        )],
        ..Default::default()
    };
    let names: Vec<String> = super::known_links(None, Some(1145360), Some(&info))
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    assert_eq!(
        names,
        ["SteamDB", "PCGamingWiki", "IGDB"],
        "not a search page"
    );
}

#[test]
fn gog_games_link_to_gogdb_and_skip_non_numeric_ids() {
    use irori_core::{GameId, Runner};

    let gog = GameId::new(Runner::Gog, "2093619782");
    assert_eq!(super::gog_product_id(&gog), Some("2093619782"));
    assert_eq!(
        super::known_links(super::gog_product_id(&gog), Some(1091500), None),
        vec![(
            "GOGDB".to_string(),
            "https://www.gogdb.org/product/2093619782".to_string()
        )],
        "GOG games prefer GOGDB over SteamDB"
    );

    let redist = GameId::new(Runner::Gog, "gog-redist");
    assert_eq!(super::gog_product_id(&redist), None);
    assert!(super::known_links(Some("gog-redist"), None, None).is_empty());
    assert!(super::known_links(Some(""), None, None).is_empty());

    let steam = GameId::new(Runner::Steam, "1091500");
    assert_eq!(super::gog_product_id(&steam), None);
}

#[test]
fn the_measured_size_stands_in_for_the_stores() {
    crate::i18n::register();
    use irori_core::util::format_bytes;
    let gib = 3 * 1024 * 1024 * 1024;
    assert_eq!(
        super::install_size_text(gib, "", Some(1)),
        format_bytes(gib)
    );
    assert_eq!(super::install_size_text(0, "2 GB", Some(gib)), "2 GB");
    let measured = super::install_size_text(0, " ", Some(gib));
    assert!(measured.contains(&format_bytes(gib)), "{measured}");
    assert_eq!(super::install_size_text(0, "", None), "");
    assert_eq!(super::install_size_text(0, "", Some(0)), "");
}

#[test]
fn chips_past_the_limit_collapse() {
    assert_eq!(chip_split(2, 3), (2, None));
    assert_eq!(chip_split(4, 3), (4, None));
    assert_eq!(chip_split(12, 3), (3, Some(9)));
}

#[test]
fn shorten_install_path_keeps_tail_components() {
    use std::path::Path;
    assert_eq!(
        super::shorten_install_path(Path::new("/home/edward/.steam/steamapps/common/Crisol")),
        "…/common/Crisol"
    );
    assert_eq!(
        super::shorten_install_path(Path::new("Games/Crisol")),
        "Games/Crisol"
    );
}
