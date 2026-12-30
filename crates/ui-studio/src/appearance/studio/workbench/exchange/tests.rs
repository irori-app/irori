use super::*;
use scenes::templates::{Field, Slot};
const LIB: &str = "desktop.library";
fn card() -> Templates {
    serde_json::from_str(include_str!("../../../../cards/cinema.json")).unwrap()
}
#[test]
fn import_is_inert_until_bound_and_moves_only_required_sequences() {
    let (mut book, key) = merge(Templates::default(), card(), LIB).unwrap();
    assert!(book.bindings.is_empty());
    book.bind(Slot::Grid, &key);
    book.bind(Slot::Shelf, &key);
    book.bindings.get_mut(&Slot::Shelf).unwrap().values.badges = Some(false);
    assert_eq!(book.resolve(Slot::Grid).unwrap().1.badges, None);
    assert_eq!(book.resolve(Slot::Shelf).unwrap().1.badges, Some(false));
    book.sequences
        .insert("unused".into(), book.sequences["pulse"].clone());
    assert_eq!(extract(&book, &key).unwrap(), card());
}
#[test]
fn edited_import_cannot_replace_a_bound_recipe_or_sequence() {
    let mut old = card();
    old.bind(Slot::Grid, "cinema");
    let mut new = card();
    new.sequences.get_mut("pulse").unwrap().intensity = 40;
    let (after, key) = merge(old.clone(), new, LIB).unwrap();
    assert_ne!(key, "cinema");
    assert_eq!(old.resolve(Slot::Grid), after.resolve(Slot::Grid));
    assert_eq!(after.sequences["pulse"], old.sequences["pulse"]);
    assert_eq!(after.sequences.len(), 2);
    assert!(after.definitions[&key].root.contains(Field::Badge));
}
#[test]
fn invalid_import_leaves_the_original_usable() {
    let original = card();
    let mut broken = original.clone();
    broken.sequences.clear();
    assert!(merge(original.clone(), broken, LIB).is_err());
    assert_eq!(original, card());
}
