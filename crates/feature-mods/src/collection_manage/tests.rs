use std::time::{Duration, Instant};

use gpui_kit::component::WindowExt as _;
use gpui_kit::{AppContext as _, TestAppContext, WindowOptions};
use irori_core::{GameId, Runner};
use irori_mods::collection_record::{CollectionMember, InstalledCollection};
use irori_mods::{ModEntry, ModLibrary, ModList, ModSource};

use super::RemovalDialog;
use crate::ui_tests::setup;

fn entry(id: &str, file_id: u64) -> ModEntry {
    ModEntry {
        id: id.into(),
        name: id.into(),
        version: None,
        author: None,
        summary: None,
        source: source(file_id),
        addon: false,
        enabled: true,
        installed_at: String::new(),
        size: 0,
        files: 0,
        dependencies: Vec::new(),
        deploy_to_root: false,
        root_strip_prefix: None,
    }
}

/// Run the UI and the backend until `done`, with a deadline.
fn wait_for(cx: &mut TestAppContext, mut done: impl FnMut(&mut TestAppContext) -> bool) {
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        if done(cx) {
            return;
        }
        assert!(Instant::now() < until, "timed out");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn source(file_id: u64) -> ModSource {
    ModSource::Nexus {
        domain: "skyrimspecialedition".into(),
        mod_id: file_id,
        file_id,
    }
}

fn record(slug: &str, ids: &[(&str, u64)]) -> InstalledCollection {
    InstalledCollection {
        revision: None,
        slug: slug.into(),
        name: slug.into(),
        profile: None,
        mods: ids
            .iter()
            .map(|(id, file)| CollectionMember {
                id: (*id).into(),
                source: source(*file),
                added: true,
            })
            .collect(),
    }
}

#[gpui::test]
fn a_shared_mod_is_kept_and_warned_about(cx: &mut TestAppContext) {
    setup(cx);
    cx.update(crate::init);
    let game = GameId::new(Runner::Gog, "collection-dialog");
    let lib = ModLibrary::for_game(&game);
    lib.save(&ModList {
        mods: vec![entry("own", 1), entry("shared", 2)],
        ..Default::default()
    })
    .expect("mods");
    lib.save_collections(&[
        record("a", &[("own", 1), ("shared", 2)]),
        record("b", &[("shared", 2)]),
    ])
    .expect("record");
    let (handle, dialog) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| RemovalDialog::new(game.clone(), "a".into(), "a".into(), window, cx))
        })
        .expect("open window")
    });
    let picked = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let d = dialog.read(cx);
            d.load.ready().map(|_| {
                let mut ids: Vec<String> = d.picked.iter().cloned().collect();
                ids.sort();
                ids
            })
        })
    };
    wait_for(cx, |cx| picked(cx).is_some());
    assert_eq!(picked(cx), Some(vec!["own".to_string()]));

    // Ticking the shared mod asks first and leaves it unticked.
    let asked = cx
        .update_window(handle, |_, window, cx| {
            dialog.update(cx, |d, cx| d.pick("shared".into(), true, window, cx));
            window.has_active_dialog(cx)
        })
        .expect("update window");
    assert!(asked, "no warning for a mod in use");
    assert_eq!(picked(cx), Some(vec!["own".to_string()]));

    cx.update_window(handle, |_, window, cx| {
        dialog.update(cx, |d, cx| d.remove(window, cx));
    })
    .expect("update window");
    wait_for(cx, |_| lib.collections().is_ok_and(|all| all.len() == 1));
    let left = lib.load().expect("mods").mods;
    assert_eq!(
        left.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
        ["shared"]
    );
}

#[test]
fn only_a_collection_with_an_update_offers_it() {
    let game = GameId::new(Runner::Gog, "collection-update");
    let mut found = irori_services_mods::InstalledCollectionSummary {
        slug: "a".into(),
        name: "a".into(),
        mods: 1,
        active: 1,
        switched: 1,
        update: false,
    };
    let without = super::collection_buttons(&game, &found, 0).len();
    found.update = true;
    assert_eq!(
        super::collection_buttons(&game, &found, 0).len(),
        without + 1
    );
}
