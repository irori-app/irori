use super::*;

#[test]
fn every_mark_is_a_plain_one_colour_svg() {
    for logo in StoreLogo::ALL {
        let svg = std::str::from_utf8(logo.svg()).expect("UTF-8");
        assert!(svg.starts_with("<svg "), "{logo:?}");
        assert!(svg.contains(r#"viewBox="0 0 24 24""#), "{logo:?}");
        // Drawn in the text colour: a mark that brought its own colours
        // or pictures couldn't be held legible on every theme.
        for colour in ["fill=", "stroke=", "<image", "style="] {
            assert!(!svg.contains(colour), "{logo:?} has {colour}");
        }
        assert_eq!(StoreLogo::from_asset_id(logo.asset_id()), Some(logo));
    }
}

#[test]
fn stores_without_a_mark_keep_their_text() {
    assert_eq!(
        StoreLogo::of_runner(&Runner::Legendary),
        Some(StoreLogo::EpicGames)
    );
    assert_eq!(
        StoreLogo::of_runner(&Runner::BattleNet),
        Some(StoreLogo::BattleNet)
    );
    assert_eq!(StoreLogo::of_runner(&Runner::Zoom), Some(StoreLogo::Zoom));
    for runner in [Runner::Nile, Runner::Xbox, Runner::Sideload] {
        assert_eq!(StoreLogo::of_runner(&runner), None, "{runner:?}");
    }
    assert_eq!(
        StoreLogo::of_launcher("rockstar"),
        Some(StoreLogo::Rockstar)
    );
    assert_eq!(StoreLogo::of_launcher("taptap"), Some(StoreLogo::TapTap));
    assert_eq!(StoreLogo::of_launcher("xbox"), None);
    assert_eq!(
        StoreLogo::of_engine("retroarch"),
        Some(StoreLogo::RetroArch)
    );
    assert_eq!(StoreLogo::of_engine("scummvm"), Some(StoreLogo::Scummvm));
    assert_eq!(StoreLogo::of_importer("scummvm"), Some(StoreLogo::Scummvm));
    assert_eq!(StoreLogo::of_importer("itch"), Some(StoreLogo::Itch));
    assert_eq!(StoreLogo::of_engine("duckstation"), None);
}
