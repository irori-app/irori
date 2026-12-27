use super::*;

#[test]
fn shows_the_region_s_board_first_and_the_others_after() {
    let rating = |s: RatingSystem, r: &str| AgeRating::new(s, r, Vec::new(), None).unwrap();
    let ratings = vec![
        rating(RatingSystem::Usk, "16"),
        rating(RatingSystem::Esrb, "m"),
        rating(RatingSystem::Pegi, "18"),
    ];
    let preferred = age_rating::preferred_systems("fr", None);
    let (first, others) = arrange(&ratings, &preferred).unwrap();
    assert_eq!(first.title(), "PEGI 18");
    let others: Vec<String> = others.iter().map(|r| r.title()).collect();
    assert_eq!(others, ["ESRB M", "USK 16"]);
    assert!(arrange(&[], &preferred).is_none());
}
