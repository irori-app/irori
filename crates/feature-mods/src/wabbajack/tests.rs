use std::time::{Duration, Instant};

use gpui_kit::{AppContext as _, TestAppContext, VisualTestContext, WindowOptions, px, size};
use irori_core::{GameId, Paths, Runner};
use irori_mods::wabbajack::Modlist;
use irori_services_mods::wabbajack::{InstalledList, current_run, dismiss_run};

use super::WabbajackView;
use crate::game_mods::helpers::Load;
use crate::ui_tests::{setup, write_settings_lock};
use irori_ui::models;

/// The folder picker hands over on the UI thread, which has no Tokio runtime;
/// and a finished run must not hide a list's page opened after it.
#[gpui::test]
fn a_finished_run_does_not_hide_a_lists_page(cx: &mut TestAppContext) {
    setup(cx);
    cx.update(crate::init);
    // The game is not in the library, so nothing asks the network.
    let game = GameId::new(Runner::Gog, "wabbajack-regression");
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| WabbajackView::new(game, false, window, cx))
        })
        .expect("open window")
    });
    let list = Modlist {
        image: None,
        summary: String::new(),
        tags: Vec::new(),
        website: None,
        discord: None,
        id: "repo/list".into(),
        title: "List".into(),
        author: String::new(),
        version: String::new(),
        game: "skyrimspecialedition".into(),
        readme: None,
        download_bytes: 0,
        installed_bytes: 0,
        official: true,
        nsfw: false,
    };
    let folder = Paths::get().data.join("wabbajack-lists");
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| v.start(&list, folder, window, cx));
    })
    .expect("update window");
    // Without a Nexus key the run ends at once, before any download.
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        std::thread::sleep(Duration::from_millis(10));
        cx.run_until_parked();
        if let Some(outcome) = current_run().and_then(|r| r.status().outcome) {
            assert!(outcome.is_err_and(|e| e.contains("API key")));
            break;
        }
        assert!(Instant::now() < deadline, "the run never ended");
    }
    let other = Modlist {
        // Not a gallery id, so reading its files asks no server.
        id: "other".into(),
        ..list.clone()
    };
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.show_list(other, window, cx);
            assert!(!v.shows_run(), "the run hides the list's page");
        });
    })
    .expect("update window");
    dismiss_run();
}

/// The virtualized rows take their height from the tiles; tiles without a
/// height of their own end up on top of each other.
#[gpui::test]
fn the_rows_of_tiles_do_not_overlap(cx: &mut TestAppContext) {
    check_rows(cx, false);
}

#[gpui::test]
fn the_tiles_in_the_store_are_laid_out_in_rows(cx: &mut TestAppContext) {
    check_rows(cx, true);
}

#[gpui::test]
fn unofficial_and_nsfw_lists_show_only_when_asked_for(cx: &mut TestAppContext) {
    setup(cx);
    // After `setup`, which takes the same lock to read.
    let _settings = write_settings_lock();
    cx.update(crate::init);
    let game = GameId::new(Runner::Gog, "wabbajack-filters");
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| WabbajackView::new(game, false, window, cx))
        })
        .expect("open window")
    });
    let list = |id: &str, official, nsfw| Modlist {
        image: None,
        summary: String::new(),
        tags: Vec::new(),
        website: None,
        discord: None,
        id: id.into(),
        title: id.into(),
        author: String::new(),
        version: String::new(),
        game: "skyrimspecialedition".into(),
        readme: None,
        download_bytes: 0,
        installed_bytes: 0,
        official,
        nsfw,
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    while cx.update(|cx| view.read(cx).lists.ready().is_none() && !view.read(cx).failed()) {
        std::thread::sleep(Duration::from_millis(10));
        cx.run_until_parked();
        assert!(Instant::now() < deadline, "the gallery never answered");
    }
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.lists = Load::Ready(vec![
                list("official", true, false),
                list("unofficial", false, false),
                list("adult", true, true),
            ]);
            v.run = None;
            cx.notify();
        });
    });
    let mut cx = VisualTestContext::from_window(handle, cx);
    let shown = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        ["wj-tile-0", "wj-tile-1", "wj-tile-2"]
            .into_iter()
            .filter(|tile| cx.debug_bounds(tile).is_some())
            .count()
    };
    assert_eq!(shown(&mut cx), 1);
    for (unofficial, nsfw, count) in [(true, false, 2), (false, true, 2), (true, true, 3)] {
        cx.update(|_, cx| {
            models(cx).settings.clone().update(cx, |s, cx| {
                let app = std::sync::Arc::make_mut(&mut s.app);
                app.wabbajack_unofficial = unofficial;
                app.wabbajack_nsfw = nsfw;
                cx.notify();
            });
        });
        assert_eq!(shown(&mut cx), count, "{unofficial} {nsfw}");
    }
}

