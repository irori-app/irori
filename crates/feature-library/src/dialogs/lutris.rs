//! "Install with a Lutris script": find a game's community install script
//! on lutris.net (or open a script file), pick a version, choose where the
//! game goes and the files it needs, read and approve everything the
//! script will do, then watch it run and answer its questions. Nothing runs
//! before the consent step; shell commands are shown verbatim and need
//! their own acknowledgement. Cancel or failure rolls the game folder back
//! and keeps downloads. A finished install becomes an added app or a
//! console game, with the script recorded for later reinstalls
//! (`docs/design/engines.md` section 8).

mod render;
mod render_steps;
mod runner;
mod state;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use futures::channel::oneshot;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    App, AppContext as _, Context, Entity, Focusable as _, ParentElement as _, SharedString,
    Subscription, Task, Window,
};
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

use super::{dialog_width, pick_path, text};
use state::{Choice, ConsentChecks, Step, refusal};

/// How often a running install repaints.
const TICK: Duration = Duration::from_millis(250);
/// Search results shown; more means the search should be narrower.
const MAX_RESULTS: usize = 50;

/// A question from the running script.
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

/// Why the install stopped.
struct Failure {
    message: SharedString,
    cancelled: bool,
    /// The files are in place; only the program is missing.
    unfinished: Option<Box<Outcome>>,
    /// The script wanted a store Irori has natively.
    store: Option<AutosetupStore>,
}

struct Running {
    progress: Arc<Mutex<ScriptProgress>>,
    cancel: CancellationToken,
    log_file: PathBuf,
}

