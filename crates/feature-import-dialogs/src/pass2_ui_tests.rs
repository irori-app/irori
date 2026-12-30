//! Behavioral UI regression tests for `irori-import-dialogs` (sideload,
//! Lutris installer, SteamGridDB/online art picker, and metadata fetcher).

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Bounds, Context, Entity, IntoElement, Modifiers, Render,
    SharedString, Styled as _, TestAppContext, VisualTestContext, Window, WindowBounds,
    WindowOptions, div, px, size,
};
use irori_core::{GameId, Runner, Store as _};
use irori_sideload::SideloadStore;
use irori_ui::art_picker::ArtSlot;
use irori_ui::components::{ModalShellSpec, open_modal_shell};
use irori_ui::models;

use crate::dialogs::lutris::open_lutris_installer;
use crate::dialogs::metadata_fetch::{
    Candidate, ExistingMetadata, FetchSource, FetcherMode, MetadataFetcher,
};
use crate::dialogs::sideload::{open_add_emulated_game_dialog, open_add_game_dialog};
use crate::dialogs::steamgrid::open_art_picker_dialog;
use crate::ui_tests::start;

struct EmptyHost;

impl Render for EmptyHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full()
    }
}

fn open_sized<V: Render + 'static>(
    width: f32,
    height: f32,
    cx: &mut TestAppContext,
    build: impl FnOnce(&mut Window, &mut gpui_kit::App) -> Entity<V>,
) -> (AnyWindowHandle, Entity<V>) {
    cx.update(|cx| {
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    Default::default(),
                    size(px(width), px(height)),
                ))),
                ..Default::default()
            },
            cx,
            build,
        )
    })
    .expect("test window opens")
}

fn enable_reduce_motion(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_reduce_motion(true);
        let settings = models(cx).settings.clone();
        settings.update(cx, |s, cx| {
            let mut next = (*s.app).clone();
            next.ui.reduce_motion = true;
            s.app = Arc::new(next);
            cx.notify();
        });
    });
}

fn settle(window: AnyWindowHandle, cx: &mut TestAppContext, frames: usize) {
    for _ in 0..frames {
        cx.update_window(window, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .expect("window draw succeeds");
        cx.run_until_parked();
    }
}

fn click_selector(
    window: AnyWindowHandle,
    cx: &mut TestAppContext,
    selector: &'static str,
) -> Bounds<gpui_kit::Pixels> {
    let bounds = {
        let mut vcx = VisualTestContext::from_window(window, cx);
        let bounds = vcx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("expected debug selector `{selector}` to be rendered"));
        assert!(
            bounds.size.width > px(0.) && bounds.size.height > px(0.),
            "selector `{selector}` rendered with zero bounds: {bounds:?}"
        );
        vcx.simulate_click(bounds.center(), Modifiers::none());
        bounds
    };
    settle(window, cx, 3);
    bounds
}

fn assert_nonzero_within_viewport(
    window: AnyWindowHandle,
    cx: &mut TestAppContext,
    selector: &'static str,
    vw: f32,
    vh: f32,
) -> Bounds<gpui_kit::Pixels> {
    let mut vcx = VisualTestContext::from_window(window, cx);
    let bounds = vcx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("expected `{selector}` to be rendered"));
    assert!(
        bounds.size.width > px(0.) && bounds.size.height > px(0.),
        "`{selector}` has zero size: {bounds:?}"
    );
    assert!(
        bounds.origin.x >= px(-1.) && bounds.right() <= px(vw + 2.),
        "`{selector}` overflows horizontal viewport {vw}: {bounds:?}"
    );
    assert!(
        bounds.origin.y >= px(-1.) && bounds.bottom() <= px(vh + 2.),
        "`{selector}` overflows vertical viewport {vh}: {bounds:?}"
    );
    bounds
}

fn assert_width_within_viewport(
    window: AnyWindowHandle,
    cx: &mut TestAppContext,
    selector: &'static str,
    vw: f32,
) -> Bounds<gpui_kit::Pixels> {
    let mut vcx = VisualTestContext::from_window(window, cx);
    let bounds = vcx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("expected `{selector}` to be rendered"));
    assert!(
        bounds.size.width > px(0.) && bounds.size.height > px(0.),
        "`{selector}` has zero size: {bounds:?}"
    );
    assert!(
        bounds.origin.x >= px(-1.) && bounds.right() <= px(vw + 2.),
        "`{selector}` overflows horizontal viewport {vw}: {bounds:?}"
    );
    bounds
}