#[gpui::test]
fn a_newer_version_of_an_installed_list_is_offered(cx: &mut TestAppContext) {
    setup(cx);
    cx.update(crate::init);
    let game = GameId::new(Runner::Gog, "wabbajack-update");
    let (_, view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| WabbajackView::new(game, false, window, cx))
        })
        .expect("open window")
    });
    cx.run_until_parked();
    let list = Modlist {
        image: None,
        summary: String::new(),
        tags: Vec::new(),
        website: None,
        discord: None,
        id: "repo/list".into(),
        title: "List".into(),
        author: String::new(),
        version: "2".into(),
        game: "skyrimspecialedition".into(),
        readme: None,
        download_bytes: 0,
        installed_bytes: 0,
        official: true,
        nsfw: false,
    };
    let have = |version: Option<&str>, id: Option<&str>| InstalledList {
        game: "gog:wabbajack-update".into(),
        title: "List".into(),
        folder: "/lists/list".into(),
        list: id.map(Into::into),
        version: version.map(Into::into),
    };
    // A folder added by hand or installed without a noted version stays quiet.
    for (installed, offered) in [
        (have(Some("1"), Some("repo/list")), true),
        (have(Some("2"), Some("repo/list")), false),
        (have(None, Some("repo/list")), false),
        (have(Some("1"), None), false),
    ] {
        cx.update(|cx| {
            view.update(cx, |v, _| {
                v.installed = vec![installed.clone()];
                assert_eq!(v.outdated_folder(&list).is_some(), offered, "{installed:?}");
            });
        });
    }
}

/// A tile taller than the pane of a low window shows no more than its art.
#[gpui::test]
fn a_low_window_keeps_the_lists_usable(cx: &mut TestAppContext) {
    let mut cx = with_lists(cx, true);
    for (width, height, shortest, tallest) in [
        (960., 600., 80., 160.),
        (1280., 800., 180., 240.),
        (1920., 1080., 260., 300.),
    ] {
        cx.simulate_resize(size(px(width), px(height)));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let tile = cx.debug_bounds("wj-tile-0").expect("first tile");
        assert!(
            tile.size.height > px(shortest) && tile.size.height < px(tallest),
            "at {width}x{height}: {tile:?}"
        );
    }
}

/// A view showing twelve lists.
fn with_lists(cx: &mut TestAppContext, embedded: bool) -> VisualTestContext {
    setup(cx);
    cx.update(crate::init);
    let game = GameId::new(Runner::Gog, "wabbajack-layout");
    let list = |n: usize| Modlist {
        image: None,
        summary: String::new(),
        tags: Vec::new(),
        website: None,
        discord: None,
        id: format!("repo/{n}"),
        title: format!("List {n}"),
        author: "Author".into(),
        version: "1".into(),
        game: "skyrimspecialedition".into(),
        readme: None,
        download_bytes: 1,
        installed_bytes: 2,
        official: true,
        nsfw: false,
    };
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| WabbajackView::new(game, embedded, window, cx))
        })
        .expect("open window")
    });
    // Let the backend answer for the unknown game first, then put lists in.
    let deadline = Instant::now() + Duration::from_secs(10);
    while cx.update(|cx| view.read(cx).lists.ready().is_none() && !view.read(cx).failed()) {
        std::thread::sleep(Duration::from_millis(10));
        cx.run_until_parked();
        assert!(Instant::now() < deadline, "the gallery never answered");
    }
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.lists = Load::Ready((0..12).map(list).collect());
            v.run = None;
            cx.notify();
        });
    });
    let mut cx = VisualTestContext::from_window(handle, cx);
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx
}

fn check_rows(cx: &mut TestAppContext, embedded: bool) {
    let mut cx = with_lists(cx, embedded);
    let first = cx.debug_bounds("wj-tile-0").expect("first tile");
    let beside = cx.debug_bounds("wj-tile-1").expect("second tile");
    assert!(first.size.height > px(150.), "tile too flat: {first:?}");
    assert!(beside.left() >= first.right(), "not side by side");
    // The store's pane may hold more columns than the dialog.
    let below = (2..5)
        .filter_map(|n| cx.debug_bounds(Box::leak(format!("wj-tile-{n}").into_boxed_str())))
        .find(|tile| tile.left() == first.left())
        .expect("tile in the second row");
    assert!(
        below.top() >= first.bottom(),
        "rows overlap: {first:?} and {below:?}"
    );
}
