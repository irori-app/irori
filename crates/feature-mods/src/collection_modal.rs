//! Shared Nexus Mods Collections modal (Browse, Preview, and live Run) plus a
//! compact active-run progress pill so both Game Page and `Stores > Mods` share
//! one canonical implementation.
//!
//! Closing the modal while a collection is running never cancels the install:
//! the run stays owned by `irori_services`, surfaces as a clickable progress
//! pill, and only the explicit Cancel button stops it.

mod browse;
mod preview;
mod run;

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Sizable as _, VirtualListScrollHandle, WindowExt as _};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Pixels,
    Render, SharedString, Size, Styled as _, Subscription, Task, Window, div, px, rems, size,
};
use irori_core::GameId;
use irori_core::process::CancellationToken;
use irori_services_mods::InstalledCollectionSummary;
use irori_services_mods::{
    CollectionOrigin, CollectionPage, CollectionPreview, CollectionRun, CollectionSort,
    ModsServiceExt as _, StoreNexusUser, parse_collection_url,
};

use crate::mod_store::nexus_connect::{self, NexusConnected};
use irori_ui::backend;
use irori_ui::components::{CAPSULE_RADIUS, ModalShellSpec, PillTone, open_modal_shell};
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;

/// Where [`open_collection_modal`] should begin.
#[derive(Debug, Clone)]
pub enum CollectionModalStart {
    /// Open at the search + paste-link browser (Game Page entry point).
    Browse,
    /// Open directly on a collection's preview (`Stores > Mods` card, Import link, or `nxm://`).
    Preview { slug: String, revision: Option<u32> },
    /// Reattach to the currently active/finished run for this game.
    ActiveRun,
}

/// Open the shared Nexus Mods Collections modal for `game`.
pub fn open_collection_modal(
    game: GameId,
    start: CollectionModalStart,
    adult: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let dialog = cx.new(|cx| CollectionModal::new(game, start, adult, window, cx));
    let mut spec = ModalShellSpec::new(t("ui.collections.title"), 46.0);
    spec.icon = Some((IconName::Package, PillTone::Info));
    open_modal_shell(
        spec,
        Rc::new(move |_, _| dialog.clone().into_any_element()),
        None,
        window,
        cx,
    );
}

/// Render a compact clickable pill whenever `game` has an active or recently
/// finished Nexus Collection run so the user can reopen the modal in 1 click.
pub fn render_active_collection_pill(
    id_prefix: &'static str,
    game: &GameId,
    adult: bool,
    cx: &App,
) -> Option<AnyElement> {
    let run = backend(cx).active_collection_run(game)?;
    let (done, total) = run.progress();
    let finished = run.is_finished();
    let label = if finished {
        t_args(
            "ui.collections.pill_done",
            &[("name", run.collection_name.as_str())],
        )
    } else {
        t_args(
            "ui.collections.pill_running",
            &[
                ("name", run.collection_name.as_str()),
                ("done", &done.to_string()),
                ("total", &total.to_string()),
            ],
        )
    };
    let game_id = game.clone();
    Some(
        Button::new((id_prefix, 1usize))
            .xsmall()
            .outline()
            .rounded(CAPSULE_RADIUS)
            .icon(if finished {
                IconName::Check
            } else {
                IconName::Package
            })
            .label(label)
            .on_click(move |_, window, cx| {
                open_collection_modal(
                    game_id.clone(),
                    CollectionModalStart::ActiveRun,
                    adult,
                    window,
                    cx,
                );
            })
            .into_any_element(),
    )
}

/// A complete install made before Irori noted them is noted now, so it can
/// be marked and removed.
fn adopt_earlier_install(game: GameId, preview: &CollectionPreview, cx: &App) {
    let summary = &preview.revision.summary;
    let (slug, name) = (summary.slug.clone(), summary.name.clone());
    let revision = preview.revision.number;
    let (mut required, mut file_ids) = (Vec::new(), Vec::new());
    for m in &preview.plan.mods {
        if let CollectionOrigin::Nexus { file_id, .. } = &m.origin {
            file_ids.push(*file_id);
            if !m.optional {
                required.push(*file_id);
            }
        }
    }
    let b = backend(cx);
    irori_ui::run(cx, async move {
        b.adopt_collection(&game, slug, name, required, file_ids, revision)
            .await;
        anyhow::Ok(())
    })
    .detach();
}

pub(super) enum LoadState<T> {
    Idle,
    Loading,
    Ready(T),
    Failed(String),
}

impl<T> LoadState<T> {
    pub(super) fn is_loading(&self) -> bool {
        matches!(self, Self::Loading)
    }

    pub(super) fn from_result(r: anyhow::Result<T>) -> Self {
        match r {
            Ok(v) => Self::Ready(v),
            Err(e) => Self::Failed(format!("{e:#}")),
        }
    }
}