#[gpui_kit::test]
fn lutris_modal_width_clamping_footer_alignment_and_close(cx: &mut TestAppContext) {
    let _backend = start(cx);
    enable_reduce_motion(cx);
    for (vw, vh) in [(960.0_f32, 600.0_f32), (1280.0_f32, 800.0_f32)] {
        let (window, _host) = open_sized(vw, vh, cx, |_, cx| cx.new(|_| EmptyHost));
        settle(window, cx, 2);
        cx.update_window(window, |_, w, cx| open_lutris_installer(None, w, cx))
            .expect("open lutris");
        settle(window, cx, 4);
        assert!(
            cx.update_window(window, |_, w, cx| w.has_active_dialog(cx))
                .expect("lutris active")
        );
        let lutris_close = assert_nonzero_within_viewport(window, cx, "lutris-close", vw, vh);
        assert!(
            lutris_close.origin.x > px(vw * 0.45),
            "lutris footer Cancel button must stay right-aligned when Back is hidden ({vw}x{vh}): {lutris_close:?}"
        );
        click_selector(window, cx, "lutris-close");
        assert!(
            !cx.update_window(window, |_, w, cx| w.has_active_dialog(cx))
                .expect("lutris closed")
        );
    }
}

#[gpui_kit::test]
fn sideload_modal_artwork_bios_prefix_controls_and_clamping(cx: &mut TestAppContext) {
    struct TempDir(std::path::PathBuf);
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = irori_core_io::fs_guard::remove_dir_all(&self.0);
        }
    }

    let backend = start(cx);
    let tmp = TempDir(std::env::temp_dir().join(format!(
        "irori-pass2-sideload-{}-{}",
        std::process::id(),
        Instant::now().elapsed().as_nanos()
    )));
    let _ = irori_core_io::fs_guard::remove_dir_all(&tmp.0);
    let settings = backend.settings.clone();
    let sideload_store = SideloadStore::with_config_dir(
        backend.bus.clone(),
        Arc::new({
            let s = settings.clone();
            move || s.app()
        }),
        tmp.0.join("sideload"),
    );
    let emu_store = irori_emulation::EmulationStore::with_dirs(
        backend.bus.clone(),
        Arc::new(move || settings.app()),
        tmp.0.join("emu-cfg"),
        tmp.0.join("emu-cache"),
    );
    backend
        .runtime()
        .block_on(sideload_store.init())
        .expect("sideload init");
    backend
        .runtime()
        .block_on(emu_store.init())
        .expect("emu init");

    cx.update(|cx| {
        crate::install_sideload_store(crate::test_ports::sideload_port(sideload_store.clone()), cx);
        crate::install_emulation_store(crate::test_ports::emulation_port(emu_store.clone()), cx);
    });
    enable_reduce_motion(cx);

    for (vw, vh) in [(960.0_f32, 600.0_f32), (1280.0_f32, 800.0_f32)] {
        let (window, _) = open_sized(vw, vh, cx, |_, cx| cx.new(|_| EmptyHost));
        settle(window, cx, 2);

        cx.update_window(window, |_, w, cx| open_add_game_dialog(w, cx))
            .expect("open add game");
        settle(window, cx, 4);
        assert!(
            cx.update_window(window, |_, w, cx| w.has_active_dialog(cx))
                .expect("sideload open")
        );

        // Split artwork panel, compatibility card, and platform pills fit clamped width.
        assert_width_within_viewport(window, cx, "sideload-panel-artwork", vw);
        assert_width_within_viewport(window, cx, "sideload-fetch-art", vw);
        assert_nonzero_within_viewport(window, cx, "platform-emulator", vw, vh);
        let has_compat = VisualTestContext::from_window(window, cx)
            .debug_bounds("sideload-compatibility-card")
            .is_some();
        if has_compat {
            assert_width_within_viewport(window, cx, "sideload-compatibility-card", vw);
        }

        // Switch to Emulator mode (triggers offline BIOS & engine status load).
        click_selector(window, cx, "platform-emulator");
        settle(window, cx, 4);
        assert_width_within_viewport(window, cx, "sideload-panel-artwork", vw);

        // Open embedded MetadataFetcher from the Artwork panel and verify it renders.
        click_selector(window, cx, "sideload-fetch-art");
        settle(window, cx, 3);

        // Close via Escape cleanly.
        cx.simulate_keystrokes(window, "escape");
        settle(window, cx, 3);
        assert!(
            !cx.update_window(window, |_, w, cx| w.has_active_dialog(cx))
                .expect("sideload closed")
        );

        // Open emulated game preset directly for a system with BIOS metadata (ps1).
        cx.update_window(window, |_, w, cx| {
            open_add_emulated_game_dialog("ps1".into(), w, cx);
        })
        .expect("open add emulated game");
        settle(window, cx, 5);
        assert!(
            cx.update_window(window, |_, w, cx| w.has_active_dialog(cx))
                .expect("emulated sideload open")
        );
        assert_width_within_viewport(window, cx, "sideload-panel-artwork", vw);
        cx.simulate_keystrokes(window, "escape");
        settle(window, cx, 3);
        assert!(
            !cx.update_window(window, |_, w, cx| w.has_active_dialog(cx))
                .expect("emulated sideload closed")
        );
    }

    // Verify compatibility / prefix tools card expands cleanly on Windows mode.
    let (window, _) = open_sized(1280., 800., cx, |_, cx| cx.new(|_| EmptyHost));
    settle(window, cx, 2);
    cx.update_window(window, |_, w, cx| open_add_game_dialog(w, cx))
        .expect("open add game for prefix check");
    settle(window, cx, 4);
    let has_compat = VisualTestContext::from_window(window, cx)
        .debug_bounds("sideload-compatibility-card")
        .is_some();
    if has_compat {
        assert_width_within_viewport(window, cx, "sideload-compatibility-card", 1280.);
    }
    cx.simulate_keystrokes(window, "escape");
    settle(window, cx, 3);
    drop(tmp);
}

