//! Non-generic metadata and store-link match dialog shared across IGDB,
//! Steam, HowLongToBeat, and VNDB match pickers.

use std::cell::Cell;
use std::rc::Rc;

use anyhow::Result;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::Confirm;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, Focusable as _,
    InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _, Render, SharedString,
    Styled as _, StyledImage as _, Subscription, Task, Window, div, rems,
};

use crate::BackendTask;
use crate::art::{LruImageCache, try_art_store};
use crate::style::max_h_scroll;

use super::cover::{art_img, physical_width};
use super::modal_shell::clamped_modal_width;

/// Cover cache capacity when thumbnail rows are enabled.
const THUMB_CACHE_SIZE: usize = 16;

/// One normalized search result rendered by [`open_match_dialog`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MatchCandidate {
    /// Stored identifier passed to `on_save` as `Some(id)`.
    pub id: String,
    pub label: SharedString,
    /// Optional secondary line (for example, alternative titles).
    pub subtitle: Option<SharedString>,
    /// Optional cover thumbnail URL (rendered when `show_thumbnails` is enabled).
    pub thumbnail_url: Option<String>,
    /// Show a leading check mark when this candidate matches the current link.
    pub selected: bool,
}

/// Caller-supplied localized labels so each feature crate retains its own i18n keys.
#[derive(Clone, Debug)]
pub struct MatchDialogLabels {
    pub title: SharedString,
    pub search_placeholder: SharedString,
    pub search_button: SharedString,
    pub searching: SharedString,
    pub no_results: SharedString,
    pub search_failed_title: SharedString,
    pub save_failed_title: Option<SharedString>,
    pub none_button: SharedString,
    pub automatic_button: SharedString,
}

/// Async search callback returning normalized candidates.
pub type MatchSearchFn = Rc<dyn Fn(String, &App) -> BackendTask<Result<Vec<MatchCandidate>>>>;
/// Async save callback receiving `Some(id)`, `Some(none_value)`, or `None` (automatic).
pub type MatchSaveFn = Rc<dyn Fn(Option<String>, &App) -> BackendTask<Result<()>>>;
/// Optional callback invoked after the dialog closes on a successful save.
pub type MatchAfterSaveFn = Rc<dyn Fn(&mut Window, &mut App)>;

/// Non-generic specification for [`open_match_dialog`].
pub struct MatchDialogSpec {
    pub id_prefix: &'static str,
    pub initial_query: String,
    pub width_rems: f32,
    /// Optional `(summary, explanation)` intro block shown above the search bar.
    pub intro: Option<(SharedString, SharedString)>,
    pub labels: MatchDialogLabels,
    /// Sentinel value passed as `Some(none_value)` when the user chooses "No match".
    pub none_value: String,
    /// Whether the game already has a manual override (shows the "Automatic" button).
    pub has_manual_override: bool,
    /// Render cover thumbnails alongside result rows inside a bounded scroll viewport.
    pub show_thumbnails: bool,
    pub on_search: MatchSearchFn,
    pub on_save: MatchSaveFn,
    pub on_saved: Option<MatchAfterSaveFn>,
}

/// Open a centered metadata/store match dialog driven by `spec`.
pub fn open_match_dialog(spec: MatchDialogSpec, window: &mut Window, cx: &mut App) {
    let heading = spec.labels.title.clone();
    let width = clamped_modal_width(spec.width_rems, window);
    let dialog = cx.new(|cx| MatchDialog::new(spec, window, cx));
    let focus = Cell::new(true);
    crate::components::open_dialog(window, cx, move |d, window, cx| {
        if focus.replace(false) {
            dialog.update(cx, |m, cx| m.focus(window, cx));
        }
        d.title(heading.clone())
            .width(width)
            .on_ok(|_, _, _| false)
            .child(dialog.clone())
    });
}