pub(super) enum Stage {
    Connect {
        slug: String,
        revision: Option<u32>,
        allow_back: bool,
        input: Entity<InputState>,
    },
    Browse,
    Preview {
        load: LoadState<Arc<CollectionPreview>>,
        cancel: CancellationToken,
        optional: HashSet<usize>,
        dedicated_profile: bool,
        allow_back: bool,
    },
    Run {
        run: Arc<CollectionRun>,
    },
}

pub(super) struct CollectionModal {
    pub(super) game: GameId,
    pub(super) adult: bool,
    pub(super) user: LoadState<Option<StoreNexusUser>>,
    pub(super) link: Entity<InputState>,
    pub(super) query: Entity<InputState>,
    pub(super) sort: CollectionSort,
    pub(super) results: LoadState<(CollectionPage, u32)>,
    /// The game's installed collections, by slug, to mark their tiles.
    pub(super) installed: HashMap<String, InstalledCollectionSummary>,
    pub(super) stage: Stage,
    pub(super) sizes: Rc<Vec<Size<Pixels>>>,
    pub(super) sized_for: (usize, u32),
    pub(super) run_scroll: VirtualListScrollHandle,
    pub(super) followed: Option<usize>,
    pub(super) handler_set: bool,
    _subscriptions: Vec<Subscription>,
    pub(super) _watcher: Option<Task<()>>,
    pub(super) _dl_ticker: Option<Task<()>>,
}

impl CollectionModal {
    fn new(
        game: GameId,
        start: CollectionModalStart,
        adult: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut input = |ph: SharedString| cx.new(|cx| InputState::new(window, cx).placeholder(ph));
        let link = input("https://www.nexusmods.com/games/…/collections/…".into());
        let query = input(t("ui.collections.search_placeholder"));
        let on_enter = |input: &Entity<InputState>,
                        window: &mut Window,
                        cx: &mut Context<Self>,
                        f: fn(&mut Self, &mut Window, &mut Context<Self>)| {
            cx.subscribe_in(input, window, move |this, _, e, w, cx| {
                if matches!(e, InputEvent::PressEnter { .. }) {
                    f(this, w, cx);
                }
            })
        };
        let subscriptions = vec![
            cx.observe_global_in::<NexusConnected>(window, |this, w, cx| {
                this.user = LoadState::Ready(Some(cx.global::<NexusConnected>().0.clone()));
                if let Stage::Connect {
                    slug,
                    revision,
                    allow_back,
                    ..
                } = &this.stage
                {
                    this.view(slug.clone(), *revision, *allow_back, w, cx);
                }
                cx.notify();
            }),
            on_enter(&link, window, cx, Self::open_link),
            on_enter(&query, window, cx, |t, w, cx| t.search(0, w, cx)),
        ];
        let b = backend(cx);
        let user_task = irori_ui::run(cx, async move { anyhow::Ok(b.nexus_user().await) });
        cx.spawn_in(window, async move |this, cx| {
            let user = user_task.await.ok().flatten();
            let _ok = this.update(cx, |this, cx| {
                if this.user.is_loading() {
                    this.user = LoadState::Ready(user);
                }
                cx.notify();
            });
        })
        .detach();

        let existing_run = backend(cx).active_collection_run(&game);
        let mut this = Self {
            game,
            adult,
            user: LoadState::Loading,
            link,
            query,
            sort: CollectionSort::Downloads,
            results: LoadState::Idle,
            installed: HashMap::new(),
            stage: Stage::Browse,
            sizes: Rc::new(Vec::new()),
            sized_for: (usize::MAX, 0),
            run_scroll: VirtualListScrollHandle::new(),
            followed: None,
            handler_set: false,
            _subscriptions: subscriptions,
            _watcher: None,
            _dl_ticker: None,
        };
        match start {
            CollectionModalStart::ActiveRun => {
                if let Some(run) = existing_run {
                    this.attach_run(run, window, cx);
                } else {
                    this.search(0, window, cx);
                }
            }
            CollectionModalStart::Preview { slug, revision } => {
                this.view(slug, revision, false, window, cx);
            }
            CollectionModalStart::Browse => {
                if let Some(run) = existing_run.filter(|r| !r.is_finished()) {
                    this.attach_run(run, window, cx);
                } else {
                    this.search(0, window, cx);
                }
            }
        }
        this
    }

    pub(super) fn search(&mut self, offset: u32, window: &mut Window, cx: &mut Context<Self>) {
        self.results = LoadState::Loading;
        cx.notify();
        self.load_installed(window, cx);
        let query = self.query.read(cx).value().to_string();
        let (b, game, sort, adult) = (backend(cx), self.game.clone(), self.sort, self.adult);
        let task = irori_ui::run(cx, async move {
            b.search_collections(&game, &query, sort, adult, offset)
                .await
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ok = this.update(cx, |this, cx| {
                this.results = LoadState::from_result(result.map(|page| (page, offset)));
                cx.notify();
            });
        })
        .detach();
    }