pub struct LutrisDialog {
    step: Step,
    query: Entity<InputState>,
    searching: bool,
    results: Option<Vec<GameResult>>,
    /// The game whose scripts are listed.
    game: Option<(String, String)>,
    page_url: Option<String>,
    loading: bool,
    choices: Vec<Choice>,
    selected: Option<usize>,
    destination: Entity<InputState>,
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
    _ticker: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl LutrisDialog {
    fn new(slug: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let query = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t("library.lutris.find.placeholder"))
        });
        let destination = cx.new(|cx| InputState::new(window, cx));
        let subscriptions = vec![
            cx.subscribe_in(&query, window, |this, _, event, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    this.search(window, cx);
                }
            }),
            cx.subscribe_in(&destination, window, |this, _, event, window, cx| {
                if let InputEvent::Change = event {
                    this.destination_changed(window, cx);
                }
            }),
        ];
        let mut this = Self {
            step: Step::Find,
            query,
            searching: false,
            results: None,
            game: None,
            page_url: None,
            loading: false,
            choices: Vec::new(),
            selected: None,
            destination,
            free_space: None,
            consent: None,
            probing: false,
            picked: BTreeMap::new(),
            checks: ConsentChecks::default(),
            wine: None,
            running: None,
            pending: None,
            show_details: false,
            failure: None,
            finishing: false,
            done: None,
            last_install: None,
            error: None,
            _ticker: None,
            _subscriptions: subscriptions,
        };
        if let Some(slug) = slug.filter(|s| !s.trim().is_empty()) {
            this.open_game(slug.clone(), slug, window, cx);
        }
        this
    }

    fn script(&self) -> Option<Arc<Script>> {
        let choice = self.choices.get(self.selected?)?;
        choice.script.as_ref().ok().cloned()
    }

    fn has_files(&self) -> bool {
        self.consent.as_ref().is_some_and(|c| {
            !c.downloads.is_empty() || !c.user_files.is_empty() || !c.steam_files.is_empty()
        })
    }

    fn game_dir(&self, cx: &App) -> PathBuf {
        irori_core::paths::expand_home(&text(&self.destination, cx))
    }

    // ---- Find ------------------------------------------------------------

    fn search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = text(&self.query, cx);
        if query.is_empty() || self.searching {
            return;
        }
        self.searching = true;
        self.error = None;
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.search_lutris(query).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.searching = false;
                match result {
                    Ok(results) => this.results = Some(results),
                    Err(e) => this.error = Some(format!("{e:#}").into()),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// List the scripts lutris.net has for `slug`.
    fn open_game(
        &mut self,
        slug: String,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.loading = true;
        self.error = None;
        self.step = Step::Version;
        self.game = Some((slug.clone(), name));
        self.page_url = Some(irori_scripts::api::page_url(&slug));
        self.choices.clear();
        self.selected = None;
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.lutris_installers(slug).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.loading = false;
                match result {
                    Ok(listings) => {
                        if let Some(first) = listings.first()
                            && let Some(game) = &mut this.game
                        {
                            game.1 = first.name.clone();
                        }
                        let choices = listings.iter().map(Choice::from_listing).collect();
                        this.set_choices(choices, window, cx);
                    }
                    Err(e) => this.error = Some(format!("{e:#}").into()),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn open_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = pick_path(false, t("library.lutris.find.open_file"), cx);
        cx.spawn_in(window, async move |this, cx| {
            let Some(path) = picked.await else { return };
            let Ok(task) = this.update(cx, |this, cx| {
                this.loading = true;
                this.error = None;
                cx.notify();
                let p = path.clone();
                let b = backend(cx);
                irori_ui::run(cx, async move {
                    let shown = p.display().to_string();
                    let text = b
                        .spawn_blocking(move || std::fs::read_to_string(&p))
                        .await?
                        .map_err(|e| anyhow::anyhow!("{shown}: {e}"))?;
                    Ok(Script::parse_all(&text)?)
                })
            }) else {
                return;
            };
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.loading = false;
                match result {
                    Ok(scripts) => {
                        if let Some(first) = scripts.first() {
                            let info = &first.info;
                            this.game = Some((info.game_slug.clone(), info.name.clone()));
                            this.page_url = Some(info.page_url());
                            let choices = scripts
                                .into_iter()
                                .map(|s| Choice::from_script(s, &path))
                                .collect();
                            this.step = Step::Version;
                            this.set_choices(choices, window, cx);
                        } else {
                            this.error = Some(t("library.lutris.find.empty_file"));
                        }
                    }
                    Err(e) => this.error = Some(format!("{e:#}").into()),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn set_choices(&mut self, choices: Vec<Choice>, _: &mut Window, _: &mut Context<Self>) {
        self.selected = choices
            .iter()
            .position(|c| c.script.as_ref().is_ok_and(|s| refusal(s).is_none()));
        self.choices = choices;
    }

    // ---- Steps -----------------------------------------------------------

    fn next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.error = None;
        match self.step {
            Step::Version => {
                let Some(script) = self.script() else { return };
                let app = backend(cx).settings.app();
                let dir =
                    state::default_game_dir(&app.default_install_path, &script.info.game_slug);
                let value = dir.to_string_lossy().into_owned();
                self.destination
                    .update(cx, |s, cx| s.set_value(value, window, cx));
                self.step = Step::Destination;
                self.destination_changed(window, cx);
            }
            Step::Destination => {
                let dir = self.game_dir(cx);
                if dir.as_os_str().is_empty() || !dir.is_absolute() {
                    self.error = Some(t("library.lutris.destination.invalid"));
                    cx.notify();
                    return;
                }
                let Some(script) = self.script() else { return };
                let app = backend(cx).settings.app();
                let ctx = script_context(&app, &script, &dir);
                let plan = consent(&script, &ctx);
                self.checks = ConsentChecks::new(&plan);
                self.picked
                    .retain(|id, _| plan.user_files.iter().any(|f| &f.file_id == id));
                self.consent = Some(plan);
                self.step = self.step.next(self.has_files());
                self.probe_sizes(window, cx);
                self.load_wine(window, cx);
            }
            Step::Files => self.step = Step::Consent,
            Step::Consent => self.install(window, cx),
            _ => {}
        }
        cx.notify();
    }

    fn back(&mut self, cx: &mut Context<Self>) {
        if let Some(step) = self.step.back(self.has_files()) {
            self.step = step;
            self.error = None;
            self.failure = None;
            cx.notify();
        }
    }

    fn destination_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dir = self.game_dir(cx);
        let task = irori_ui::state::run_infallible(cx, async move {
            irori_services::scripts::free_space(&dir)
        });
        cx.spawn_in(window, async move |this, cx| {
            let free = task.await.flatten();
            this.update(cx, |this, cx| {
                this.free_space = free;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn browse_destination(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = pick_path(true, t("library.lutris.destination.choose"), cx);
        cx.spawn_in(window, async move |this, cx| {
            let Some(folder) = picked.await else { return };
            this.update_in(cx, |this, window, cx| {
                let slug = this
                    .script()
                    .map(|s| s.info.game_slug.clone())
                    .unwrap_or_default();
                let dir = folder.join(irori_core::paths::sanitize(&slug));
                let value = dir.to_string_lossy().into_owned();
                this.destination
                    .update(cx, |s, cx| s.set_value(value, window, cx));
            })
            .ok();
        })
        .detach();
    }
}

/// Open the Lutris script installer, at the scripts of the lutris.net game
/// `slug` when given (`irori://lutris/<slug>`, `lutris:<slug>`).
pub fn open_lutris_installer(slug: Option<String>, window: &mut Window, cx: &mut App) {
    crate::init(cx);
    let view = cx.new(|cx| {
        cx.on_release(|this: &mut LutrisDialog, _| {
            // Closing the window stops the install it started.
            if let Some(run) = &this.running
                && this.step == Step::Progress
            {
                run.cancel.cancel();
            }
        })
        .detach();
        LutrisDialog::new(slug, window, cx)
    });
    let width = dialog_width(window, 44.);
    let focus = std::cell::Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        if focus.replace(false) {
            let input = view.read(cx).query.clone();
            input.focus_handle(cx).focus(window, cx);
        }
        dialog
            .title(t("library.lutris.title"))
            .w(width)
            .child(view.clone())
    });
}
