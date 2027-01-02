use std::path::Path;
use std::sync::Arc;

use gpui_kit::{AnyWindowHandle, AppContext as _, Entity, TestAppContext, VisualTestContext};
use irori_core::GameInfo;
use irori_ui::gamepad;

use super::super::tests::{open_with_backend, start_backend, wait_for};
use super::*;
use crate::layout::HomeLayout;

/// Two games whose wide art is a 920×430 and a 16:9 banner.
fn games(dir: &Path) -> Vec<Arc<GameInfo>> {
    [("banner", 920, 430), ("still", 1280, 720)]
        .into_iter()
        .map(|(name, width, height)| {
            let art = dir.join(format!("{name}.png"));
            image::RgbImage::new(width, height)
                .save(&art)
                .expect("write art");
            Arc::new(GameInfo {
                runner: Some(irori_core::Runner::Gog),
                app_name: name.into(),
                title: name.into(),
                is_installed: true,
                art_wide: Some(art.to_string_lossy().into_owned()),
                ..Default::default()
            })
        })
        .collect()
}

/// Drawn width over height of each cover whose id ends in `app`.
fn drawn_shape(
    handle: AnyWindowHandle,
    view: &Entity<BigPictureView>,
    app: &str,
    cx: &mut TestAppContext,
) -> f32 {
    let id = cx.read(|cx| {
        let v = view.read(cx);
        let game = v.home_games(0).iter().find(|g| g.app_name == app).cloned();
        let key = game.expect("game on the shelf").id().key();
        format!("bp-tile-{}-{key}", v.rows[0].kind.id())
    });
    cx.update_window(handle, |_, w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    })
    .expect("draw");
    let mut vcx = VisualTestContext::from_window(handle, cx);
    let id: &'static str = Box::leak(id.into_boxed_str());
    let bounds = vcx.debug_bounds(id).expect("cover drawn");
    f32::from(bounds.size.width) / f32::from(bounds.size.height)
}

#[gpui_kit::test]
fn cinema_draws_each_wide_cover_in_the_shape_of_its_art(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().expect("temp dir");
    let (handle, view) = open_with_backend(cx, start_backend());
    // Wait for BigPictureView::load_user_themes to finish before mutating `look`,
    // and set `cover_shape` so any later `look.resolve()` keeps Landscape covers
    // instead of resetting `theme.covers.shape` to Portrait (2:3).
    wait_for(cx, |cx| view.read(cx).look.loaded);
    let games = games(dir.path());
    view.update(cx, |v, cx| {
        v.look.layout = HomeLayout::Cinema;
        v.look.cover_shape = Some(CoverShape::Landscape);
        v.look.resolve();
        v.rows.truncate(1);
        v.rows[0].games = games.clone();
        cx.notify();
    });
    // Until the art is read, covers are 16:9.
    let still = 16.0 / 9.0;
    assert!((drawn_shape(handle, &view, "banner", cx) - still).abs() < 0.02);
    wait_for(cx, |cx| {
        (wide_ratio(&games[0], cx) - 430.0 / 920.0).abs() < 0.01
    });
    // Wait for the foreground LruImageCache notification to mark BigPictureView
    // dirty and redraw the cover at the probed art ratio instead of racing the
    // background aspect write against the foreground notify().
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut banner_shape = drawn_shape(handle, &view, "banner", cx);
    while (banner_shape - 920.0 / 430.0).abs() >= 0.02 && std::time::Instant::now() < deadline {
        cx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(10));
        banner_shape = drawn_shape(handle, &view, "banner", cx);
    }
    assert!(
        (banner_shape - 920.0 / 430.0).abs() < 0.02,
        "banner_shape={banner_shape}"
    );
    assert!((drawn_shape(handle, &view, "still", cx) - still).abs() < 0.02);

    // The narrower neighbour still takes the focus and leads.
    cx.dispatch_action(handle, gamepad::Right);
    assert!((drawn_shape(handle, &view, "still", cx) - still).abs() < 0.02);
}
