use super::*;
use gpui_kit::{
    AppContext as _, Bounds, Context, IntoElement, Modifiers, Render, TestAppContext,
    VisualTestContext, WindowBounds, WindowOptions,
    component::{Root, Theme, ThemeMode, WindowExt as _},
    div, px, size,
};

struct Body;

impl Render for Body {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

#[gpui_kit::test]
fn legacy_review_fits_small_window_and_cancels_without_install(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    static PROFILE: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    let profile = PROFILE.get_or_init(|| tempfile::tempdir().unwrap());
    let _ = irori_core::Paths::init(irori_core::Paths::under(profile.path()));
    let theme = tmp.path().join("old.irori-theme.json");
    std::fs::write(
        &theme,
        r#"{"format":"irori-bigpicture-theme","version":1,"name":"São João","layout":"cinema"}"#,
    )
    .unwrap();
    let LocalReview::Pack(copy) = review_local_source(&theme).unwrap() else {
        panic!()
    };
    let dest = irori_core::Paths::get()
        .data
        .join("packs")
        .join(&copy.manifest().id);
    cx.update(|cx| {
        gpui_kit::init(cx);
        // Measure the final hit targets, independent of wall-clock entrance animation.
        cx.set_reduce_motion(true);
        crate::init(cx);
    });
    for (width, height) in [
        (960., 600.),
        (1280., 800.),
        (1920., 1080.),
        (2520., 1080.),
        (3840., 1080.),
    ] {
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            let (handle, _) = cx.update(|cx| {
                Theme::change(mode, None, cx);
                let options = WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                        None,
                        size(px(width), px(height)),
                        cx,
                    ))),
                    ..Default::default()
                };
                gpui_kit::open_window(options, cx, |w, cx| {
                    let body = cx.new(|_| Body);
                    cx.new(|cx| Root::new(body, w, cx))
                })
                .unwrap()
            });
            let mut vcx = VisualTestContext::from_window(handle, cx);
            vcx.update(|w, cx| {
                w.set_rem_size(px(22.));
                confirm(
                    Arc::clone(&copy),
                    Rc::new(|_, _, _| panic!("cancel reached install")),
                    w,
                    cx,
                );
            });
            vcx.run_until_parked();
            for _ in 0..2 {
                vcx.update(|w, cx| {
                    w.refresh();
                    let _ = w.draw(cx);
                });
            }
            for id in ["addons-local-pack-cancel", "addons-local-pack-confirm"] {
                let bounds = vcx.debug_bounds(id).unwrap();
                assert!(
                    bounds.top() >= px(0.) && bounds.bottom() <= px(height),
                    "{bounds:?}"
                );
                assert!(
                    bounds.left() >= px(0.) && bounds.right() <= px(width),
                    "{bounds:?}"
                );
            }
            let cancel = vcx.debug_bounds("addons-local-pack-cancel").unwrap();
            vcx.simulate_click(cancel.center(), Modifiers::default());
            vcx.run_until_parked();
            assert!(!vcx.update(|w, cx| w.has_active_dialog(cx)));
            assert!(!dest.exists());
        }
    }
}
