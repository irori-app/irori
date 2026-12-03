//! Emulated games that can't start yet, with the fix one click away: install
//! the missing emulator (then play), go back to the default version when a
//! pinned one is gone, or choose the BIOS folder. An emulator that can't run
//! on this computer at all is explained instead. Every place that starts a
//! game reaches this through [`crate::save_conflict::resolve_launch_error`].

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, Global, IntoElement, ParentElement as _,
    PathPromptOptions, Render, Styled as _, WeakEntity, Window, div,
};
use irori_core::{GameId, OpContext};
use irori_engines::bios::DetectedBiosFolder;
use irori_engines::{BiosMissing, EngineMissing, EngineUnavailable, Host, Unavailable};
use irori_services::LaunchParams;

use crate::i18n::{t, t_args};
use crate::state::{backend, run};

/// A game whose fix is under way: its dialog is open, or the install chosen
/// there is running. The dialog and then the install hold the entity; the fix
/// is over once both have dropped it.
struct PendingFix {
    /// The emulator or core being installed, once the user chose to.
    installing: Option<String>,
}

/// Pending fixes by [`GameId::key`]. Pressing Play again while one is under
/// way must not stack a second dialog or start the install twice.
#[derive(Default)]
struct PendingFixes(HashMap<String, WeakEntity<PendingFix>>);

impl Global for PendingFixes {}

/// Handle an emulator problem of `error`. Returns whether it did.
pub(crate) fn resolve(
    id: &GameId,
    params: &LaunchParams,
    error: &anyhow::Error,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let engine = EngineMissing::of(error).cloned();
    let bios = BiosMissing::of(error).cloned();
    let unavailable = EngineUnavailable::of(error).cloned();
    if engine.is_none() && bios.is_none() && unavailable.is_none() {
        return false;
    }
    let pending = cx
        .default_global::<PendingFixes>()
        .0
        .get(&id.key())
        .and_then(WeakEntity::upgrade);
    if let Some(pending) = pending {
        // Its dialog is already on screen; an install says it's still going.
        if let Some(name) = pending.read(cx).installing.clone() {
            notify_installing(&name, window, cx);
        }
        return true;
    }
    let fix = cx.new(|_| PendingFix { installing: None });
    let fixes = &mut cx.default_global::<PendingFixes>().0;
    fixes.retain(|_, fix| fix.upgrade().is_some());
    fixes.insert(id.key(), fix.downgrade());
    if let Some(missing) = engine {
        open_missing_engine(id.clone(), params.clone(), missing, fix, window, cx);
    } else if let Some(missing) = bios {
        open_missing_bios(id.clone(), params.clone(), missing, fix, window, cx);
    } else if let Some(unavailable) = unavailable {
        open_unavailable(id, unavailable, fix, window, cx);
    }
    true
}

