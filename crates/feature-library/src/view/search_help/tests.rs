use super::apply_search_token;

#[test]
fn clicking_operator_or_tag_overwrites_same_prefix_without_duplicating() {
    assert_eq!(apply_search_token("", "tag:rpg"), "tag:rpg");
    assert_eq!(apply_search_token("tag:rpg", "tag:rpg"), "tag:rpg");
    assert_eq!(apply_search_token("tag:rpg", "tag:action"), "tag:action");
    assert_eq!(
        apply_search_token("hades tag:rpg", "tag:indie"),
        "hades tag:indie"
    );
    assert_eq!(
        apply_search_token("tag:rpg", "-tag:early-access"),
        "tag:rpg -tag:early-access"
    );
    assert_eq!(apply_search_token("tag:", "-tag:"), "-tag:");
}
