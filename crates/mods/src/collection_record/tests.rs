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

pub(super) fn list() -> ModList {
    ModList {
        mods: vec![entry("own", 1), entry("shared", 2), entry("old", 3)],
        ..ModList::default()
    }
}

pub(super) fn record() -> Vec<InstalledCollection> {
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

#[test]
fn an_unrecorded_install_belongs_to_the_profile_that_has_it() {
    let mut list = list();
    ensure_default_profile(&mut list);
    assert!(create_profile(&mut list, "Empty").is_ok());
    for m in &mut list.mods {
        m.enabled = false;
    }
    let found = removals(&list, &[], "a", &[1, 2, 3]);
    assert!(found.iter().all(|r| r.by_default()), "{found:?}");
}

#[test]
fn adopts_an_unrecorded_install_only_when_it_is_complete() {
    let mut all = Vec::new();
    assert!(!adopt(&list(), &mut all, "a", "A", &[1, 99], &[1, 99], 4));
    assert!(adopt(&list(), &mut all, "a", "A", &[1, 2], &[1, 2, 99], 4));
    assert_eq!(all.first().map(|c| c.mods.len()), Some(2));
    assert!(!adopt(&list(), &mut all, "a", "A", &[1], &[1], 4));
}

#[test]
fn an_update_stays_on_offer_until_every_mod_of_it_is_there() {
    let mut all = record();
    let Some(collection) = all.first_mut() else {
        return;
    };
    assert!(!collection.outdated(9));
    collection.ran(3, false);
    assert!(collection.outdated(4) && !collection.outdated(3));
    collection.ran(4, false);
    assert!(collection.outdated(4));
    collection.ran(4, true);
    assert!(!collection.outdated(4));
}

#[test]
fn switching_off_leaves_what_an_active_collection_or_the_user_needs() {
    let mut list = list();
    list.mods.push(entry("other", 4));
    let mut all = record();
    record_member(&mut all, "b", "B", None, member("other", 4, true));
    assert_eq!(enabled_count(&list, &all, "a"), (1, 1));
    assert_eq!(set_enabled(&mut list, &all, "a", false), 2);
    assert_eq!(enabled_count(&list, &all, "a"), (0, 1));
    // With the other collection off, the shared mod goes off too.
    if let Some(m) = list.get_mut("other") {
        m.enabled = false;
    }
    assert_eq!(set_enabled(&mut list, &all, "a", false), 1);
    assert!(list.get("shared").is_some_and(|m| !m.enabled));
    assert_eq!(set_enabled(&mut list, &all, "a", true), 0);
    assert!(
        list.mods
            .iter()
            .filter(|m| m.id != "other")
            .all(|m| m.enabled)
    );
}
#[test]
fn removal_checks_review_and_undo_survives_restart() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let lib = super::ModLibrary::new(temp.path());
    lib.save(&list())?;
    lib.save_collections(&record())?;
    for id in ["own", "shared", "old"] {
        std::fs::create_dir(lib.mod_dir(id)?)?;
    }
    let review = removals(&list(), &record(), "a", &[]);
    assert!(
        lib.remove_collection_checked("a".into(), vec!["own".into()], Some(&[]))
            .is_err()
    );
    let token = lib.remove_collection_checked("a".into(), vec!["own".into()], Some(&review))?;
    let lib = super::ModLibrary::new(temp.path());
    assert!(lib.load()?.get("own").is_none());
    assert!(lib.mod_dir("shared")?.is_dir());
    assert_eq!(
        lib.last_collection_removal()?,
        Some((token.clone(), "A".into()))
    );
    std::fs::create_dir(lib.mod_dir("own")?)?;
    assert!(lib.undo_collection_removal(&token).is_err());
    std::fs::remove_dir(lib.mod_dir("own")?)?;
    lib.undo_collection_removal(&token)?;
    assert_eq!(lib.load()?, list());
    assert_eq!(lib.collections()?, record());
    let unlink = lib.remove_collection_checked("a".into(), vec![], Some(&review))?;
    assert_eq!(lib.load()?, list());
    lib.undo_collection_removal(&unlink)?;
    Ok(())
}
