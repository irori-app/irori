use super::*;

fn rating(system: RatingSystem, label: &str) -> AgeRating {
    AgeRating::new(system, label, Vec::new(), None).unwrap()
}

#[test]
fn the_chosen_board_leads() {
    let regional = preferred_systems("de", None);
    assert_eq!(regional[0], RatingSystem::Usk);
    let chosen = lead_with(regional.clone(), "PEGI");
    assert_eq!(chosen[0], RatingSystem::Pegi);
    assert_eq!(chosen[1], RatingSystem::Usk);
    assert_eq!(chosen.len(), regional.len());
    assert_eq!(lead_with(regional.clone(), ""), regional);
    assert_eq!(lead_with(regional.clone(), "nonsense"), regional);
}

#[test]
fn reads_every_system_s_ratings_as_ages() {
    use RatingSystem::*;
    let cases: &[(RatingSystem, &str, &str, Option<u8>)] = &[
        (Esrb, "e", "E", Some(6)),
        (Esrb, "e10", "E10+", Some(10)),
        (Esrb, "EVERYONE_10_PLUS", "E10+", Some(10)),
        (Esrb, "Everyone 10+", "E10+", Some(10)),
        (Esrb, "TEEN", "T", Some(13)),
        (Esrb, "Mature 17+", "M", Some(17)),
        (Esrb, "ao", "AO", Some(18)),
        (Esrb, "rp", "RP", None),
        (Pegi, "16", "16", Some(16)),
        (Pegi, "PEGI_18", "18", Some(18)),
        (Usk, "USK_12", "12", Some(12)),
        (Usk, "0", "0", Some(0)),
        (Pegi, "PEGI_SIXTEEN", "16", Some(16)),
        (Cero, "a", "A", Some(0)),
        (Cero, "b", "B", Some(12)),
        (Cero, "c", "C", Some(15)),
        (Cero, "d", "D", Some(17)),
        (Cero, "z", "Z", Some(18)),
        (ClassInd, "l", "L", Some(0)),
        (ClassInd, "14", "14", Some(14)),
        (Acb, "pg", "PG", Some(8)),
        (Acb, "ma15", "MA 15+", Some(15)),
        (Acb, "r18", "R 18+", Some(18)),
        (Grac, "all", "ALL", Some(0)),
        (Grac, "15", "15", Some(15)),
        (Csrr, "pg12", "12+", Some(12)),
        (Csrr, "r", "18+", Some(18)),
        (Gog, "18", "18", Some(18)),
    ];
    for (system, raw, label, age) in cases {
        assert_eq!(system.label(raw), *label, "{system:?} {raw}");
        assert_eq!(system.age_of(raw), *age, "{system:?} {raw}");
    }
    // Unknown words stay as the source wrote them.
    assert_eq!(
        Usk.label("Not approved for young persons"),
        "Not approved for young persons"
    );
}

#[test]
fn names_stores_keys() {
    assert_eq!(
        RatingSystem::from_key("dejus"),
        Some(RatingSystem::ClassInd)
    );
    assert_eq!(
        RatingSystem::from_key("brRating"),
        Some(RatingSystem::ClassInd)
    );
    assert_eq!(RatingSystem::from_key("oflc"), Some(RatingSystem::Acb));
    assert_eq!(RatingSystem::from_key("kgrb"), Some(RatingSystem::Grac));
    assert_eq!(
        RatingSystem::from_key("pegiRating"),
        Some(RatingSystem::Pegi)
    );
    assert_eq!(RatingSystem::from_key("steam_germany"), None);
}

#[test]
fn builds_ratings_with_the_store_s_age_as_fallback() {
    let r = AgeRating::new(
        RatingSystem::Usk,
        "Not approved for young persons aged under 18",
        vec!["Violence".into(), " Violence ".into(), String::new()],
        Some(18),
    )
    .unwrap();
    assert_eq!(r.age, Some(18));
    assert_eq!(r.descriptors, vec!["Violence"]);
    let bare = AgeRating::new(RatingSystem::Gog, "", Vec::new(), Some(16)).unwrap();
    assert_eq!(bare.title(), "GOG 16");
    assert!(AgeRating::new(RatingSystem::Pegi, "", Vec::new(), None).is_none());
    assert_eq!(
        split_descriptors("Blood and Gore\r\nIntense Violence\r\n", false),
        vec!["Blood and Gore", "Intense Violence"]
    );
    assert_eq!(
        split_descriptors("Violence, Language", true),
        vec!["Violence", "Language"]
    );
}