struct MatchDialog {
    spec: MatchDialogSpec,
    search: Entity<InputState>,
    searching: bool,
    results: Option<Vec<MatchCandidate>>,
    image_cache: Option<Entity<LruImageCache>>,
    search_task: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl MatchDialog {
    fn new(spec: MatchDialogSpec, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = spec.labels.search_placeholder.clone();
        let initial_query = spec.initial_query.clone();
        let search = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(placeholder)
                .default_value(initial_query)
        });
        let mut subscriptions =
            vec![
                cx.subscribe_in(&search, window, |this, _, e: &InputEvent, window, cx| {
                    if matches!(e, InputEvent::PressEnter { .. }) {
                        this.run_search(window, cx);
                    }
                }),
            ];
        let image_cache = if spec.show_thumbnails {
            if let Some(art) = try_art_store(cx) {
                subscriptions.push(cx.observe(&art, |_, _, cx| cx.notify()));
            }
            Some(LruImageCache::new(THUMB_CACHE_SIZE, cx))
        } else {
            None
        };
        let mut this = Self {
            spec,
            search,
            searching: false,
            results: None,
            image_cache,
            search_task: None,
            _subscriptions: subscriptions,
        };
        this.run_search(window, cx);
        this
    }

    fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.focus_handle(cx).focus(window, cx);
    }

    fn run_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.search.read(cx).value().to_string();
        if text.trim().is_empty() {
            return;
        }
        self.searching = true;
        cx.notify();
        let task = (self.spec.on_search)(text, cx);
        let failed_title = self.spec.labels.search_failed_title.clone();
        self.search_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.searching = false;
                match result {
                    Ok(found) => this.results = Some(found),
                    Err(e) => window.push_notification(
                        Notification::error(format!("{e:#}")).title(failed_title),
                        cx,
                    ),
                }
                cx.notify();
            });
        }));
    }

    fn choose(&mut self, choice: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let task = (self.spec.on_save)(choice, cx);
        let on_saved = self.spec.on_saved.clone();
        let failed_title = self.spec.labels.save_failed_title.clone();
        cx.spawn_in(window, async move |_, cx| {
            let result = task.await;
            let _ = cx.update(|window, cx| {
                window.close_dialog(cx);
                match result {
                    Ok(()) => {
                        if let Some(cb) = on_saved {
                            cb(window, cx);
                        }
                    }
                    Err(e) => {
                        if let Some(title) = failed_title {
                            window.push_notification(
                                Notification::error(format!("{e:#}")).title(title),
                                cx,
                            );
                        }
                    }
                }
            });
        })
        .detach();
    }

    fn render_thumbnail_row(
        &self,
        ix: usize,
        item: &MatchCandidate,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let width = rems(2.5);
        let thumb = item
            .thumbnail_url
            .as_deref()
            .and_then(|url| art_img(url, physical_width(width, window), false, cx));
        let theme = cx.theme();
        let (radius, muted_bg, muted) = (theme.radius, theme.muted, theme.muted_foreground);
        let frame = div()
            .flex_shrink_0()
            .w(width)
            .h(rems(3.5))
            .overflow_hidden()
            .rounded(radius)
            .bg(muted_bg)
            .map(|el| match thumb {
                Some(img) => el.child(img.size_full().object_fit(ObjectFit::Cover)),
                None => el.child(
                    v_flex()
                        .size_full()
                        .items_center()
                        .justify_center()
                        .text_color(muted)
                        .child(Icon::new(IconName::Image).small()),
                ),
            });
        let choice_id = item.id.clone();
        let btn_id = ElementId::Name(format!("{}-result-{ix}", self.spec.id_prefix).into());
        Button::new(btn_id)
            .ghost()
            .small()
            .w_full()
            .h_auto()
            .p_1()
            .justify_start()
            .accessibility_label(item.label.clone())
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .gap_2()
                    .items_center()
                    .child(frame)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .items_start()
                            .child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .truncate()
                                    .child(item.label.clone()),
                            )
                            .when_some(item.subtitle.clone(), |col, sub| {
                                col.child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .truncate()
                                        .text_xs()
                                        .text_color(muted)
                                        .child(sub),
                                )
                            }),
                    ),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.choose(Some(choice_id.clone()), window, cx)
            }))
            .into_any_element()
    }

    fn render_results(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let items = self.results.as_deref().unwrap_or(&[]);
        if self.searching && items.is_empty() {
            return div()
                .text_sm()
                .text_color(muted)
                .child(self.spec.labels.searching.clone())
                .into_any_element();
        }
        if self.results.is_some() && items.is_empty() {
            return div()
                .text_sm()
                .text_color(muted)
                .child(self.spec.labels.no_results.clone())
                .into_any_element();
        }
        if items.is_empty() {
            return div().into_any_element();
        }

        if self.spec.show_thumbnails {
            let rows: Vec<AnyElement> = items
                .iter()
                .enumerate()
                .map(|(ix, item)| self.render_thumbnail_row(ix, item, window, cx))
                .collect();
            let scroll_id = ElementId::Name(format!("{}-results", self.spec.id_prefix).into());
            let list = max_h_scroll(
                scroll_id,
                rems(24.),
                v_flex().w_full().gap_0p5().children(rows),
            );
            return match &self.image_cache {
                Some(cache) => div()
                    .image_cache(cache.clone())
                    .child(list)
                    .into_any_element(),
                None => list.into_any_element(),
            };
        }

        let prefix = self.spec.id_prefix;
        let rows: Vec<AnyElement> = items
            .iter()
            .enumerate()
            .map(|(ix, item)| {
                let choice_id = item.id.clone();
                let btn_id = ElementId::Name(format!("{prefix}-result-{ix}").into());
                Button::new(btn_id)
                    .ghost()
                    .small()
                    .w_full()
                    .justify_start()
                    .when(item.selected, |b| b.icon(IconName::Check))
                    .label(item.label.clone())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.choose(Some(choice_id.clone()), window, cx)
                    }))
                    .into_any_element()
            })
            .collect();
        let list = v_flex().w_full().gap_0p5().children(rows);
        if items.len() > 8 {
            let scroll_id = ElementId::Name(format!("{prefix}-results").into());
            max_h_scroll(scroll_id, rems(20.), list).into_any_element()
        } else {
            list.into_any_element()
        }
    }
}

