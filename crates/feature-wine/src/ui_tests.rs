//! Offline GPUI tests for `irori-wine`.

use crate::wine::{WineConfirmSpec, open_wine_confirm_dialog};
use gpui_kit::assets::IconName;
use gpui_kit::component::{Root, WindowExt as _};
use gpui_kit::{
    Bounds, Context, IntoElement, ParentElement as _, Render, Styled as _, Window, WindowBounds,
    WindowOptions, div, px, size,
};
use std::sync::atomic::{AtomicUsize, Ordering};

use std::sync::{Arc, Once, RwLock};

use anyhow::Result;
use futures::future::BoxFuture;
use gpui_kit::{AppContext as _, Modifiers, TestAppContext, VisualTestContext};
use irori_core::Paths;
use irori_services::{Backend, Permission, PowerAction, PowerSystem};
use irori_settings_schema::DynStore;

struct FakePower;

impl PowerSystem for FakePower {
    fn permissions(&self) -> BoxFuture<'_, Vec<(PowerAction, Permission)>> {
        Box::pin(async {
            vec![
                (PowerAction::Sleep, Permission::Yes),
                (PowerAction::PowerOff, Permission::Yes),
            ]
        })
    }

    fn perform(&self, _: PowerAction) -> BoxFuture<'_, Result<()>> {
        Box::pin(async { Ok(()) })
    }
}

static SHARED_SETTINGS_LOCK: RwLock<()> = RwLock::new(());

pub(crate) fn write_settings_lock() -> std::sync::RwLockWriteGuard<'static, ()> {
    SHARED_SETTINGS_LOCK
        .write()
        .unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn setup(cx: &mut TestAppContext) {
    setup_with(cx, Vec::new);
}

pub(crate) fn setup_with(cx: &mut TestAppContext, stores: impl FnOnce() -> Vec<DynStore>) {
    cx.executor().allow_parking();
    static PATHS: Once = Once::new();
    PATHS.call_once(|| {
        let dir = tempfile::tempdir().expect("temp dir").keep();
        Paths::init(Paths::under(&dir));
    });
    let backend = {
        let _guard = SHARED_SETTINGS_LOCK
            .read()
            .unwrap_or_else(|e| e.into_inner());
        Backend::start_for_tests(|_, _| stores()).expect("backend starts")
    };
    irori_services_prefixes::register(&backend);
    backend.set_power_system(Arc::new(FakePower));
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend, cx);
    });
}

struct RootShell {
    child: Option<gpui_kit::AnyView>,
}

impl Render for RootShell {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let mut root = div().size_full();
        if let Some(child) = &self.child {
            root = root.child(child.clone());
        }
        root
    }
}

fn open_dialog_host(cx: &mut TestAppContext, w: f32, h: f32) -> VisualTestContext {
    cx.update(|cx| cx.set_reduce_motion(true));
    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(w), px(h)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            let shell = cx.new(|_| RootShell { child: None });
            cx.new(|cx| Root::new(shell, window, cx))
        })
        .expect("dialog host window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    draw(&mut vcx);
    vcx
}

fn draw(vcx: &mut VisualTestContext) {
    vcx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
}

fn click(vcx: &mut VisualTestContext, selector: &'static str) {
    let bounds = vcx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is rendered"));
    vcx.simulate_click(bounds.center(), Modifiers::none());
    draw(vcx);
}

fn assert_within_viewport(
    vcx: &mut VisualTestContext,
    selector: &'static str,
    max_w: f32,
    max_h: f32,
) {
    let bounds = vcx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} must be rendered"));
    assert!(
        bounds.size.width > px(0.) && bounds.size.height > px(0.),
        "{selector} has empty bounds: {bounds:?}"
    );
    assert!(
        bounds.right() <= px(max_w + 2.0),
        "{selector} overflows right edge ({max_w}): {bounds:?}"
    );
    assert!(
        bounds.bottom() <= px(max_h + 2.0),
        "{selector} overflows bottom edge ({max_h}): {bounds:?}"
    );
}

