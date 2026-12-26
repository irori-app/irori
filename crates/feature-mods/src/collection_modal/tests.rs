use std::time::{Duration, Instant};

use gpui_kit::{AppContext as _, TestAppContext, VisualTestContext, WindowOptions, px};
use irori_core::{GameId, Runner};
use irori_services_mods::{CollectionPage, CollectionSummary};

use super::{CollectionModal, CollectionModalStart, LoadState};
use crate::ui_tests::setup;

/// The game page's collections dialog shows the same tiles as the store.
#[gpui::test]
fn the_collections_dialog_shows_tiles_in_rows(cx: &mut TestAppContext) {
    setup(cx);
    cx.update(crate::init);
    // The game is not in the library, so the search asks no server.
    let game = GameId::new(Runner::Gog, "collection-tiles");
    let (handle, modal) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| CollectionModal::new(game, CollectionModalStart::Browse, false, window, cx))
        })
        .expect("open window")
    });
    // Let that search fail first, then put results in.
    let deadline = Instant::now() + Duration::from_secs(10);
    while cx.update(|cx| modal.read(cx).results.is_loading()) {
        std::thread::sleep(Duration::from_millis(10));
        cx.run_until_parked();
        assert!(Instant::now() < deadline, "the search never ended");
    }
    let items = (0..4)
        .map(|n| CollectionSummary {
            slug: format!("c{n}"),
            name: format!("Collection {n}"),
            ..Default::default()
        })
        .collect();
    cx.update(|cx| {
        modal.update(cx, |m, cx| {
            m.results = LoadState::Ready((CollectionPage { items, total: 4 }, 0));
            cx.notify();
        });
    });
    let mut cx = VisualTestContext::from_window(handle, cx);
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let first = cx.debug_bounds("coll-tile-0").expect("first tile");
    let beside = cx.debug_bounds("coll-tile-1").expect("second tile");
    let below = cx.debug_bounds("coll-tile-2").expect("third tile");
    // Without artwork the name, author and stats fit beside a compact icon.
    assert!(
        (px(88.)..px(150.)).contains(&first.size.height),
        "unexpected artless tile height: {first:?}"
    );
    assert_eq!(first.size.height, beside.size.height);
    assert!(beside.left() >= first.right(), "not side by side");
    assert!(below.top() >= first.bottom(), "rows overlap");
}

#[gpui::test]
fn collection_connect_resumes_only_the_pending_preview(cx: &mut TestAppContext) {
    use super::{NexusConnected, Stage, StoreNexusUser};
    setup(cx);
    cx.update(crate::init);
    let game = GameId::new(Runner::Gog, "connect-preview");
    let (handle, modal) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| {
                CollectionModal::new(
                    game,
                    CollectionModalStart::Preview {
                        slug: "skyline".into(),
                        revision: Some(7),
                    },
                    false,
                    window,
                    cx,
                )
            })
        })
        .expect("open window")
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    while cx.update(|cx| {
        matches!(
            &modal.read(cx).stage,
            Stage::Preview {
                load: LoadState::Loading,
                ..
            }
        )
    }) {
        std::thread::sleep(Duration::from_millis(10));
        cx.run_until_parked();
        assert!(Instant::now() < deadline);
    }
    let mut cx = VisualTestContext::from_window(handle, cx);
    let connected = || {
        NexusConnected(StoreNexusUser {
            name: "tester".into(),
            is_premium: false,
        })
    };
    cx.update(|w,cx|{
        w.draw(cx).clear(cx);
        assert!(matches!(&modal.read(cx).stage,Stage::Connect{slug,revision:Some(7),allow_back:false,..} if slug=="skyline"));
        cx.set_global(connected());
    });
    cx.update(|_, cx| {
        modal.update(cx, |m, cx| {
            assert!(matches!(&m.stage, Stage::Preview { .. }));
            m.back(cx);
        });
        cx.set_global(connected());
    });
    cx.run_until_parked();
    cx.update(|_, cx| assert!(matches!(modal.read(cx).stage, Stage::Browse)));
}