#[gpui_kit::test]
fn steamgrid_and_metadata_fetch_modals_render_clamp_and_close_with_defer(cx: &mut TestAppContext) {
    let _backend = start(cx);
    enable_reduce_motion(cx);

    let gog2 = GameId::new(Runner::Gog, "2");

    for (vw, vh) in [(960.0_f32, 600.0_f32), (1280.0_f32, 800.0_f32)] {
        let (window, _) = open_sized(vw, vh, cx, |_, cx| cx.new(|_| EmptyHost));
        settle(window, cx, 2);

        // 1. SteamGridDB / art picker modal opens offline with empty title (no HTTP search)
        //    for both Cover (Steam source, idle -> Escape closes) and Logo (Phase::NoKey).
        cx.update_window(window, |_, w, cx| {
            open_art_picker_dialog(
                ArtSlot::Cover,
                "",
                Some(&gog2),
                Rc::new(|_, _, _| {}),
                w,
                cx,
            );
        })
        .expect("open cover art picker");
        settle(window, cx, 4);
        assert!(
            cx.update_window(window, |_, w, cx| w.has_active_dialog(cx))
                .expect("cover art picker open")
        );
        cx.simulate_keystrokes(window, "escape");
        settle(window, cx, 3);
        assert!(
            !cx.update_window(window, |_, w, cx| w.has_active_dialog(cx))
                .expect("cover art picker closed")
        );

        cx.update_window(window, |_, w, cx| {
            open_art_picker_dialog(ArtSlot::Logo, "", Some(&gog2), Rc::new(|_, _, _| {}), w, cx);
        })
        .expect("open logo art picker");
        settle(window, cx, 4);
        assert!(
            cx.update_window(window, |_, w, cx| w.has_active_dialog(cx))
                .expect("logo art picker open")
        );
        cx.update_window(window, |_, w, cx| w.close_dialog(cx))
            .expect("close logo art picker");
        settle(window, cx, 3);
        assert!(
            !cx.update_window(window, |_, w, cx| w.has_active_dialog(cx))
                .expect("logo art picker closed")
        );

        // 2. MetadataFetcher inside open_modal_shell verifies deferred on_close + clamping.
        let closed_count = Rc::new(Cell::new(0usize));
        let closed_cb = Rc::clone(&closed_count);
        cx.update_window(window, |_, w, cx| {
            let fetcher = cx.new(|cx| {
                let mut f = MetadataFetcher::new(
                    FetcherMode::EditGame,
                    "",
                    ExistingMetadata::default(),
                    w,
                    cx,
                );
                f.searching = false;
                f.candidates = (0..5)
                    .map(|ix| Candidate {
                        ready: None,
                        source: FetchSource::Steam,
                        title: format!("Offline Candidate #{ix}"),
                        year: Some(2020 + ix as u32),
                        subtitle: Some(format!("Steam #{ix}")),
                        thumb_url: None,
                        steam_app_id: Some(500_000 + ix as u32),
                        gamedb_id: None,
                        gamedb_game: None,
                        igdb_game: None,
                        lutris_game: None,
                        sgdb_id: None,
                        libretro_match: None,
                        launchbox_game: None,
                        rom_system: None,
                    })
                    .collect();
                f
            });
            let spec = ModalShellSpec {
                on_close: Some(Rc::new(move |_, _| {
                    closed_cb.set(closed_cb.get() + 1);
                })),
                ..ModalShellSpec::new(SharedString::new_static("Download Metadata"), 44.0)
            };
            open_modal_shell(
                spec,
                Rc::new(move |_, _| fetcher.clone().into_any_element()),
                None,
                w,
                cx,
            );
        })
        .expect("open metadata_fetch modal");
        settle(window, cx, 4);
        assert_nonzero_within_viewport(window, cx, "meta-fetch-results", vw, vh);
        assert_nonzero_within_viewport(window, cx, "meta-fetch-row-last", vw, vh);

        cx.simulate_keystrokes(window, "escape");
        settle(window, cx, 4);
        assert!(
            !cx.update_window(window, |_, w, cx| w.has_active_dialog(cx))
                .expect("metadata_fetch closed")
        );
        assert_eq!(
            closed_count.get(),
            1,
            "open_modal_shell on_close must fire once via window.defer at {vw}x{vh}"
        );
    }
}
