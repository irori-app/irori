#[test]
fn all_five_packages_use_the_strict_install_path() {
    assert_eq!(super::matching(""), [0, 1, 2, 3, 4]);
    let mut ids = std::collections::HashSet::new();
    for entry in super::PICKS {
        let tmp = tempfile::tempdir().unwrap();
        let file = entry.package(tmp.path()).unwrap();
        let report = irori_extensions::validate_extension_zip(&file, true).unwrap();
        assert!(report.is_ok(), "{report:?}");
        assert_eq!(report.ext_id.as_deref(), Some(entry.local_id));
        assert_ne!(entry.local_id, entry.id);
        assert!(ids.insert(entry.local_id));
    }
}
#[test]
fn task_search_works_without_knowing_the_name() {
    for q in [
        "jogos instalados que nunca abri",
        "installed games i have never played",
        "unplayed",
        "primeira partida",
    ] {
        let hits: Vec<_> = super::PICKS
            .iter()
            .filter(|p| super::matches(q, **p, ""))
            .map(|p| p.id)
            .collect();
        assert_eq!(hits, vec!["irori.backlog"]);
    }
}
#[test]
fn task_tags_are_limited_to_registered_ids() {
    assert!(super::matches_task(
        "irori.backlog",
        "jogos que nunca joguei",
        ""
    ));
    assert!(!super::matches_task(
        "example.shelf",
        "jogos que nunca joguei",
        ""
    ));
}
