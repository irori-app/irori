use super::*;

#[test]
fn validates_names() {
    let existing = vec!["RPG".to_string(), "Co-op".to_string()];
    assert_eq!(
        validate_name("  Shooters ", &existing, None),
        Ok("Shooters".into())
    );
    assert_eq!(validate_name("   ", &existing, None), Err(NameError::Empty));
    // Creating an existing name is refused (Heroic wiped its members).
    assert_eq!(
        validate_name("rpg", &existing, None),
        Err(NameError::Exists)
    );
    // Renaming onto another existing name is refused.
    assert_eq!(
        validate_name("co-op", &existing, Some("RPG")),
        Err(NameError::Exists)
    );
    assert_eq!(
        validate_name("RPG", &existing, Some("RPG")),
        Err(NameError::Unchanged)
    );
    // Changing only the case of the category being renamed is fine.
    assert_eq!(
        validate_name("rpg", &existing, Some("RPG")),
        Ok("rpg".into())
    );
}
