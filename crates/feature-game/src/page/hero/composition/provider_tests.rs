use super::*;
#[test]
fn third_pin_survives_reorder_delay_and_missing_provider() {
    let targets = [None, None, Some("studio")];
    for ids in [
        vec![],
        vec!["other"],
        vec!["studio", "other"],
        vec!["other", "studio"],
        vec!["studio"],
    ] {
        let mut slots: Vec<_> = ids.iter().map(|id| Some((id.to_string(), *id))).collect();
        let pinned = pin_sections(&mut slots, [true, false, true], targets);
        assert_eq!(pinned[2], ids.contains(&"studio").then_some("studio"));
        assert_ne!(pinned[0], Some("studio"));
        assert_eq!(
            slots.iter().flatten().count() + pinned.iter().flatten().count(),
            ids.len()
        );
    }
}
