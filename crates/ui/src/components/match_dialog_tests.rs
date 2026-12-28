use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use gpui_kit::{AppContext as _, Bounds, TestAppContext, WindowBounds, WindowOptions, px, size};

use super::*;

struct BlankView;

impl Render for BlankView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

#[gpui_kit::test]
fn match_dialog_runs_initial_search_and_populates_candidates(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let searches = Arc::new(AtomicUsize::new(0));
    let searches_cb = Arc::clone(&searches);
    let saved = Arc::new(AtomicUsize::new(0));
    let saved_cb = Arc::clone(&saved);

    let options = cx.update(|cx| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(800.), px(600.)),
            cx,
        ))),
        ..Default::default()
    });
    let (handle, _) = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |_, cx| cx.new(|_| BlankView)).expect("open test window")
    });

    let entity = cx
        .update_window(handle, |_, window, cx| {
            let spec = MatchDialogSpec {
                id_prefix: "test-match",
                initial_query: "Hollow Knight".into(),
                width_rems: 32.0,
                intro: None,
                labels: MatchDialogLabels {
                    title: SharedString::new_static("Match"),
                    search_placeholder: SharedString::new_static("Search"),
                    search_button: SharedString::new_static("Search"),
                    searching: SharedString::new_static("Searching"),
                    no_results: SharedString::new_static("None"),
                    search_failed_title: SharedString::new_static("Failed"),
                    save_failed_title: None,
                    none_button: SharedString::new_static("Not listed"),
                    automatic_button: SharedString::new_static("Auto"),
                },
                none_value: "none".into(),
                has_manual_override: true,
                show_thumbnails: false,
                on_search: Rc::new(move |query, _| {
                    searches_cb.fetch_add(1, Ordering::SeqCst);
                    BackendTask::ready(Ok(vec![MatchCandidate {
                        id: "42".into(),
                        label: SharedString::from(format!("{query} (2017)")),
                        subtitle: None,
                        thumbnail_url: None,
                        selected: true,
                    }]))
                }),
                on_save: Rc::new(move |_, _| {
                    saved_cb.fetch_add(1, Ordering::SeqCst);
                    BackendTask::ready(Ok(()))
                }),
                on_saved: None,
            };
            cx.new(|cx| MatchDialog::new(spec, window, cx))
        })
        .expect("create match dialog");
    cx.run_until_parked();

    assert_eq!(searches.load(Ordering::SeqCst), 1);
    let count = cx.read_entity(&entity, |d, _| d.results.as_ref().map_or(0, Vec::len));
    assert_eq!(count, 1);

    cx.update_window(handle, |_, window, cx| {
        entity.update(cx, |d, cx| d.choose(Some("42".into()), window, cx));
    })
    .expect("choose candidate");
    cx.run_until_parked();

    assert_eq!(saved.load(Ordering::SeqCst), 1);
}