#[gpui_kit::test]
fn wine_manager_offers_optional_split_view_on_ultrawide(cx: &mut TestAppContext) {
    setup(cx);
    let _lock = write_settings_lock();
    let options = cx.update(|_| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(2400.), px(1000.)),
        ))),
        ..Default::default()
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| crate::WineManagerView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();

    let header = vcx
        .debug_bounds("wine-header")
        .expect("wine header is rendered");
    assert!(
        header.size.width >= px(2200.),
        "wine manager expands fluidly across ultrawide viewports: header={:?}",
        header.size.width
    );
    assert_eq!(
        header.left(),
        px(0.),
        "wine header aligns left like other Settings sections: {header:?}"
    );
    let content = vcx
        .debug_bounds("wine-content")
        .expect("wine content is rendered");
    assert!(
        content.size.width >= px(2200.),
        "wine builds content expands fluidly across ultrawide viewports: {content:?}"
    );
    assert_eq!(
        content.left(),
        px(0.),
        "wine builds content aligns left: {content:?}"
    );
    let app = irori_settings_schema::settings::AppSettings::default();
    assert!(
        !app.download_proton_to_steam && !app.auto_update_components,
        "Steam Proton sharing and auto-updates remain opt-in by default"
    );
    assert!(vcx.debug_bounds("wine-controls").is_some());
    if irori_runtime::manager::ReleaseKind::available().is_empty() {
        assert!(vcx.debug_bounds("wine-tab-builds").is_some());
        assert!(vcx.debug_bounds("wine-split").is_none());
    } else {
        assert!(vcx.debug_bounds("wine-pane-installed").is_some());
        assert!(vcx.debug_bounds("wine-catalog-pane").is_none());
        click(&mut vcx, "wine-split");
    }
    let installed = vcx
        .debug_bounds("wine-installed-pane")
        .expect("installed pane renders");
    let available = irori_runtime::manager::ReleaseKind::available();
    if !available.is_empty() {
        assert!(
            installed.size.width <= px(520.),
            "installed pane stays compact while catalog expands on ultrawide: {installed:?}"
        );
        let catalog = vcx
            .debug_bounds("wine-catalog-pane")
            .expect("catalog pane renders");
        assert!(
            catalog.size.width >= px(1600.),
            "download catalog expands to fill remaining ultrawide space: {catalog:?}"
        );
    }
    if available.len() > 5 {
        click(&mut vcx, "wine-more-builds");
        let list = vcx
            .debug_bounds("wine-more-builds-list")
            .expect("More builds popover opens");
        let desc = vcx
            .debug_bounds("more-src-desc-Wine-Kron4ek")
            .expect("popover source description renders");
        assert!(
            desc.left() >= list.left() && desc.right() <= list.right(),
            "popover description stays within list bounds: desc={desc:?}, list={list:?}"
        );
    }

    click(&mut vcx, "wine-tab-prefixes");
    assert!(vcx.debug_bounds("wine-header").is_some());
    assert!(vcx.debug_bounds("wine-controls").is_none());
    let prefixes = vcx
        .debug_bounds("wine-prefixes-content")
        .expect("wine prefixes content is rendered");
    assert_eq!(
        prefixes.left(),
        px(0.),
        "wine prefixes content aligns left: {prefixes:?}"
    );

    click(&mut vcx, "wine-tab-builds");
    assert!(vcx.debug_bounds("wine-content").is_some());
    assert!(vcx.debug_bounds("wine-installed-pane").is_some());
}

#[gpui_kit::test]
fn wine_manager_switches_panes_on_narrow_viewport(cx: &mut TestAppContext) {
    if irori_runtime::manager::ReleaseKind::available().is_empty() {
        return;
    }
    setup(cx);
    let options = cx.update(|_| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(820.), px(900.)),
        ))),
        ..Default::default()
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| crate::WineManagerView::new(window, cx))
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    vcx.update_window(handle, |_, w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    })
    .unwrap();
    vcx.run_until_parked();

    assert!(vcx.debug_bounds("wine-pane-installed").is_some());
    assert!(vcx.debug_bounds("wine-pane-download").is_some());
    assert!(vcx.debug_bounds("wine-installed-pane").is_some());
    assert!(vcx.debug_bounds("wine-catalog-pane").is_none());

    click(&mut vcx, "wine-pane-download");
    assert!(vcx.debug_bounds("wine-catalog-pane").is_some());
    assert!(vcx.debug_bounds("wine-installed-pane").is_none());

    click(&mut vcx, "wine-pane-installed");
    assert!(vcx.debug_bounds("wine-installed-pane").is_some());
}

fn sample_proton_releases(
    kind: irori_runtime::manager::ReleaseKind,
) -> Vec<irori_runtime::manager::Release> {
    let type_str = kind.type_str();
    let mut list = vec![irori_runtime::manager::Release {
        version: format!("{type_str}-latest"),
        kind: type_str.to_string(),
        date: "2026-12-01".into(),
        download: "https://example.invalid/latest.tar.gz".into(),
        downsize: 571 * 1024 * 1024,
        disksize: 0,
        checksum: String::new(),
        release_notes_link: String::new(),
        install_dir: None,
        is_installed: None,
        has_update: None,
        previous_dir: None,
        download_v3: None,
        checksum_v3: None,
        prerelease: false,
    }];
    for minor in (1..=10).rev() {
        list.push(irori_runtime::manager::Release {
            version: format!("{type_str}11-{minor}"),
            kind: type_str.to_string(),
            date: format!("2026-11-{minor:02}"),
            download: format!("https://example.invalid/11-{minor}.tar.gz"),
            downsize: 540 * 1024 * 1024,
            disksize: 0,
            checksum: String::new(),
            release_notes_link: String::new(),
            install_dir: None,
            is_installed: None,
            has_update: None,
            previous_dir: None,
            download_v3: None,
            checksum_v3: None,
            prerelease: false,
        });
    }
    list
}

