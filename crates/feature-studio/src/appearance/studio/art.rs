//! Share compressed artwork with the desktop, but give the Studio its own
//! decoded images and atlas IDs. Only the last open editor retires them.
use super::*;
use gpui_kit::{Asset, ImageCacheError, ImageSource};

#[derive(Default)]
pub(in crate::appearance) struct Samples {
    pub(super) diagrams: workbench::Diagrams,
    users: usize,
    gallery: bool,
    retirement: Option<gpui_kit::Task<()>>,
    loaded: Vec<Arc<Image>>,
}

impl gpui_kit::Global for Samples {}

pub(in super::super) fn open(cx: &mut App) {
    let samples = cx.default_global::<Samples>();
    if samples.users == 0 {
        samples.gallery = false;
    }
    samples.retirement = None;
    samples.users += 1;
}

// Only the widget gallery reuses the illustration set during repeated edits.
// Other surfaces keep the original immediate teardown of the editor atlas.
pub(in super::super) fn gallery(cx: &mut App) {
    if cx.has_global::<Samples>() {
        cx.global_mut::<Samples>().gallery = true;
    }
}

pub(in super::super) fn close(cx: &mut App) {
    if !cx.has_global::<Samples>() {
        return;
    }
    let samples = cx.global_mut::<Samples>();
    samples.users -= 1;
    if samples.users != 0 {
        return;
    }
    // Keep only the six immutable illustrations across a rapid reopen. The
    // document, previews from user files and generated diagrams never wait.
    samples.diagrams = Default::default();
    if samples.gallery
        && !samples.loaded.is_empty()
        && let Some(schedule) = studio_reclaim(cx)
    {
        // Sweep the editor immediately, even if a new session cancels the
        // separate eviction of sample textures.
        cx.defer(schedule);
        let timer = cx
            .background_executor()
            .timer(std::time::Duration::from_secs(6));
        let task = cx.spawn(async move |cx| {
            timer.await;
            cx.update(|cx| {
                if cx.try_global::<Samples>().is_some_and(|s| s.users == 0) {
                    retire(cx);
                }
            });
        });
        cx.global_mut::<Samples>().retirement = Some(task);
    } else {
        retire(cx);
    }
}
fn retire(cx: &mut App) {
    for source in cx.remove_global::<Samples>().loaded {
        // Only query keys actually loaded. Fetching an unused key starts a decode.
        if let Some(Ok(image)) = cx.fetch_asset::<Samples>(&source) {
            release_images(Some([image]), cx);
        }
        cx.remove_asset::<Samples>(&source);
    }
    if let Some(schedule) = studio_reclaim(cx) {
        cx.defer(schedule);
    }
}

impl Asset for Samples {
    type Source = Arc<Image>;
    type Output = Result<Arc<RenderImage>, ImageCacheError>;

    fn load(
        source: Self::Source,
        cx: &mut App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        cx.global_mut::<Samples>().loaded.push(source.clone());
        let renderer = cx.svg_renderer();
        async move { source.to_image_data(renderer).map_err(Into::into) }
    }
}

pub(in super::super) fn source(image: Arc<Image>) -> ImageSource {
    ImageSource::from(move |window: &mut Window, cx: &mut App| {
        if cx.has_global::<Samples>() {
            window.use_asset::<Samples>(&image, cx)
        } else {
            image.clone().use_render_image(window, cx).map(Ok)
        }
    })
}

#[cfg(test)]
mod tests {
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
}