    fn load_installed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (b, game) = (backend(cx), self.game.clone());
        let task = irori_ui::run(cx, async move { b.installed_collections(&game).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ok = this.update(cx, |this, cx| {
                match result {
                    Ok(found) => {
                        let by_slug = found.into_iter().map(|c| (c.slug.clone(), c));
                        this.installed = by_slug.collect();
                    }
                    Err(e) => tracing::warn!("reading the installed collections: {e:#}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn open_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.link.read(cx).value().to_string();
        match parse_collection_url(&text) {
            Some(col) => self.view(col.slug, col.revision, true, window, cx),
            None => {
                window.push_notification(Notification::error(t("ui.collections.bad_link")), cx);
            }
        }
    }

    pub(super) fn view(
        &mut self,
        slug: String,
        revision: Option<u32>,
        allow_back: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Stage::Preview { cancel, .. } = &self.stage {
            cancel.cancel();
        }
        let cancel = CancellationToken::new();
        self.stage = Stage::Preview {
            load: LoadState::Loading,
            cancel: cancel.clone(),
            optional: HashSet::new(),
            dedicated_profile: false,
            allow_back,
        };
        cx.notify();
        let (b, game) = (backend(cx), self.game.clone());
        let current = cancel.clone();
        let target = slug.clone();
        let task = irori_ui::run(cx, async move {
            if b.nexus_user().await.is_none() {
                return Ok(None);
            }
            b.collection_preview(&game, &target, revision, cancel)
                .await
                .map(Some)
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ok = this.update_in(cx, |this, w, cx| {
                if current.is_cancelled() {
                    return;
                }
                let result = match result {
                    Ok(Some(preview)) => Ok(preview),
                    Ok(None) => {
                        this.stage = Stage::Connect {
                            slug,
                            revision,
                            allow_back,
                            input: nexus_connect::key_field(w, cx),
                        };
                        cx.notify();
                        return;
                    }
                    Err(error) => Err(error),
                };
                if let Stage::Preview {
                    load,
                    dedicated_profile,
                    ..
                } = &mut this.stage
                {
                    if let Ok(ref preview) = result {
                        *dedicated_profile = preview.has_existing_mods;
                        adopt_earlier_install(this.game.clone(), preview, cx);
                    }
                    *load = LoadState::from_result(result.map(Arc::new));
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn back(&mut self, cx: &mut Context<Self>) {
        if let Stage::Preview { cancel, .. } = &self.stage {
            cancel.cancel();
        }
        self.stage = Stage::Browse;
        cx.notify();
    }

    pub(super) fn size_rows(&mut self, count: usize, rems_h: f32, window: &Window) {
        let key = (count, rems_h.to_bits());
        if self.sized_for != key {
            let h = window.rem_size() * rems_h;
            self.sizes = Rc::new(vec![size(px(0.), h); count]);
            self.sized_for = key;
        }
    }
}

impl Drop for CollectionModal {
    /// Cancel only an in-flight preview archive download; active install runs
    /// stay alive in the backend registry so the user can reopen from the pill.
    fn drop(&mut self) {
        if let Stage::Preview { cancel, .. } = &self.stage {
            cancel.cancel();
        }
    }
}

impl Render for CollectionModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match &self.stage {
            Stage::Browse => self.render_browse(cx),
            Stage::Connect {
                input, allow_back, ..
            } => gpui_kit::component::v_flex()
                .w_full()
                .gap_3()
                .children(allow_back.then(|| {
                    btn_ghost("coll-back", t("ui.collections.back"))
                        .on_click(cx.listener(|this, _, _, cx| this.back(cx)))
                }))
                .child(div().text_sm().child(t("ui.collections.connect_hint")))
                .child(nexus_connect::connection_form(input, true, window, cx))
                .into_any_element(),
            Stage::Preview { .. } => self.render_preview(window, cx),
            Stage::Run { .. } => self.render_run(window, cx),
        }
    }
}

pub(super) fn muted_sm(text: SharedString, cx: &App) -> gpui_kit::Div {
    div()
        .text_sm()
        .text_color(UiColors::of(cx).muted)
        .child(text)
}

pub(super) fn muted_xs(text: impl Into<SharedString>, cx: &App) -> gpui_kit::Div {
    div()
        .text_xs()
        .text_color(UiColors::of(cx).muted)
        .child(text.into())
}

pub(super) fn btn_ghost(id: impl Into<gpui_kit::ElementId>, label: SharedString) -> Button {
    Button::new(id)
        .ghost()
        .small()
        .rounded(CAPSULE_RADIUS)
        .label(label)
}

pub(super) fn btn_outline(id: impl Into<gpui_kit::ElementId>, label: SharedString) -> Button {
    Button::new(id)
        .outline()
        .small()
        .rounded(CAPSULE_RADIUS)
        .label(label)
}

pub(super) fn btn_primary(id: impl Into<gpui_kit::ElementId>, label: SharedString) -> Button {
    Button::new(id)
        .primary()
        .small()
        .rounded(CAPSULE_RADIUS)
        .label(label)
}

pub(super) fn row_height_rems(rems_val: f32) -> gpui_kit::Rems {
    rems(rems_val)
}

#[cfg(test)]
mod tests;
