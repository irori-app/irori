use super::*;
use gpui_kit::{TestAppContext, img, px};

struct Pair(Arc<Image>);
impl Render for Pair {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .child(img(source(self.0.clone())).size(px(50.)))
            .child(img(self.0.clone()).size(px(50.)))
    }
}

#[gpui_kit::test]
fn last_editor_evicts_only_private_samples(cx: &mut TestAppContext) {
    let art = preview::sample(1).image(true);
    cx.update(|cx| {
        cx.set_global(crate::host::hooks::Hooks {
            studio_reclaim: Some(|_| {}),
            ..Default::default()
        });
        open(cx);
        open(cx);
    });
    let (_view, v) = cx.add_window_view(|_, _| Pair(art.clone()));
    for _ in 0..2 {
        v.run_until_parked();
        v.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
    }
    let (editor, desktop) = v.update(|w, cx| {
        let editor = cx.fetch_asset::<Samples>(&art).unwrap().unwrap();
        let desktop = art.clone().get_render_image(w, cx).unwrap();
        assert!(!Arc::ptr_eq(&editor, &desktop));
        assert!(w.has_image_atlas_entry(&editor));
        assert!(w.has_image_atlas_entry(&desktop));
        assert_eq!(cx.global::<Samples>().loaded.len(), 1);
        close(cx);
        assert!(cx.has_asset::<Samples>(&art));
        close(cx);
        (editor, desktop)
    });
    v.update(|w, cx| {
        assert!(!cx.has_global::<Samples>());
        assert!(!cx.has_asset::<Samples>(&art));
        assert!(!w.has_image_atlas_entry(&editor));
        assert!(art.is_asset_cached(cx));
        assert!(w.has_image_atlas_entry(&desktop));
    });
}

#[gpui_kit::test]
fn pending_load_cannot_repopulate_a_closed_session(cx: &mut TestAppContext) {
    let art = preview::sample(0).image(false);
    cx.update(|cx| {
        open(cx);
        let _ = cx.fetch_asset::<Samples>(&art);
        close(cx);
        open(cx);
    });
    cx.run_until_parked();
    cx.update(|cx| {
        assert!(!cx.has_asset::<Samples>(&art));
        assert!(cx.global::<Samples>().loaded.is_empty());
        close(cx);
    });
}

#[gpui_kit::test]
fn reopen_cancels_expiration_then_last_close_releases_the_sample(cx: &mut TestAppContext) {
    let art = preview::sample(1).image(true);
    cx.update(|cx| {
        cx.set_global(crate::host::hooks::Hooks {
            studio_reclaim: Some(|_| {}),
            ..Default::default()
        });
        open(cx);
        gallery(cx);
        let _ = cx.fetch_asset::<Samples>(&art);
    });
    cx.run_until_parked();
    cx.update(close);
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.update(open);
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(7));
    cx.run_until_parked();
    cx.update(|cx| {
        assert!(cx.has_asset::<Samples>(&art));
        gallery(cx);
        close(cx);
    });
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(7));
    cx.run_until_parked();
    cx.update(|cx| {
        assert!(!cx.has_asset::<Samples>(&art));
        assert!(!cx.has_global::<Samples>());
    });
}