impl Render for MatchDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let prefix = self.spec.id_prefix;
        let search_id = ElementId::Name(format!("{prefix}-search").into());
        let none_id = ElementId::Name(format!("{prefix}-none").into());
        let auto_id = ElementId::Name(format!("{prefix}-automatic").into());
        let none_value = self.spec.none_value.clone();

        v_flex()
            .gap_3()
            // Keep Dialog's default `Confirm` (`enter`) from closing the match dialog.
            .on_action(cx.listener(|_, _: &Confirm, _, _| {}))
            .when_some(self.spec.intro.clone(), |col, (headline, explain)| {
                col.child(
                    v_flex()
                        .gap_1()
                        .text_sm()
                        .child(div().child(headline))
                        .child(div().text_xs().text_color(muted).child(explain)),
                )
            })
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&self.search).small()),
                    )
                    .child(
                        Button::new(search_id)
                            .outline()
                            .small()
                            .icon(IconName::Search)
                            .label(self.spec.labels.search_button.clone())
                            .loading(self.searching)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.run_search(window, cx)),
                            ),
                    ),
            )
            .child(self.render_results(window, cx))
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        Button::new(none_id)
                            .ghost()
                            .small()
                            .icon(IconName::EyeOff)
                            .label(self.spec.labels.none_button.clone())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.choose(Some(none_value.clone()), window, cx)
                            })),
                    )
                    .when(self.spec.has_manual_override, |row| {
                        row.child(
                            Button::new(auto_id)
                                .ghost()
                                .small()
                                .icon(IconName::Undo2)
                                .label(self.spec.labels.automatic_button.clone())
                                .on_click(
                                    cx.listener(|this, _, window, cx| {
                                        this.choose(None, window, cx)
                                    }),
                                ),
                        )
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use gpui_kit::{
        AppContext as _, Bounds, TestAppContext, WindowBounds, WindowOptions, px, size,
    };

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
            gpui_kit::open_window(options, cx, |_, cx| cx.new(|_| BlankView))
                .expect("open test window")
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

    #[gpui_kit::test]
    fn match_dialog_enter_in_search_keeps_dialog_open_and_submits_query(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.set_reduce_motion(true);
        });
        let queries = Arc::new(parking_lot::Mutex::new(Vec::<String>::new()));
        let queries_cb = Arc::clone(&queries);

        let options = cx.update(|cx| WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(800.), px(600.)),
                cx,
            ))),
            ..Default::default()
        });
        let (handle, _) = cx.update(|cx| {
            gpui_kit::open_window(options, cx, |_, cx| cx.new(|_| BlankView))
                .expect("open test window")
        });

        let draw = |cx: &mut TestAppContext| {
            cx.update_window(handle, |_, window, cx| {
                window.refresh();
                let _ = window.draw(cx);
            })
            .expect("draw window");
            cx.run_until_parked();
        };
        let has_dialog = |cx: &mut TestAppContext| {
            cx.update_window(handle, |_, window, cx| window.has_active_dialog(cx))
                .expect("check active dialog")
        };

        cx.update_window(handle, |_, window, cx| {
            let spec = MatchDialogSpec {
                id_prefix: "test-hltb",
                initial_query: "Hollow Knight".into(),
                width_rems: 32.0,
                intro: None,
                labels: MatchDialogLabels {
                    title: SharedString::new_static("Change HowLongToBeat match"),
                    search_placeholder: SharedString::new_static("Game name"),
                    search_button: SharedString::new_static("Search"),
                    searching: SharedString::new_static("Searching"),
                    no_results: SharedString::new_static("None"),
                    search_failed_title: SharedString::new_static("Failed"),
                    save_failed_title: None,
                    none_button: SharedString::new_static("Not listed"),
                    automatic_button: SharedString::new_static("Automatic"),
                },
                none_value: "none".into(),
                has_manual_override: false,
                show_thumbnails: false,
                on_search: Rc::new(move |query, _| {
                    queries_cb.lock().push(query.clone());
                    BackendTask::ready(Ok(vec![MatchCandidate {
                        id: "42".into(),
                        label: SharedString::from(format!("{query} (2025)")),
                        subtitle: None,
                        thumbnail_url: None,
                        selected: false,
                    }]))
                }),
                on_save: Rc::new(|_, _| BackendTask::ready(Ok(()))),
                on_saved: None,
            };
            open_match_dialog(spec, window, cx);
        })
        .expect("open match dialog");
        draw(cx);
        draw(cx);

        assert!(has_dialog(cx), "match dialog should be open");
        assert_eq!(queries.lock().as_slice(), &["Hollow Knight".to_string()]);

        let select_all = if cfg!(target_os = "macos") {
            "cmd-a"
        } else {
            "ctrl-a"
        };
        cx.simulate_keystrokes(handle, select_all);
        cx.simulate_input(handle, "Silksong");
        draw(cx);
        cx.simulate_keystrokes(handle, "enter");
        draw(cx);
        draw(cx);

        assert!(
            has_dialog(cx),
            "pressing Enter in the search box must not close the match dialog"
        );
        assert_eq!(
            queries.lock().as_slice(),
            &["Hollow Knight".to_string(), "Silksong".to_string()]
        );

        cx.simulate_keystrokes(handle, "escape");
        draw(cx);
        assert!(
            !has_dialog(cx),
            "Escape should still close the match dialog"
        );
    }
}
