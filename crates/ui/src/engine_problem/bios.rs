//! Missing BIOS prompt and folder/file pickers launched from
//! [`super::resolve`].

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, PathPromptOptions,
    Render, Styled as _, Window, div,
};
use irori_core::GameId;
use irori_engines::bios::DetectedBiosFolder;
use irori_engines::{BiosMissing, Host};
use irori_services::LaunchParams;

use super::{PendingFix, relaunch_after_fix};
use crate::i18n::{t, t_args};
use crate::state::{backend, run};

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

pub(super) fn open_missing_bios(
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
