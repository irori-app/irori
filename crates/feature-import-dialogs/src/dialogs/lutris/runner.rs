use irori_services_prefixes::PrefixServiceExt as _;
use std::path::PathBuf;
use std::sync::Arc;

use futures::StreamExt as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::{Context, SharedString, Window};
use irori_core::GameId;
use irori_runtime::is_cancelled;
use irori_scripts::{Outcome, ScriptError, UnfinishedInstall, script_error};
use irori_services_prefixes::scripts::{
    InstallFromStore, ScriptGame, ScriptLibraryEntry, autosetup_store_name, script_game,
};
use irori_services_prefixes::{ScriptInstall, ScriptPrompt};
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::sideload::{SideloadApp, SideloadPlatform};
use irori_ui::{Route, backend, navigate};

use super::state::Step;
use super::{Failure, LutrisDialog, Pending, Running, TICK};

impl LutrisDialog {
    pub(super) fn probe_sizes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut plan) = self.s.consent.clone() else {
            return;
        };
        if plan.downloads.iter().all(|d| d.size.is_some()) {
            return;
        }
        self.s.probing = true;
        let task = irori_ui::state::run_infallible(cx, async move {
            plan.probe_sizes().await;
            plan.downloads
        });
        self.spawn_apply(task, window, cx, |this, downloads, _, _| {
            this.s.probing = false;
            if let (Some(d), Some(plan)) = (downloads, &mut this.s.consent) {
                plan.downloads = d;
            }
        });
    }

    pub(super) fn load_wine(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(script) = self.script() else { return };
        let b = backend(cx);
        let task = irori_ui::state::run_infallible(cx, async move { b.script_wine(&script).await });
        self.spawn_apply(task, window, cx, |this, wine, _, _| {
            this.s.wine = wine.flatten();
        });
    }

    pub(super) fn pick_user_file(
        &mut self,
        file_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pick_apply(
            false,
            t("library.lutris.files.choose"),
            window,
            cx,
            move |this, p, _, _| {
                this.s.picked.insert(file_id, p);
            },
        );
    }

    pub(super) fn install(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(script), Some(plan)) = (self.script(), self.s.consent.as_ref()) else {
            return;
        };
        if !self.s.checks.ready(plan) {
            return;
        }
        let source_url = self
            .s
            .choices
            .get(self.s.selected.unwrap_or(0))
            .map(|c| c.source.clone());
        let resolution = cx.primary_display().map(|d| {
            let s = d.bounds().size;
            (u32::from(s.width), u32::from(s.height))
        });
        let install = ScriptInstall {
            script,
            game_dir: self.game_dir(cx),
            approvals: self.s.checks.approvals(plan),
            picked: self.s.picked.clone(),
            source_url,
            resolution,
            sandbox: self.s.checks.sandbox,
        };
        self.start(install, window, cx);
    }

    fn start(&mut self, install: ScriptInstall, window: &mut Window, cx: &mut Context<Self>) {
        self.s.last_install = Some(install.clone());
        let run = backend(cx).start_script_install(install);
        (self.step, self.s.failure, self.s.pending) = (Step::Progress, None, None);
        self.s.running = Some(Running {
            progress: run.progress,
            cancel: run.cancel,
            log_file: run.log_file,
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
                        this.s.pending = Some(pending);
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
        self.spawn_apply(
            async move {
                result
                    .await
                    .unwrap_or_else(|_| Err(anyhow::anyhow!("The install stopped unexpectedly")))
            },
            window,
            cx,
            |this, res, w, cx| this.finished(res, w, cx),
        );
        if self.s.ticker.is_none() {
            self.s.ticker = Some(cx.spawn_in(window, async move |this, cx| {
                loop {
                    cx.background_executor().timer(TICK).await;
                    let Ok(running) = this.update(cx, |this, cx| {
                        cx.notify();
                        this.step == Step::Progress
                    }) else {
                        return;
                    };
                    if !running {
                        let _ = this.update(cx, |this, _| this.s.ticker = None);
                        return;
                    }
                }
            }));
        }
        cx.notify();
    }

    pub(super) fn cancel(&mut self, cx: &mut Context<Self>) {
        if let Some(run) = &self.s.running {
            run.cancel.cancel();
        }
        self.s.pending = None;
        cx.notify();
    }

    fn finished(
        &mut self,
        result: anyhow::Result<Outcome>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(run) = &self.s.running {
            self.s.wine = run.progress.lock().wine.clone().or(self.s.wine.take());
        }
        self.s.pending = None;
        match result {
            Ok(outcome) => self.add_to_library(outcome, None, window, cx),
            Err(e) => self.fail(e, cx),
        }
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
        } else if let Some(s) = store {
            t_args(
                "library.lutris.failed.store",
                &[("store", autosetup_store_name(s))],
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
        self.s.failure = Some(Failure {
            message,
            cancelled,
            unfinished,
            store,
        });
        self.step = Step::Failed;
        cx.notify();
    }

    pub(super) fn choose_program(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(outcome) = self.s.failure.as_ref().and_then(|f| f.unfinished.clone()) else {
            return;
        };
        self.pick_apply(
            false,
            t("library.lutris.failed.choose_program"),
            window,
            cx,
            move |this, p, w, cx| this.add_to_library(*outcome, Some(p), w, cx),
        );
    }

    fn add_to_library(
        &mut self,
        outcome: Outcome,
        program: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (game_dir, sandbox) = self
            .s
            .last_install
            .as_ref()
            .map(|i| (i.game_dir.clone(), i.sandbox))
            .unwrap_or_default();
        let slug = outcome.record.slug.clone();
        let game = match script_game(
            &outcome,
            &game_dir,
            self.s.wine.as_ref().map(|w| &w.build),
            program.as_deref(),
            sandbox,
        ) {
            Ok(game) => game,
            Err(e) => return self.fail(e, cx),
        };
        let (sideload, emulation, b) = (
            crate::sideload_store(cx),
            crate::emulation_store(cx),
            backend(cx),
        );
        self.s.finishing = true;
        cx.notify();
        let task = irori_ui::run(cx, async move {
            let id = add_game(&game, sideload, emulation).await?;
            for (k, v) in game.settings {
                b.settings.set_game_value(&id, k, Some(v));
            }
            if sandbox.is_enabled() {
                irori_services_prefixes::scripts::adopt_install_home(&slug, &id).await?;
            }
            Ok(id)
        });
        let complete = outcome.complete_text;
        self.spawn_apply(task, window, cx, move |this, res, _, cx| {
            this.s.finishing = false;
            match res {
                Ok(id) => {
                    (this.s.done, this.s.failure, this.step) =
                        (Some((id, complete)), None, Step::Done);
                }
                Err(e) => this.fail(e, cx),
            }
        });
    }

    pub(super) fn retry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(install) = self.s.last_install.clone() {
            self.start(install, window, cx);
        }
    }

    pub(super) fn play(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((id, _)) = self.s.done.clone() else {
            return;
        };
        window.close_dialog(cx);
        navigate(Route::Game(id.clone()), cx);
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.launch(&id, None, Vec::new()).await });
        window
            .spawn(cx, async move |cx| {
                if let Err(e) = task.await {
                    let _ = cx.update(|w, cx| {
                        irori_ui::toast::notify_error(
                            t("library.lutris.done.play_failed"),
                            &e,
                            w,
                            cx,
                        )
                    });
                }
            })
            .detach();
    }

    pub(super) fn answer_menu(&mut self, cx: &mut Context<Self>) {
        if let Some(Pending::Menu {
            request,
            selected: Some(ix),
            reply,
        }) = &mut self.s.pending
            && let (Some(opt), Some(reply)) = (request.options.get(*ix), reply.take())
        {
            let _ = reply.send(Some(opt.value.clone()));
            self.s.pending = None;
            cx.notify();
        }
    }

    pub(super) fn answer_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dirs = matches!(self.s.pending, Some(Pending::Disc { .. }));
        self.pick_apply(
            dirs,
            t("library.lutris.prompt.choose"),
            window,
            cx,
            |this, path, _, _| {
                let reply = match &mut this.s.pending {
                    Some(Pending::File { reply, .. } | Pending::Disc { reply, .. }) => reply.take(),
                    _ => None,
                };
                if let Some(reply) = reply {
                    let _ = reply.send(Some(path));
                }
                this.s.pending = None;
            },
        );
    }
}

async fn add_game(
    game: &ScriptGame,
    sideload: Option<Arc<dyn irori_ui::store_ports::sideload::SideloadPort>>,
    emulation: Option<Arc<dyn irori_ui::store_ports::emulation::EmulationPort>>,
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
