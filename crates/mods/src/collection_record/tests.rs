use super::*;
use crate::profiles::{create_profile, ensure_default_profile, switch_profile};
use crate::{ModEntry, ModProfile};

fn source(file_id: u64) -> ModSource {
    ModSource::Nexus {
        domain: "game".into(),
        mod_id: file_id,
        file_id,
    }
}

fn entry(id: &str, file_id: u64) -> ModEntry {
    ModEntry {
        id: id.into(),
        name: id.to_uppercase(),
        version: None,
        author: None,
        summary: None,
        source: source(file_id),
        addon: false,
        enabled: true,
        installed_at: String::new(),
        size: 0,
        files: 1,
        dependencies: Vec::new(),
        deploy_to_root: false,
        root_strip_prefix: None,
    }
}

fn member(id: &str, file_id: u64, added: bool) -> CollectionMember {
    CollectionMember {
        id: id.into(),
        source: source(file_id),
        added,
    }
}

fn list() -> ModList {
    ModList {
        mods: vec![entry("own", 1), entry("shared", 2), entry("old", 3)],
        ..ModList::default()
    }
}

fn record() -> Vec<InstalledCollection> {
    let mut all = Vec::new();
    for (id, file, added) in [("own", 1, true), ("shared", 2, true), ("old", 3, false)] {
        record_member(&mut all, "a", "A", None, member(id, file, added));
    }
    record_member(&mut all, "b", "B", None, member("shared", 2, false));
    all
}

#[test]
fn keeps_what_others_use_and_what_was_there_before() {
    let found = removals(&list(), &record(), "a", &[]);
    let by_default: Vec<&str> = found
        .iter()
        .filter(|r| r.by_default())
        .map(|r| r.id.as_str())
        .collect();
    assert_eq!(by_default, ["own"]);
    let shared = found.iter().find(|r| r.id == "shared");
    assert_eq!(
        shared.map(|r| r.collections.clone()),
        Some(vec!["B".into()])
    );
    assert!(found.iter().any(|r| r.id == "old" && r.preexisting));
}

#[test]
fn names_the_other_profiles_that_use_a_mod() {
    let mut list = list();
    ensure_default_profile(&mut list);
    assert!(create_profile(&mut list, "Other").is_ok());
    assert!(switch_profile(&mut list, DEFAULT_PROFILE_ID).is_ok());
    let found = removals(&list, &record(), "a", &[]);
    assert!(found.iter().all(|r| r.profiles == ["Other"]));
    // The profile it was installed into does not count, active or not.
    let only_home = ModList {
        profiles: vec![ModProfile {
            id: DEFAULT_PROFILE_ID.into(),
            name: "Default".into(),
            enabled: vec!["own".into()],
            order: Vec::new(),
            disabled_files: Default::default(),
            plugin_order: Vec::new(),
        }],
        ..self::list()
    };
    let found = removals(&only_home, &record(), "a", &[]);
    assert!(found.iter().all(|r| r.profiles.is_empty()));
}

#[test]
fn finds_an_install_without_a_record_by_its_files() {
    let found = removals(&list(), &[], "a", &[1, 3, 99]);
    let ids: Vec<&str> = found.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, ["old", "own"]);
}

#[test]
fn follows_an_updated_mod_and_remembers_who_added_it() {
    let mut updated = list();
    if let Some(m) = updated.get_mut("own") {
        m.id = "own-new".into();
    }
    let mut all = record();
    record_member(&mut all, "a", "A", None, member("own", 1, false));
    let found = removals(&updated, &all, "a", &[]);
    assert!(found.iter().any(|r| r.id == "own-new" && !r.preexisting));
}