/// Explain why the game's emulator can't run here. There is nothing to
/// install, so the dialog only points to the Emulators page.
fn open_unavailable(
    id: &GameId,
    unavailable: EngineUnavailable,
    fix: Entity<PendingFix>,
    window: &mut Window,
    cx: &mut App,
) {
    let title = title_of(id, cx);
    let engine = unavailable.name.as_str();
    let (heading, body) = match &unavailable.reason {
        Unavailable::NoBuild { hosts } if hosts.is_empty() => (
            t_args("ui.engine.unavailable_title", &[("engine", engine)]),
            t_args(
                "ui.engine.no_download",
                &[("title", &title), ("engine", engine)],
            ),
        ),
        Unavailable::NoBuild { hosts } => {
            let hosts: Vec<String> = hosts
                .iter()
                .map(|h| irori_engines::host::label(h))
                .collect();
            (
                t_args("ui.engine.unavailable_title", &[("engine", engine)]),
                t_args(
                    "ui.engine.no_build",
                    &[
                        ("title", &title),
                        ("engine", engine),
                        ("hosts", &hosts.join(", ")),
                    ],
                ),
            )
        }
        Unavailable::Processor { missing } => (
            t_args("ui.engine.processor_title", &[("engine", engine)]),
            t_args(
                "ui.engine.processor",
                &[
                    ("engine", engine),
                    ("features", &missing.join(", ").to_uppercase()),
                ],
            ),
        ),
    };
    let width = window.rem_size() * 32.;
    window.open_dialog(cx, move |dialog, _, _| {
        // Held while the dialog is open, so Play doesn't open another.
        let _fix = &fix;
        dialog
            .title(heading.clone())
            .w(width)
            .child(div().text_sm().child(body.clone()))
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("engine-unavailable-emulators")
                            .ghost()
                            .label(t("ui.engine.open_emulators"))
                            .on_click(|_, window, cx| {
                                window.close_dialog(cx);
                                crate::navigate(crate::Route::Emulators, cx);
                            }),
                    )
                    .child(
                        Button::new("engine-unavailable-close")
                            .primary()
                            .label(t("ui.engine.close"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
            )
    });
}

fn title_of(id: &GameId, cx: &App) -> String {
    backend(cx)
        .game(id)
        .map(|g| g.title.clone())
        .unwrap_or_else(|| id.app_name.to_string())
}

/// Start the game again after a fix. When `auto_install_engine` is true (after
/// the user just supplied a missing BIOS) and the game's emulator is also
/// missing, install it automatically and start the game without a second popup.
fn relaunch(id: GameId, params: LaunchParams, window: &mut Window, cx: &mut App) {
    relaunch_after_fix(id, params, false, window, cx);
}

fn relaunch_after_fix(
    id: GameId,
    params: LaunchParams,
    auto_install_engine: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let b = backend(cx);
    let title = title_of(&id, cx);
    let (launch_id, launch_params) = (id.clone(), params.clone());
    let task = run(
        cx,
        async move { b.launch_with(&launch_id, launch_params).await },
    );
    window
        .spawn(cx, async move |cx| {
            if let Err(e) = task.await {
                let _ = cx.update(|window, cx| {
                    if auto_install_engine
                        && let Some(missing) = EngineMissing::of(&e).cloned()
                        && missing.pinned.is_none()
                    {
                        let fix = cx.new(|_| PendingFix { installing: None });
                        let fixes = &mut cx.default_global::<PendingFixes>().0;
                        fixes.retain(|_, f| f.upgrade().is_some());
                        fixes.insert(id.key(), fix.downgrade());
                        install_then_play(id.clone(), params.clone(), missing, fix, window, cx);
                        return;
                    }
                    if resolve(&id, &params, &e, window, cx) {
                        return;
                    }
                    window.push_notification(
                        Notification::error(format!("{e:#}"))
                            .title(t_args("ui.engine.launch_failed", &[("title", &title)])),
                        cx,
                    );
                });
            }
        })
        .detach();
}

fn open_missing_engine(
    id: GameId,
    params: LaunchParams,
    missing: EngineMissing,
    fix: Entity<PendingFix>,
    window: &mut Window,
    cx: &mut App,
) {
    let title = title_of(&id, cx);
    let width = window.rem_size() * 32.;
    let (heading, body) = match (&missing.core, &missing.pinned) {
        (Some(core), _) => (
            t_args("ui.engine.core_missing_title", &[("core", core)]),
            t_args(
                "ui.engine.core_missing",
                &[("core", core), ("engine", &missing.name)],
            ),
        ),
        (None, Some(version)) => (
            t_args(
                "ui.engine.version_missing_title",
                &[("engine", &missing.name), ("version", version)],
            ),
            t_args(
                "ui.engine.version_missing",
                &[
                    ("title", &title),
                    ("engine", &missing.name),
                    ("version", version),
                ],
            ),
        ),
        (None, None) => (
            t_args("ui.engine.missing_title", &[("engine", &missing.name)]),
            t_args(
                "ui.engine.missing",
                &[("title", &title), ("engine", &missing.name)],
            ),
        ),
    };
    window.open_dialog(cx, move |dialog, _, cx| {
        let pinned = missing.pinned.is_some() && missing.core.is_none();
        let (id, params, missing, fix) = (id.clone(), params.clone(), missing.clone(), fix.clone());
        let primary = if pinned {
            Button::new("engine-use-default")
                .primary()
                .label(t("ui.engine.use_default_version"))
                .on_click(move |_, window, cx| {
                    window.close_dialog(cx);
                    let (b, game) = (backend(cx), id.clone());
                    let worker = b.clone();
                    drop(worker.spawn_blocking(move || {
                        b.settings.set_game_value(&game, "iroriEngineVersion", None)
                    }));
                    relaunch(id.clone(), params.clone(), window, cx);
                })
        } else {
            Button::new("engine-install")
                .primary()
                .label(t("ui.engine.install_and_play"))
                .on_click(move |_, window, cx| {
                    window.close_dialog(cx);
                    install_then_play(
                        id.clone(),
                        params.clone(),
                        missing.clone(),
                        fix.clone(),
                        window,
                        cx,
                    );
                })
        };
        dialog
            .title(heading.clone())
            .w(width)
            .child(
                v_flex()
                    .gap_3()
                    .child(div().text_sm().child(body.clone()))
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(t("ui.engine.manage_hint")),
                    ),
            )
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("engine-emulators")
                            .ghost()
                            .label(t("ui.engine.open_emulators"))
                            .on_click(|_, window, cx| {
                                window.close_dialog(cx);
                                crate::navigate(crate::Route::Emulators, cx);
                            }),
                    )
                    .child(primary),
            )
    });
}

