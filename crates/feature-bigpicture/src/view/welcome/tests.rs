use super::*;

#[test]
fn cycles_languages_in_both_directions() {
    assert_eq!(cycle_language("en", 1), LANGUAGES[1].code);
    assert_eq!(
        cycle_language("en", -1),
        LANGUAGES[LANGUAGES.len() - 1].code
    );
    assert_eq!(cycle_language("pt_BR", 0), "pt_BR");
}
