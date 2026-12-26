use super::*;
use irori_core::RatingSystem;

#[test]
fn the_store_page_s_ratings_come_first() {
    let rating = |s, r: &str| AgeRating::new(s, r, Vec::new(), None).unwrap();
    let game = GameInfo {
        age_ratings: vec![
            rating(RatingSystem::Esrb, "t"),
            rating(RatingSystem::Pegi, "12"),
        ],
        ..Default::default()
    };
    let page = [rating(RatingSystem::Pegi, "16")];
    let titles: Vec<String> = ratings(&game, Some(&page))
        .iter()
        .map(AgeRating::title)
        .collect();
    assert_eq!(titles, ["PEGI 16", "ESRB T"]);
    assert_eq!(ratings(&game, None).len(), 2);
}

#[test]
fn hides_single_language_regional_descriptors_in_other_ui_languages() {
    let class_ind = AgeRating::new(
        RatingSystem::ClassInd,
        "18",
        vec![
            "Conteúdo Sexual".into(),
            "Drogas".into(),
            "Violência Extrema".into(),
        ],
        Some(18),
    )
    .unwrap();
    assert!(visible_descriptors(&class_ind, "en").is_empty());
    assert_eq!(
        visible_descriptors(&class_ind, "pt_BR"),
        ["Conteúdo Sexual", "Drogas", "Violência Extrema"]
    );
    assert_eq!(
        visible_descriptors(&class_ind, "pt"),
        ["Conteúdo Sexual", "Drogas", "Violência Extrema"]
    );

    let pegi = AgeRating::new(
        RatingSystem::Pegi,
        "18",
        vec!["Violence".into(), "Bad Language".into()],
        Some(18),
    )
    .unwrap();
    assert_eq!(
        visible_descriptors(&pegi, "en"),
        ["Violence", "Bad Language"]
    );
    assert_eq!(
        visible_descriptors(&pegi, "fr"),
        ["Violence", "Bad Language"]
    );
}