fn notify_installing(name: &str, window: &mut Window, cx: &mut App) {
    window.push_notification(
        Notification::info(t("ui.engine.installing_detail"))
            .title(t_args("ui.engine.installing", &[("engine", name)])),
        cx,
    );
}

/// Install the missing emulator or core with live game-status progress, then
/// start the game.
fn install_then_play(
    id: GameId,
    params: LaunchParams,
    missing: EngineMissing,
    fix: Entity<PendingFix>,
    window: &mut Window,
    cx: &mut App,
) {
    let name = missing.core.clone().unwrap_or_else(|| missing.name.clone());
    fix.update(cx, |fix, _| fix.installing = Some(name.clone()));
    notify_installing(&name, window, cx);
    let b = backend(cx);
    let status_id = id.clone();
    let status_label = t_args("ui.engine.installing", &[("engine", &name)]).to_string();
    let task = run(cx, async move {
        let (_guard, cancel) = b.statuses.launch_guard(&status_id);
        b.statuses.context(&status_id, &status_label);
        let prog_statuses = b.statuses.clone();
        let prog_id = status_id.clone();
        let step_statuses = b.statuses.clone();
        let step_id = status_id.clone();
        let ctx = OpContext {
            progress: Arc::new(move |p| prog_statuses.progress(&prog_id, p)),
            step: Arc::new(move |s| step_statuses.context(&step_id, s)),
            cancel,
            ..OpContext::detached()
        };
        let installed = match &missing.core {
            Some(core) => b.install_core(core, &ctx).await?.is_some(),
            None => b
                .install_engine(&missing.engine, None, true, &ctx)
                .await?
                .is_some(),
        };
        anyhow::ensure!(installed, "the install was stopped");
        Ok(())
    });
    window
        .spawn(cx, async move |cx| {
            // Held until the game starts again or the install fails.
            let _fix = fix;
            let result = task.await;
            let _ = cx.update(|window, cx| match result {
                Ok(()) => relaunch(id.clone(), params.clone(), window, cx),
                Err(e) => window.push_notification(
                    Notification::error(format!("{e:#}"))
                        .title(t_args("ui.engine.install_failed", &[("engine", &name)])),
                    cx,
                ),
            });
        })
        .detach();
}

struct MissingBiosBody {
    id: GameId,
    params: LaunchParams,
    missing: BiosMissing,
    fix: Entity<PendingFix>,
    detected: Option<DetectedBiosFolder>,
    pending_engine: Option<String>,
}

