use std::time::Duration;

use irori_mods::nexus::collections::plan::{Origin, PlanMod};

use super::*;

fn nexus_mod(index: usize, mod_id: u64, file_id: u64, optional: bool) -> PlanMod {
    PlanMod {
        index,
        name: format!("Mod {index}"),
        version: String::new(),
        author: String::new(),
        file_name: String::new(),
        size_bytes: 0,
        optional,
        phase: 0,
        origin: Origin::Nexus {
            domain: "skyrimspecialedition".into(),
            mod_id,
            file_id,
        },
        md5: None,
        choices: None,
    }
}

fn link(mod_id: u64, file_id: u64) -> NxmLink {
    NxmLink {
        domain: "skyrimspecialedition".into(),
        mod_id,
        file_id,
        key: Some("k".into()),
        expires: Some(1),
    }
}

#[test]
fn optional_mods_are_in_a_run_only_when_chosen() {
    let mods = vec![nexus_mod(0, 1, 10, false), nexus_mod(1, 2, 20, true)];
    let run = CollectionRun::from_mods(mods.clone());
    assert_eq!(run.mods().len(), 2);
    assert!(matches!(run.items()[0], ItemState::Waiting));
}

#[test]
fn a_link_goes_only_to_the_run_waiting_for_that_file() {
    let run =
        CollectionRun::from_mods(vec![nexus_mod(0, 1, 10, false), nexus_mod(1, 2, 20, false)]);
    assert!(!run.take_link(&link(2, 20)), "nothing waits yet");
    run.set(1, ItemState::NeedsLink { page: "p".into() });
    assert!(!run.take_link(&link(2, 99)), "another file of the mod");
    assert!(!run.take_link(&link(1, 10)), "that mod does not wait");
    assert!(run.take_link(&link(2, 20)));
    assert_eq!(run.inner.lock().links.get(&1).map(|l| l.file_id), Some(20));
}

#[tokio::test]
async fn waiting_ends_with_the_users_file_a_skip_or_a_cancel() {
    let run = CollectionRun::from_mods(vec![nexus_mod(0, 1, 10, false)]);
    run.provide_file(0, "/tmp/a.zip".into());
    assert_eq!(
        run.wait(0, |i| i.files.remove(&0)).await,
        Some(PathBuf::from("/tmp/a.zip"))
    );

    run.skip(0);
    assert_eq!(run.wait(0, |i| i.files.remove(&0)).await, None);

    let run = CollectionRun::from_mods(vec![nexus_mod(0, 1, 10, false)]);
    let waiting = {
        let run = run.clone();
        tokio::spawn(async move { run.wait(0, |i| i.files.remove(&0)).await })
    };
    tokio::time::sleep(Duration::from_millis(50)).await;
    run.cancel();
    assert_eq!(waiting.await.ok().flatten(), None);
}

#[test]
fn a_download_name_is_the_last_part_of_the_link_and_safe() {
    assert_eq!(
        file_name_of("https://example.org/dl/Pack-1.2.zip?token=a/b"),
        "Pack-1.2.zip"
    );
    assert_eq!(file_name_of("https://example.org/"), "download.zip");
    assert!(!file_name_of("https://example.org/..%2f..%2fx").contains('/'));
}

#[test]
fn another_file_of_an_installed_nexus_mod_counts_as_there() {
    let nexus = |mod_id, file_id| ModSource::Nexus {
        domain: "starfield".into(),
        mod_id,
        file_id,
    };
    assert!(same_mod(&nexus(106, 1), &nexus(106, 2)));
    assert!(!same_mod(&nexus(106, 1), &nexus(107, 1)));
}
