//! "Install with a Lutris script": find a community install script on lutris.net
//! or locally, review and approve every action, run it, and add the game to the library.

mod render;
mod render_steps;
mod runner;
mod state;

use std::collections::BTreeMap;
use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use futures::channel::oneshot;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{App, AppContext as _, Context, Entity, SharedString, Subscription, Task, Window};
use irori_core::GameId;
use irori_core::process::CancellationToken;
use irori_scripts::model::AutosetupStore;
use irori_scripts::{
    Consent, DiscRequest, FileRequest, GameResult, MenuRequest, Outcome, Script, consent,
};
use irori_services::ScriptInstall;
use irori_services::scripts::{ScriptProgress, WinePick, script_context};
use irori_ui::backend;
use irori_ui::i18n::t;
use parking_lot::Mutex;

use super::{labeled_input, open_modal_focused, pick_path, subscribe_enter, text};
use state::{Choice, ConsentChecks, Step, refusal};

const TICK: Duration = Duration::from_millis(250);
const MAX_RESULTS: usize = 50;

enum Pending {
    Menu {
        request: MenuRequest,
        selected: Option<usize>,
        reply: Option<oneshot::Sender<Option<String>>>,
    },
    File {
        request: FileRequest,
        reply: Option<oneshot::Sender<Option<PathBuf>>>,
    },
    Disc {
        request: DiscRequest,
        retry: bool,
        reply: Option<oneshot::Sender<Option<PathBuf>>>,
    },
}

struct Failure {
    message: SharedString,
    cancelled: bool,
    unfinished: Option<Box<Outcome>>,
    store: Option<AutosetupStore>,
}

struct Running {
    progress: Arc<Mutex<ScriptProgress>>,
    cancel: CancellationToken,
    log_file: PathBuf,
}

#[derive(Default)]
struct LutrisState {
    searching: bool,
    results: Option<Vec<GameResult>>,
    game: Option<(String, String)>,
    page_url: Option<String>,
    loading: bool,
    choices: Vec<Choice>,
    selected: Option<usize>,
    free_space: Option<u64>,
    consent: Option<Consent>,
    probing: bool,
    picked: BTreeMap<String, PathBuf>,
    checks: ConsentChecks,
    wine: Option<WinePick>,
    running: Option<Running>,
    pending: Option<Pending>,
    show_details: bool,
    failure: Option<Failure>,
    finishing: bool,
    done: Option<(GameId, Option<String>)>,
    last_install: Option<ScriptInstall>,
    error: Option<SharedString>,
    ticker: Option<Task<()>>,
}

pub struct LutrisDialog {
    step: Step,
    query: Entity<InputState>,
    destination: Entity<InputState>,
    s: LutrisState,
    _subscriptions: Vec<Subscription>,
}

impl LutrisDialog {
    fn new(slug: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let query = labeled_input(t("library.lutris.find.placeholder"), None, window, cx);
        let destination = cx.new(|cx| InputState::new(window, cx));
        let _subscriptions = vec![
            subscribe_enter(&query, window, cx, Self::search),
            cx.subscribe_in(&destination, window, |t, _, ev, w, cx| {
                if let InputEvent::Change = ev {
                    t.destination_changed(w, cx);
                }
            }),
        ];
        let mut this = Self {
            step: Step::Find,
            query,
            destination,
            s: LutrisState::default(),
            _subscriptions,
        };
        if let Some(slug) = slug.filter(|s| !s.trim().is_empty()) {
            this.open_game(slug.clone(), slug, window, cx);
        }
        this
    }