fn scroll_wheel(vcx: &mut VisualTestContext, at: gpui_kit::Point<gpui_kit::Pixels>, dy: f32) {
    vcx.simulate_event(gpui_kit::ScrollWheelEvent {
        position: at,
        delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(dy))),
        ..Default::default()
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.run_until_parked();
}

#[gpui_kit::test]
fn wine_manager_scrolls_proton_catalog_in_compact_windowed_viewports(cx: &mut TestAppContext) {
    let Some(&kind) = irori_runtime::manager::ReleaseKind::available().first() else {
        return;
    };
    setup(cx);
    let options = cx.update(|_| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(820.), px(540.)),
        ))),
        ..Default::default()
    });
    let (handle, _view) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| {
                crate::WineManagerView::new_with_releases_for_test(
                    kind,
                    sample_proton_releases(kind),
                    window,
                    cx,
                )
            })
        })
        .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    vcx.update_window(handle, |_, w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    })
    .unwrap();
    vcx.run_until_parked();

    click(&mut vcx, "wine-pane-download");
    vcx.update_window(handle, |_, w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    })
    .unwrap();
    vcx.run_until_parked();

    let viewport = vcx
        .debug_bounds("wine-content-scroll")
        .expect("narrow windowed view wraps wine-content in a page scroll region");
    assert!(
        viewport.size.height >= px(300.),
        "page scroll viewport keeps usable height on a 540px window: {viewport:?}"
    );
    let catalog_body = vcx
        .debug_bounds("wine-catalog-scroll")
        .expect("catalog body renders inside page scroll");
    assert!(
        catalog_body.size.height > px(200.),
        "catalog body is not squeezed to 0px in a compact window: {catalog_body:?}"
    );

    let key = format!("{}:{}11-6", kind.type_str(), kind.type_str());
    let selector: &'static str = Box::leak(format!("wine-capsule-{key}").into_boxed_str());
    let before = vcx
        .debug_bounds(selector)
        .expect("numbered release capsule is laid out");
    scroll_wheel(&mut vcx, viewport.center(), -260.);
    scroll_wheel(&mut vcx, viewport.center(), -260.);
    let after = vcx
        .debug_bounds(selector)
        .expect("numbered release capsule remains laid out after wheel scroll");
    assert!(
        after.top() < before.top(),
        "mouse wheel scrolls the catalog upward in narrow mode: before={before:?}, after={after:?}"
    );
    assert!(
        after.top() < viewport.bottom() && after.bottom() > viewport.top(),
        "scrolled release capsule is visible inside the scroll viewport: after={after:?}, viewport={viewport:?}"
    );
}