#[test]
fn picks_the_user_s_regional_board() {
    use RatingSystem::*;
    let first = |ui: &str, os: Option<&str>| preferred_systems(ui, os)[0];
    assert_eq!(first("en", Some("en-US")), Esrb);
    assert_eq!(first("en", None), Esrb);
    assert_eq!(first("en", Some("en_GB.UTF-8")), Pegi);
    assert_eq!(first("en", Some("en-AU")), Acb);
    assert_eq!(first("de", Some("en-US")), Usk);
    assert_eq!(first("de", Some("de-AT")), Pegi);
    assert_eq!(first("ja", None), Cero);
    assert_eq!(first("ko", None), Grac);
    assert_eq!(first("pt_BR", None), ClassInd);
    assert_eq!(first("pt", Some("pt-PT")), Pegi);
    assert_eq!(first("es", Some("es-MX")), Esrb);
    assert_eq!(first("fr", None), Pegi);
    assert_eq!(first("zh_Hant", None), Csrr);
    let all = preferred_systems("fr", None);
    assert_eq!(all.len(), FALLBACK_ORDER.len());

    let ratings = vec![rating(Esrb, "m"), rating(Pegi, "18")];
    assert_eq!(
        pick(&ratings, &preferred_systems("en", None))
            .unwrap()
            .system,
        Esrb
    );
    assert_eq!(
        pick(&ratings, &preferred_systems("fr", None))
            .unwrap()
            .system,
        Pegi
    );
    // Without the region's board, the next one the game has.
    assert_eq!(
        pick(&ratings, &preferred_systems("ja", None))
            .unwrap()
            .system,
        Pegi
    );
    assert_eq!(pick(&[rating(Cero, "b")], &[Esrb]).unwrap().system, Cero);
    assert!(pick(&[], &[Esrb]).is_none());
}

#[test]
fn the_strictest_board_decides_the_age() {
    use RatingSystem::*;
    let mut ratings = vec![rating(Pegi, "12")];
    merge(&mut ratings, &[rating(Esrb, "t"), rating(Pegi, "16")]);
    assert_eq!(ratings.len(), 2);
    assert_eq!(strictest_age(&ratings), Some(13));
    assert_eq!(strictest_age(&[rating(Esrb, "rp")]), None);
    assert_eq!(strictest_age(&[]), None);
}

#[test]
fn unknown_systems_still_read() {
    let r: AgeRating =
        serde_json::from_str(r#"{"system": "IARC", "rating": "12", "age": 12}"#).unwrap();
    assert_eq!(r.system, RatingSystem::Unknown);
    assert_eq!(strictest_age(&[r]), None);
    let r = rating(RatingSystem::ClassInd, "16");
    let json = serde_json::to_string(&r).unwrap();
    assert_eq!(json, r#"{"system":"ClassInd","rating":"16","age":16}"#);
    assert_eq!(serde_json::from_str::<AgeRating>(&json).unwrap(), r);
}

#[test]
fn regional_board_descriptors_match_only_their_language() {
    use RatingSystem::*;
    assert!(ClassInd.descriptors_match_language("pt_BR"));
    assert!(ClassInd.descriptors_match_language("pt"));
    assert!(!ClassInd.descriptors_match_language("en"));
    assert!(!ClassInd.descriptors_match_language("es"));

    assert!(Usk.descriptors_match_language("de"));
    assert!(Usk.descriptors_match_language("de-AT"));
    assert!(!Usk.descriptors_match_language("en"));

    assert!(Cero.descriptors_match_language("ja"));
    assert!(!Cero.descriptors_match_language("en"));

    assert!(Grac.descriptors_match_language("ko"));
    assert!(!Grac.descriptors_match_language("en"));

    assert!(Csrr.descriptors_match_language("zh_Hant"));
    assert!(Csrr.descriptors_match_language("zh_Hans"));
    assert!(!Csrr.descriptors_match_language("en"));

    for board in [Esrb, Pegi, Acb, Gog] {
        assert!(board.descriptors_match_language("en"), "{board:?}");
        assert!(board.descriptors_match_language("fr"), "{board:?}");
        assert!(board.descriptors_match_language("pt_BR"), "{board:?}");
    }
}