impl MissingBiosBody {
    fn new(
        id: GameId,
        params: LaunchParams,
        missing: BiosMissing,
        fix: Entity<PendingFix>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let b = backend(cx);
        let sys_id = missing.system.clone();
        let task = run(cx, async move {
            let (detected, statuses) =
                futures::join!(b.detected_bios_folders(), b.engine_statuses());
            let matching_bios = detected
                .into_iter()
                .find(|d| d.systems.iter().any(|s| s == &sys_id));
            let host = Host::current();
            let has_fp = irori_engines::flatpak::is_available();
            let pending_engine = b
                .system_engine(&sys_id, &statuses)
                .or_else(|| irori_engines::choices_for(&sys_id).into_iter().next())
                .and_then(|choice| {
                    let st = statuses.iter().find(|s| s.manifest.id == choice.engine)?;
                    if st.plays(&choice) {
                        return None;
                    }
                    let auto_ok = st.manifest.downloadable_on(host)
                        || st.manifest.installable_via_flatpak(host, has_fp)
                        || (choice.core.is_some() && st.is_installed());
                    auto_ok.then(|| st.manifest.name.clone())
                });
            Ok((matching_bios, pending_engine))
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok((detected, pending_engine)) = task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.detected = detected;
                this.pending_engine = pending_engine;
                cx.notify();
            });
        })
        .detach();
        Self {
            id,
            params,
            missing,
            fix,
            detected: None,
            pending_engine: None,
        }
    }
}

impl Render for MissingBiosBody {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let info = theme.info;
        let radius = theme.radius;
        let detected = self.detected.clone();
        let pending_engine = self.pending_engine.clone();
        v_flex()
            .gap_3()
            .child(
                div()
                    .text_sm()
                    .child(t_args("ui.engine.bios", &[("system", &self.missing.name)])),
            )
            .child(
                div()
                    .text_sm()
                    .font_family(theme.mono_font_family.clone())
                    .child(self.missing.files.join("\n")),
            )
            .when_some(pending_engine, |col, engine| {
                col.child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .text_xs()
                        .text_color(info)
                        .child(Icon::new(IconName::Download).xsmall())
                        .child(t_args(
                            "ui.engine.bios_then_install",
                            &[("engine", &engine)],
                        )),
                )
            })
            .when_some(detected, |col, det| {
                let id = self.id.clone();
                let params = self.params.clone();
                let sys_id = self.missing.system.clone();
                let fix = self.fix.clone();
                let source = det.label.clone();
                let path = det.path.clone();
                col.child(
                    h_flex()
                        .gap_2()
                        .p_2p5()
                        .rounded(radius)
                        .bg(info.opacity(0.1))
                        .border_1()
                        .border_color(info.opacity(0.35))
                        .items_center()
                        .justify_between()
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_2()
                                .items_center()
                                .child(Icon::new(IconName::FolderSearch).small().text_color(info))
                                .child(
                                    v_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .child(div().text_xs().font_medium().truncate().child(
                                            t_args("ui.engine.bios_found", &[("source", &source)]),
                                        ))
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(muted)
                                                .truncate()
                                                .child(path.display().to_string()),
                                        ),
                                ),
                        )
                        .child(
                            Button::new("bios-use-detected")
                                .primary()
                                .xsmall()
                                .label(t("ui.engine.use_bios_and_play"))
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    apply_bios_folder_then_play(
                                        id.clone(),
                                        sys_id.clone(),
                                        path.clone(),
                                        params.clone(),
                                        fix.clone(),
                                        window,
                                        cx,
                                    );
                                }),
                        ),
                )
            })
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(t("ui.engine.bios_never")),
            )
    }
}

