use super::*;

#[test]
fn categories_say_how_many_of_the_picks_they_hold() {
    crate::i18n::register();
    assert_eq!(Membership::of(0, 7), Membership::None);
    assert_eq!(Membership::of(3, 7), Membership::Some(3));
    assert_eq!(Membership::of(7, 7), Membership::All);
    assert_eq!(
        category_row_label("Unplayed", Membership::of(3, 7), 7),
        "Unplayed (3 of 7)"
    );
    assert_eq!(
        category_row_label("Unplayed", Membership::All, 7),
        "Unplayed"
    );
    assert_eq!(
        category_row_label("Unplayed", Membership::None, 7),
        "Unplayed"
    );
    // Some or none in: picking adds every game; all in: takes them out.
    assert!(Membership::Some(3).adds() && Membership::None.adds());
    assert!(!Membership::All.adds());
}
