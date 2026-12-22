//! Nexus Mods collections: find one (by search or link), see what it holds,
//! pick its optional mods and install it. Free accounts get a checklist for
//! the files that need a click on the Nexus Mods site.

mod browse;
mod preview;
mod run;

use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::VirtualListScrollHandle;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    App, AppContext as _, Context, Entity, IntoElement, Pixels, Render, Size, Subscription, Task,
    Window,
};
use irori_core::GameId;
use irori_mods::nexus::NexusUser;
use irori_mods::nexus::collections::{CollectionPage, CollectionSort, parse_collection_url};
use irori_services::{CollectionPreview, CollectionReport, CollectionRun};
use irori_ui::backend;
use irori_ui::components::{ModalShellSpec, open_modal_shell};
use irori_ui::i18n::t;

use super::{spawn_progress_ticker, spawn_update};
use crate::load::Load;
use crate::ops::notify_error;

/// Open the collections dialog of `game`.
pub(super) fn open_collections_dialog(game: GameId, window: &mut Window, cx: &mut App) {
    let dialog = cx.new(|cx| CollectionsDialog::new(game, window, cx));
    open_modal_shell(
        ModalShellSpec::new(t("game.mods.coll_title"), 44.0),
        Rc::new(move |_, _| dialog.clone().into_any_element()),
        None,
        window,
        cx,
    );
}

/// What the dialog shows.
enum Stage {
    Browse,
    Preview {
        load: Load<Arc<CollectionPreview>>,
        /// Optional mods the user wants, by their place in the manifest.
        optional: HashSet<usize>,
    },
    Run(RunStage),
}

struct RunStage {
    run: Arc<CollectionRun>,
    /// Set when the run is over.
    report: Option<Result<CollectionReport, String>>,
}

struct CollectionsDialog {
    game: GameId,
    user: Load<Option<NexusUser>>,
    link: Entity<InputState>,
    query: Entity<InputState>,
    sort: CollectionSort,
    results: Load<(CollectionPage, u32)>,
    stage: Stage,
    /// Row sizes of the long list on show, and for how many rows.
    sizes: Rc<Vec<Size<Pixels>>>,
    sized_for: usize,
    /// The running install's list, and the mod it last scrolled to.
    run_scroll: VirtualListScrollHandle,
    followed: Option<usize>,
    handler_set: bool,
    _subscriptions: Vec<Subscription>,
    _ticker: Option<Task<()>>,
}

impl CollectionsDialog {
    fn new(game: GameId, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut input = |ph| cx.new(|cx| InputState::new(window, cx).placeholder(ph));
        let link = input("https://www.nexusmods.com/…/collections/…".into());
        let query = input(t("game.mods.coll_search_placeholder"));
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
            on_enter(&link, window, cx, Self::open_link),
            on_enter(&query, window, cx, |t, w, cx| t.search(0, w, cx)),
        ];
        let b = backend(cx);
        let user_task = irori_ui::state::run_infallible(cx, async move { b.nexus_user().await });
        cx.spawn_in(window, async move |this, cx| {
            let user = user_task.await.flatten();
            this.update(cx, |this, cx| {
                this.user = Load::Ready(user);
                cx.notify();
            })
            .ok();
        })
        .detach();
        let mut this = Self {
            game,
            user: Load::Loading,
            link,
            query,
            sort: CollectionSort::Downloads,
            results: Load::Idle,
            stage: Stage::Browse,
            sizes: Rc::new(Vec::new()),
            sized_for: usize::MAX,
            run_scroll: VirtualListScrollHandle::new(),
            followed: None,
            handler_set: false,
            _subscriptions: subscriptions,
            _ticker: None,
        };
        this.search(0, window, cx);
        this
    }

    fn search(&mut self, offset: u32, window: &mut Window, cx: &mut Context<Self>) {
        self.results = Load::Loading;
        cx.notify();
        let query = self.query.read(cx).value().to_string();
        let (b, game, sort) = (backend(cx), self.game.clone(), self.sort);
        let task = irori_ui::run(cx, async move {
            b.search_collections(&game, &query, sort, offset).await
        });
        spawn_update(task, window, cx, move |this, result, cx| {
            this.results = Load::from_result(result.map(|page| (page, offset)));
            cx.notify();
        });
    }

    fn open_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.link.read(cx).value().to_string();
        match parse_collection_url(&text) {
            Some((_, slug, revision)) => self.view(slug, revision, window, cx),
            None => notify_error(
                window,
                cx,
                t("game.mods.coll_bad_link"),
                &anyhow::anyhow!("{}", text.trim()),
            ),
        }
    }

    /// Read a collection and show what it holds.
    fn view(
        &mut self,
        slug: String,
        revision: Option<u32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.stage = Stage::Preview {
            load: Load::Loading,
            optional: HashSet::new(),
        };
        cx.notify();
        let (b, game) = (backend(cx), self.game.clone());
        let task = irori_ui::run(cx, async move {
            b.collection_preview(&game, &slug, revision).await
        });
        spawn_update(task, window, cx, |this, result, cx| {
            if let Stage::Preview { load, .. } = &mut this.stage {
                *load = Load::from_result(result.map(Arc::new));
            }
            cx.notify();
        });
    }

    fn back(&mut self, cx: &mut Context<Self>) {
        self.stage = Stage::Browse;
        cx.notify();
    }

    /// Fit the long list's row sizes to `count` rows of `rems`.
    fn size_rows(&mut self, count: usize, rems: f32, window: &Window) {
        if self.sized_for != count {
            self.sizes = super::vlist_sizes(count, rems, window);
            self.sized_for = count;
        }
    }

    fn start_ticker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self._ticker = Some(spawn_progress_ticker(window, cx));
    }
}

impl Drop for CollectionsDialog {
    /// Closing the window ends a run in progress; what is installed stays,
    /// and starting the collection again continues with the rest.
    fn drop(&mut self) {
        if let Stage::Run(RunStage { run, report: None }) = &self.stage {
            run.cancel();
        }
    }
}

impl Render for CollectionsDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match &self.stage {
            Stage::Browse => self.render_browse(cx).into_any_element(),
            Stage::Preview { .. } => self.render_preview(window, cx).into_any_element(),
            Stage::Run(_) => self.render_run(window, cx).into_any_element(),
        }
    }
}