fn open_missing_bios(
    id: GameId,
    params: LaunchParams,
    missing: BiosMissing,
    fix: Entity<PendingFix>,
    window: &mut Window,
    cx: &mut App,
) {
    let width = window.rem_size() * 36.;
    let body = cx.new(|cx| {
        MissingBiosBody::new(
            id.clone(),
            params.clone(),
            missing.clone(),
            fix.clone(),
            window,
            cx,
        )
    });
    window.open_dialog(cx, move |dialog, _, _| {
        let (id, params, fix) = (id.clone(), params.clone(), fix.clone());
        let sys_id_files = missing.system.clone();
        let sys_id_folder = missing.system.clone();
        dialog
            .title(t_args("ui.engine.bios_title", &[("system", &missing.name)]))
            .w(width)
            .child(body.clone())
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("bios-emulators")
                            .ghost()
                            .label(t("ui.engine.open_emulators"))
                            .on_click(|_, window, cx| {
                                window.close_dialog(cx);
                                crate::navigate(crate::Route::Emulators, cx);
                            }),
                    )
                    .child(
                        Button::new("bios-choose-file")
                            .outline()
                            .icon(IconName::File)
                            .label(t("ui.engine.choose_bios_file"))
                            .on_click({
                                let id = id.clone();
                                let params = params.clone();
                                let fix = fix.clone();
                                move |_, window, cx| {
                                    window.close_dialog(cx);
                                    choose_bios_files_then_play(
                                        id.clone(),
                                        sys_id_files.clone(),
                                        params.clone(),
                                        fix.clone(),
                                        window,
                                        cx,
                                    );
                                }
                            }),
                    )
                    .child(
                        Button::new("bios-choose")
                            .primary()
                            .icon(IconName::FolderOpen)
                            .label(t("ui.engine.choose_bios"))
                            .on_click(move |_, window, cx| {
                                window.close_dialog(cx);
                                choose_bios_then_play(
                                    id.clone(),
                                    sys_id_folder.clone(),
                                    params.clone(),
                                    fix.clone(),
                                    window,
                                    cx,
                                );
                            }),
                    ),
            )
    });
}

fn apply_bios_folder_then_play(
    id: GameId,
    system_id: String,
    folder: std::path::PathBuf,
    params: LaunchParams,
    fix: Entity<PendingFix>,
    window: &mut Window,
    cx: &mut App,
) {
    let b = backend(cx);
    let task = run(cx, async move {
        b.set_system_bios_folder(system_id, folder)
            .await
            .map(|_| ())
    });
    window
        .spawn(cx, async move |cx| {
            let result = task.await;
            drop(fix);
            let _ = cx.update(|window, cx| match result {
                Ok(()) => relaunch_after_fix(id.clone(), params.clone(), true, window, cx),
                Err(e) => window.push_notification(
                    Notification::error(format!("{e:#}")).title(t("ui.engine.bios_failed")),
                    cx,
                ),
            });
        })
        .detach();
}

fn choose_bios_files_then_play(
    id: GameId,
    system_id: String,
    params: LaunchParams,
    fix: Entity<PendingFix>,
    window: &mut Window,
    cx: &mut App,
) {
    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: true,
        prompt: Some(t("ui.engine.choose_bios_file")),
    });
    let b = backend(cx);
    window
        .spawn(cx, async move |cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                drop(fix);
                return;
            };
            if paths.is_empty() {
                drop(fix);
                return;
            }
            let Ok(task) = cx.update(|_, cx| {
                run(cx, async move {
                    b.import_system_bios_files(system_id, paths)
                        .await
                        .map(|_| ())
                })
            }) else {
                drop(fix);
                return;
            };
            let result = task.await;
            drop(fix);
            let _ = cx.update(|window, cx| match result {
                Ok(()) => relaunch_after_fix(id.clone(), params.clone(), true, window, cx),
                Err(e) => window.push_notification(
                    Notification::error(format!("{e:#}")).title(t("ui.engine.bios_failed")),
                    cx,
                ),
            });
        })
        .detach();
}

fn choose_bios_then_play(
    id: GameId,
    system_id: String,
    params: LaunchParams,
    fix: Entity<PendingFix>,
    window: &mut Window,
    cx: &mut App,
) {
    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some(t("ui.engine.choose_bios")),
    });
    let b = backend(cx);
    window
        .spawn(cx, async move |cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                drop(fix);
                return;
            };
            let Some(folder) = paths.into_iter().next() else {
                drop(fix);
                return;
            };
            let Ok(task) = cx.update(|_, cx| {
                run(cx, async move {
                    b.set_system_bios_folder(system_id, folder)
                        .await
                        .map(|_| ())
                })
            }) else {
                drop(fix);
                return;
            };
            let result = task.await;
            drop(fix);
            let _ = cx.update(|window, cx| match result {
                Ok(()) => relaunch_after_fix(id.clone(), params.clone(), true, window, cx),
                Err(e) => window.push_notification(
                    Notification::error(format!("{e:#}")).title(t("ui.engine.bios_failed")),
                    cx,
                ),
            });
        })
        .detach();
}