#[gpui_kit::test]
fn wine_manager_scrolls_proton_catalog_in_wide_short_and_tall_viewports(cx: &mut TestAppContext) {
    let Some(&kind) = irori_runtime::manager::ReleaseKind::available().first() else {
        return;
    };
    setup(cx);

    // Wide but short window (below SPLIT_MIN_HEIGHT_REM): falls back to outer page scroll
    // while keeping both panes side by side.
    let short_options = cx.update(|_| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(1400.), px(480.)),
        ))),
        ..Default::default()
    });
    let (short_handle, _short_view) = cx.update(|cx| {
        gpui_kit::open_window(short_options, cx, |window, cx| {
            cx.new(|cx| {
                crate::WineManagerView::new_with_releases_for_test(
                    kind,
                    sample_proton_releases(kind),
                    window,
                    cx,
                )
            })
        })
        .expect("short wide window opens")
    });
    let mut short_vcx = VisualTestContext::from_window(short_handle, cx);
    short_vcx.run_until_parked();
    short_vcx
        .update_window(short_handle, |_, w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        })
        .unwrap();
    short_vcx.run_until_parked();

    click(&mut short_vcx, "wine-split");
    assert!(short_vcx.debug_bounds("wine-installed-pane").is_some());
    assert!(short_vcx.debug_bounds("wine-catalog-pane").is_some());
    let short_scroll = short_vcx
        .debug_bounds("wine-content-scroll")
        .expect("short wide viewport enables page scroll");
    let key = format!("{}:{}11-6", kind.type_str(), kind.type_str());
    let selector: &'static str = Box::leak(format!("wine-capsule-{key}").into_boxed_str());
    let before = short_vcx
        .debug_bounds(selector)
        .expect("release capsule renders in short wide window");
    scroll_wheel(&mut short_vcx, short_scroll.center(), -260.);
    let after = short_vcx
        .debug_bounds(selector)
        .expect("release capsule renders after wheel scroll");
    assert!(
        after.top() < before.top(),
        "mouse wheel scrolls releases in wide short window: before={before:?}, after={after:?}"
    );

    // Wide and tall window: keeps independent inner pane scrolling.
    let tall_options = cx.update(|_| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(1400.), px(760.)),
        ))),
        ..Default::default()
    });
    let (tall_handle, _tall_view) = cx.update(|cx| {
        gpui_kit::open_window(tall_options, cx, |window, cx| {
            cx.new(|cx| {
                crate::WineManagerView::new_with_releases_for_test(
                    kind,
                    sample_proton_releases(kind),
                    window,
                    cx,
                )
            })
        })
        .expect("tall wide window opens")
    });
    let mut tall_vcx = VisualTestContext::from_window(tall_handle, cx);
    tall_vcx.run_until_parked();
    tall_vcx
        .update_window(tall_handle, |_, w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        })
        .unwrap();
    tall_vcx.run_until_parked();

    click(&mut tall_vcx, "wine-split");
    assert!(
        tall_vcx.debug_bounds("wine-content-scroll").is_none(),
        "tall wide viewport keeps split independent scrolling"
    );
    let catalog_scroll = tall_vcx
        .debug_bounds("wine-catalog-scroll")
        .expect("catalog pane has its own scroll viewport");
    assert!(
        catalog_scroll.size.height >= px(360.),
        "catalog scroll viewport keeps generous height with intro inside scroll: {catalog_scroll:?}"
    );
    let tall_before = tall_vcx
        .debug_bounds(selector)
        .expect("release capsule renders in tall wide window");
    scroll_wheel(&mut tall_vcx, catalog_scroll.center(), -220.);
    let tall_after = tall_vcx
        .debug_bounds(selector)
        .expect("release capsule renders after catalog wheel scroll");
    assert!(
        tall_after.top() < tall_before.top(),
        "mouse wheel scrolls inside catalog pane on tall wide viewport: before={tall_before:?}, after={tall_after:?}"
    );
}

#[gpui_kit::test]
fn pass2_wine_confirm_modals_clicks_and_footer_narrow_960x600(cx: &mut TestAppContext) {
    setup(cx);
    let _settings_guard = write_settings_lock();

    let mut vcx = open_dialog_host(cx, 960., 600.);

    // Cancel path: closes modal and does not invoke on_confirm.
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_cancel = Arc::clone(&hits);
    vcx.update(|window, cx| {
        open_wine_confirm_dialog(
            WineConfirmSpec {
                id_prefix: "wine-rm",
                icon: IconName::Trash,
                title: "Remove GE-Proton 9-25?".into(),
                description: "This removes the runner files from disk.".into(),
                detail: Some("/tmp/runners/GE-Proton9-25".into()),
                confirm_label: "Remove".into(),
                danger: true,
            },
            move |_, _| {
                hits_cancel.fetch_add(1, Ordering::SeqCst);
            },
            window,
            cx,
        );
    });
    draw(&mut vcx);
    assert_within_viewport(&mut vcx, "wine-rm-cancel", 960., 600.);
    assert_within_viewport(&mut vcx, "wine-rm-confirm", 960., 600.);
    click(&mut vcx, "wine-rm-cancel");
    assert!(!vcx.update(|window, cx| window.has_active_dialog(cx)));
    assert_eq!(hits.load(Ordering::SeqCst), 0);

    // Confirm path: closes modal and invokes on_confirm via window.defer.
    let hits_confirm = Arc::clone(&hits);
    vcx.update(|window, cx| {
        open_wine_confirm_dialog(
            WineConfirmSpec {
                id_prefix: "wine-rb",
                icon: IconName::RotateCcw,
                title: "Rollback prefix?".into(),
                description: "Restore previous Wine runner for this prefix.".into(),
                detail: Some("/tmp/prefixes/cyberpunk".into()),
                confirm_label: "Rollback".into(),
                danger: false,
            },
            move |_, _| {
                hits_confirm.fetch_add(1, Ordering::SeqCst);
            },
            window,
            cx,
        );
    });
    draw(&mut vcx);
    assert_within_viewport(&mut vcx, "wine-rb-cancel", 960., 600.);
    assert_within_viewport(&mut vcx, "wine-rb-confirm", 960., 600.);
    click(&mut vcx, "wine-rb-confirm");
    assert!(!vcx.update(|window, cx| window.has_active_dialog(cx)));
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}
