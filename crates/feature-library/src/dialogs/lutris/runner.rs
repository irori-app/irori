use std::path::PathBuf;
use std::sync::Arc;

use futures::StreamExt as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::{Context, SharedString, Window};
use irori_core::GameId;
use irori_runtime::is_cancelled;
use irori_scripts::{Outcome, ScriptError, UnfinishedInstall, script_error};
use irori_services::scripts::{
    InstallFromStore, ScriptGame, ScriptLibraryEntry, autosetup_store_name, script_game,
};
use irori_services::{ScriptInstall, ScriptPrompt};
use irori_sideload::{SideloadApp, SideloadPlatform};
use irori_ui::i18n::{t, t_args};
use irori_ui::{Route, backend, navigate};

use super::super::pick_path;
use super::state::Step;
use super::{Failure, LutrisDialog, Pending, Running, TICK};

impl LutrisDialog {
    pub(super) fn probe_sizes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(plan) = self.consent.clone() else {
            return;
        };
        if plan.downloads.iter().all(|d| d.size.is_some()) {
            return;
        }
        self.probing = true;
        let task = irori_ui::state::run_infallible(cx, async move {
            let mut plan = plan;
            plan.probe_sizes().await;
            plan.downloads
        });
        cx.spawn_in(window, async move |this, cx| {
            let downloads = task.await;
            this.update(cx, |this, cx| {
                this.probing = false;
                if let (Some(downloads), Some(plan)) = (downloads, &mut this.consent) {
                    plan.downloads = downloads;
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn load_wine(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(script) = self.script() else { return };
        let b = backend(cx);
        let task = irori_ui::state::run_infallible(cx, async move { b.script_wine(&script).await });
        cx.spawn_in(window, async move |this, cx| {
            let wine = task.await.flatten();
            this.update(cx, |this, cx| {
                this.wine = wine;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn pick_user_file(
        &mut self,
        file_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let picked = pick_path(false, t("library.lutris.files.choose"), cx);
        cx.spawn_in(window, async move |this, cx| {
            let Some(path) = picked.await else { return };
            this.update(cx, |this, cx| {
                this.picked.insert(file_id, path);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    // ---- Install ---------------------------------------------------------

    pub(super) fn install(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(script), Some(plan)) = (self.script(), self.consent.as_ref()) else {
            return;
        };
        if !self.checks.ready(plan) {
            return;
        }
        let source_url = self
            .choices
            .get(self.selected.unwrap_or(0))
            .map(|c| c.source.clone());
        let resolution = cx.primary_display().map(|d| {
            let size = d.bounds().size;
            (u32::from(size.width), u32::from(size.height))
        });
        let install = ScriptInstall {
            script,
            game_dir: self.game_dir(cx),
            approvals: self.checks.approvals(plan),
            picked: self.picked.clone(),
            source_url,
            resolution,
            sandbox: self.checks.sandbox,
        };
        self.start(install, window, cx);
    }

    fn start(&mut self, install: ScriptInstall, window: &mut Window, cx: &mut Context<Self>) {
        self.last_install = Some(install.clone());
        let run = backend(cx).start_script_install(install);
        self.step = Step::Progress;
        self.failure = None;
        self.pending = None;
        self.running = Some(Running {
            progress: run.progress.clone(),
            cancel: run.cancel.clone(),
            log_file: run.log_file.clone(),
        });
        let mut prompts = run.prompts;
        cx.spawn_in(window, async move |this, cx| {
            while let Some(prompt) = prompts.next().await {
                let pending = match prompt {
                    ScriptPrompt::File { request, reply } => Pending::File {
                        request,
                        reply: Some(reply),
                    },
                    ScriptPrompt::Menu { request, reply } => Pending::Menu {
                        selected: request
                            .preselect
                            .as_ref()
                            .and_then(|p| request.options.iter().position(|o| &o.value == p)),
                        request,
                        reply: Some(reply),
                    },
                    ScriptPrompt::Disc {
                        request,
                        retry,
                        reply,
                    } => Pending::Disc {
                        request,
                        retry,
                        reply: Some(reply),
                    },
                };
                if this
                    .update(cx, |this, cx| {
                        this.pending = Some(pending);
                        cx.notify();
                    })
                    .is_err()
                {
                    return;
                }
            }
        })
        .detach();
        let result = run.result;
        cx.spawn_in(window, async move |this, cx| {
            let result = result
                .await
                .unwrap_or_else(|_| Err(anyhow::anyhow!("The install stopped unexpectedly")));
            this.update_in(cx, |this, window, cx| this.finished(result, window, cx))
                .ok();
        })
        .detach();
        self.ensure_ticker(window, cx);
        cx.notify();
    }

    fn ensure_ticker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self._ticker.is_some() {
            return;
        }
        self._ticker = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                let Ok(running) = this.update(cx, |this, cx| {
                    cx.notify();
                    this.step == Step::Progress
                }) else {
                    return;
                };
                if !running {
                    let _ = this.update(cx, |this, _| this._ticker = None);
                    return;
                }
            }
        }));
    }

    pub(super) fn cancel(&mut self, cx: &mut Context<Self>) {
        if let Some(run) = &self.running {
            run.cancel.cancel();
        }
        // An open question is answered "no", which also stops the install.
        self.pending = None;
        cx.notify();
    }

    fn finished(
        &mut self,
        result: anyhow::Result<Outcome>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(run) = &self.running {
            self.wine = run.progress.lock().wine.clone().or(self.wine.take());
        }
        self.pending = None;
        match result {
            Ok(outcome) => self.add_to_library(outcome, None, window, cx),
            Err(e) => self.fail(e, cx),
        }
        cx.notify();
    }

    fn fail(&mut self, e: anyhow::Error, cx: &mut Context<Self>) {
        let cancelled = is_cancelled(&e);
        let store = e
            .chain()
            .find_map(|c| c.downcast_ref::<InstallFromStore>())
            .map(|s| s.0);
        let unfinished = UnfinishedInstall::of(&e).map(|u| u.outcome.clone());
        let message: SharedString = if cancelled {
            t("library.lutris.failed.cancelled")
        } else if let Some(store) = store {
            t_args(
                "library.lutris.failed.store",
                &[("store", autosetup_store_name(store))],
            )
        } else if unfinished.is_some() {
            match script_error(&e) {
                Some(ScriptError::MissingExecutable {
                    expected: Some(path),
                }) => t_args(
                    "library.lutris.failed.missing_program",
                    &[("path", &path.display().to_string())],
                ),
                _ => t("library.lutris.failed.no_program"),
            }
        } else {
            format!("{e:#}").into()
        };
        self.failure = Some(Failure {
            message,
            cancelled,
            unfinished,
            store,
        });
        self.step = Step::Failed;
        cx.notify();
    }

    /// Choose the game's program for an install that named none.
    pub(super) fn choose_program(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(outcome) = self.failure.as_ref().and_then(|f| f.unfinished.clone()) else {
            return;
        };
        let picked = pick_path(false, t("library.lutris.failed.choose_program"), cx);
        cx.spawn_in(window, async move |this, cx| {
            let Some(program) = picked.await else { return };
            this.update_in(cx, |this, window, cx| {
                this.add_to_library(*outcome, Some(program), window, cx)
            })
            .ok();
        })
        .detach();
    }

    fn add_to_library(
        &mut self,
        outcome: Outcome,
        program: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let game_dir = self
            .last_install
            .as_ref()
            .map(|i| i.game_dir.clone())
            .unwrap_or_default();
        let sandbox = self
            .last_install
            .as_ref()
            .map(|i| i.sandbox)
            .unwrap_or_default();
        let slug = outcome.record.slug.clone();
        let game = match script_game(
            &outcome,
            &game_dir,
            self.wine.as_ref().map(|w| &w.build),
            program.as_deref(),
            sandbox,
        ) {
            Ok(game) => game,
            Err(e) => return self.fail(e, cx),
        };
        let (sideload, emulation) = (crate::sideload_store(cx), crate::emulation_store(cx));
        let b = backend(cx);
        self.finishing = true;
        cx.notify();
        let task = irori_ui::run(cx, async move {
            let id = add_game(&game, sideload, emulation).await?;
            for (key, value) in game.settings {
                b.settings.set_game_value(&id, key, Some(value));
            }
            if sandbox.is_enabled() {
                irori_services::scripts::adopt_install_home(&slug, &id).await?;
            }
            Ok(id)
        });
        let complete = outcome.complete_text.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.finishing = false;
                match result {
                    Ok(id) => {
                        this.done = Some((id, complete));
                        this.failure = None;
                        this.step = Step::Done;
                    }
                    Err(e) => this.fail(e, cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn retry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(install) = self.last_install.clone() {
            self.start(install, window, cx);
        }
    }

    pub(super) fn play(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((id, _)) = self.done.clone() else {
            return;
        };
        window.close_dialog(cx);
        navigate(Route::Game(id.clone()), cx);
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.launch(&id, None, Vec::new()).await });
        window
            .spawn(cx, async move |cx| {
                if let Err(e) = task.await {
                    cx.update(|window, cx| {
                        crate::notify_error(t("library.lutris.done.play_failed"), &e, window, cx)
                    })
                    .ok();
                }
            })
            .detach();
    }

    // ---- Prompt answers --------------------------------------------------

    pub(super) fn answer_menu(&mut self, cx: &mut Context<Self>) {
        if let Some(Pending::Menu {
            request,
            selected: Some(ix),
            reply,
        }) = &mut self.pending
            && let (Some(option), Some(reply)) = (request.options.get(*ix), reply.take())
        {
            let _ = reply.send(Some(option.value.clone()));
            self.pending = None;
            cx.notify();
        }
    }

    pub(super) fn answer_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let folders = matches!(self.pending, Some(Pending::Disc { .. }));
        let picked = pick_path(folders, t("library.lutris.prompt.choose"), cx);
        cx.spawn_in(window, async move |this, cx| {
            let Some(path) = picked.await else { return };
            this.update(cx, |this, cx| {
                let reply = match &mut this.pending {
                    Some(Pending::File { reply, .. } | Pending::Disc { reply, .. }) => reply.take(),
                    _ => None,
                };
                if let Some(reply) = reply {
                    let _ = reply.send(Some(path));
                }
                this.pending = None;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

/// Add a finished install to the library.
async fn add_game(
    game: &ScriptGame,
    sideload: Option<Arc<irori_sideload::SideloadStore>>,
    emulation: Option<Arc<irori_emulation::EmulationStore>>,
) -> anyhow::Result<GameId> {
    match &game.entry {
        ScriptLibraryEntry::App {
            title,
            program,
            windows,
            args,
            folder,
        } => {
            let store =
                sideload.ok_or_else(|| anyhow::anyhow!(t("library.sideload.error.unavailable")))?;
            let platform = if *windows {
                SideloadPlatform::Windows
            } else if cfg!(target_os = "macos") {
                SideloadPlatform::Mac
            } else {
                SideloadPlatform::Linux
            };
            store
                .add_app(SideloadApp {
                    title: title.clone(),
                    executable: Some(program.clone()),
                    platform,
                    install_folder: Some(folder.clone()),
                    launcher_args: args.clone(),
                    ..Default::default()
                })
                .await
        }
        ScriptLibraryEntry::Emulated {
            title,
            file,
            system,
        } => {
            let store =
                emulation.ok_or_else(|| anyhow::anyhow!(t("library.lutris.error.no_emulation")))?;
            store
                .add_game(file, Some(system), Some(title.clone()))
                .await
        }
    }
}