    fn spawn_apply<F: Future + 'static>(
        &mut self,
        fut: F,
        w: &mut Window,
        cx: &mut Context<Self>,
        apply: impl FnOnce(&mut Self, F::Output, &mut Window, &mut Context<Self>) + 'static,
    ) {
        cx.spawn_in(w, async move |this, cx| {
            let out = fut.await;
            let _ = this.update_in(cx, |this, w, cx| {
                apply(this, out, w, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn pick_apply(
        &mut self,
        dirs: bool,
        prompt: SharedString,
        w: &mut Window,
        cx: &mut Context<Self>,
        apply: impl FnOnce(&mut Self, PathBuf, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let picked = pick_path(dirs, prompt, cx);
        self.spawn_apply(picked, w, cx, |this, path, w, cx| {
            if let Some(path) = path {
                apply(this, path, w, cx);
            }
        });
    }

    fn script(&self) -> Option<Arc<Script>> {
        self.s
            .choices
            .get(self.s.selected?)?
            .script
            .as_ref()
            .ok()
            .cloned()
    }

    fn has_files(&self) -> bool {
        self.s.consent.as_ref().is_some_and(|c| {
            !c.downloads.is_empty() || !c.user_files.is_empty() || !c.steam_files.is_empty()
        })
    }

    fn game_dir(&self, cx: &App) -> PathBuf {
        irori_core::paths::expand_home(&text(&self.destination, cx))
    }

    fn set_destination(&self, dir: &std::path::Path, w: &mut Window, cx: &mut App) {
        let val = dir.to_string_lossy().into_owned();
        self.destination.update(cx, |s, cx| s.set_value(val, w, cx));
    }

    fn set_err(&mut self, e: anyhow::Error) {
        self.s.error = Some(format!("{e:#}").into());
    }

    fn search(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let query = text(&self.query, cx);
        if query.is_empty() || self.s.searching {
            return;
        }
        (self.s.searching, self.s.error) = (true, None);
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.search_lutris(query).await });
        self.spawn_apply(task, w, cx, |t, res, _, _| {
            t.s.searching = false;
            match res {
                Ok(r) => t.s.results = Some(r),
                Err(e) => t.set_err(e),
            }
        });
    }

    fn open_game(&mut self, slug: String, name: String, w: &mut Window, cx: &mut Context<Self>) {
        (self.s.loading, self.s.error, self.step, self.s.selected) =
            (true, None, Step::Version, None);
        self.s.game = Some((slug.clone(), name));
        self.s.page_url = Some(irori_scripts::api::page_url(&slug));
        self.s.choices.clear();
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.lutris_installers(slug).await });
        self.spawn_apply(task, w, cx, |t, res, _, _| {
            t.s.loading = false;
            match res {
                Ok(listings) => {
                    if let (Some(first), Some(game)) = (listings.first(), &mut t.s.game) {
                        game.1 = first.name.clone();
                    }
                    t.set_choices(listings.iter().map(Choice::from_listing).collect());
                }
                Err(e) => t.set_err(e),
            }
        });
    }

    fn open_file(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.pick_apply(
            false,
            t("library.lutris.find.open_file"),
            w,
            cx,
            |t, path, w, cx| {
                (t.s.loading, t.s.error) = (true, None);
                let (p, b) = (path.clone(), backend(cx));
                let task = irori_ui::run(cx, async move {
                    let shown = p.display().to_string();
                    let raw = b
                        .spawn_blocking(move || irori_ui::platform::fs_util::read_to_string(&p))
                        .await?
                        .map_err(|e| anyhow::anyhow!("{shown}: {e}"))?;
                    Ok(Script::parse_all(&raw)?)
                });
                t.spawn_apply(task, w, cx, move |t, res, _, _| {
                    t.s.loading = false;
                    match res {
                        Ok(scripts) => match scripts.first() {
                            Some(first) => {
                                let info = &first.info;
                                t.s.game = Some((info.game_slug.clone(), info.name.clone()));
                                t.s.page_url = Some(info.page_url());
                                t.step = Step::Version;
                                t.set_choices(
                                    scripts
                                        .into_iter()
                                        .map(|s| Choice::from_script(s, &path))
                                        .collect(),
                                );
                            }
                            None => {
                                t.s.error =
                                    Some(irori_ui::i18n::t("library.lutris.find.empty_file"))
                            }
                        },
                        Err(e) => t.set_err(e),
                    }
                });
            },
        );
    }

    fn set_choices(&mut self, choices: Vec<Choice>) {
        self.s.selected = choices
            .iter()
            .position(|c| c.script.as_ref().is_ok_and(|s| refusal(s).is_none()));
        self.s.choices = choices;
    }

    fn next(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.s.error = None;
        match self.step {
            Step::Version => {
                let Some(script) = self.script() else { return };
                let dir = state::default_game_dir(
                    &backend(cx).settings.app().default_install_path,
                    &script.info.game_slug,
                );
                self.set_destination(&dir, w, cx);
                self.step = Step::Destination;
                self.destination_changed(w, cx);
            }
            Step::Destination => {
                let dir = self.game_dir(cx);
                if dir.as_os_str().is_empty() || !dir.is_absolute() {
                    self.s.error = Some(t("library.lutris.destination.invalid"));
                    cx.notify();
                    return;
                }
                let Some(script) = self.script() else { return };
                let plan = consent(
                    &script,
                    &script_context(&backend(cx).settings.app(), &script, &dir),
                );
                self.s.checks = ConsentChecks::new(&plan);
                self.s
                    .picked
                    .retain(|id, _| plan.user_files.iter().any(|f| &f.file_id == id));
                self.s.consent = Some(plan);
                self.step = self.step.next(self.has_files());
                self.probe_sizes(w, cx);
                self.load_wine(w, cx);
            }
            Step::Files => self.step = Step::Consent,
            Step::Consent => self.install(w, cx),
            _ => {}
        }
        cx.notify();
    }

    fn back(&mut self, cx: &mut Context<Self>) {
        if let Some(step) = self.step.back(self.has_files()) {
            (self.step, self.s.error, self.s.failure) = (step, None, None);
            cx.notify();
        }
    }

    fn destination_changed(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let dir = self.game_dir(cx);
        let task = irori_ui::state::run_infallible(cx, async move {
            irori_services::scripts::free_space(&dir)
        });
        self.spawn_apply(task, w, cx, |t, free, _, _| t.s.free_space = free.flatten());
    }

    fn browse_destination(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.pick_apply(
            true,
            t("library.lutris.destination.choose"),
            w,
            cx,
            |t, folder, w, cx| {
                let slug = t
                    .script()
                    .map(|s| s.info.game_slug.clone())
                    .unwrap_or_default();
                t.set_destination(&folder.join(irori_core::paths::sanitize(&slug)), w, cx);
            },
        );
    }
}

/// Open the Lutris script installer, at the scripts of the lutris.net game
/// `slug` when given (`irori://lutris/<slug>`, `lutris:<slug>`).
pub fn open_lutris_installer(slug: Option<String>, window: &mut Window, cx: &mut App) {
    crate::init(cx);
    let view = cx.new(|cx| {
        cx.on_release(|t: &mut LutrisDialog, _| {
            if let Some(run) = &t.s.running
                && t.step == Step::Progress
            {
                run.cancel.cancel();
            }
        })
        .detach();
        LutrisDialog::new(slug, window, cx)
    });
    let focus = view.read(cx).query.clone();
    open_modal_focused(t("library.lutris.title"), 44., view, focus, window, cx);
}
