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
    App, AppContext as _, Context, Entity, ExternalPaths, InteractiveElement as _, IntoElement,
    ParentElement as _, PathPromptOptions, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, div, px,
};
use irori_core::GameId;
use irori_engines::bios::DetectedBiosFolder;
use irori_engines::{BiosMissing, EngineMissing, Host};
use irori_services::LaunchParams;

use super::{PendingFix, relaunch_after_fix};
use irori_ui::i18n::{t, t_args};
use irori_ui::state::{backend, run};
use irori_ui::surface::hairline_color;
use irori_ui::tooltip::{info_tip, plain as plain_tooltip};

struct MissingBiosBody {
    id: GameId,
    params: LaunchParams,
    missing: BiosMissing,
    fix: Entity<PendingFix>,
    detected: Option<DetectedBiosFolder>,
    pending_engine: Option<(String, String)>,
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
                    auto_ok.then(|| (st.manifest.id.clone(), st.manifest.name.clone()))
                });
            Ok((matching_bios, pending_engine))
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok((detected, pending_engine)) = task.await else {
                return;
            };
            if let Err(err) = this.update(cx, |this, cx| {
                this.detected = detected;
                this.pending_engine = pending_engine;
                cx.notify();
            }) {
                tracing::debug!("missing BIOS dialog closed before load: {err:#}");
            }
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
    fn render_dropzone(&self, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (muted, primary, radius, secondary, drop_bg) = (
            theme.muted_foreground,
            theme.primary,
            theme.radius,
            theme.secondary,
            theme.drop_target,
        );
        let hairline = hairline_color(cx);
        let (drop_id, drop_params, drop_sys, drop_fix) = (
            self.id.clone(),
            self.params.clone(),
            self.missing.system.clone(),
            self.fix.clone(),
        );
        v_flex()
            .id("bios-missing-dropzone")
            .debug_selector(|| "bios-missing-dropzone".into())
            .w_full()
            .p_3()
            .gap_1p5()
            .rounded(radius)
            .bg(secondary)
            .border_1()
            .border_color(hairline)
            .drag_over::<ExternalPaths>(move |style, _, _, _| {
                style.border_color(primary).bg(drop_bg)
            })
            .on_drop(move |paths: &ExternalPaths, window, cx| {
                let dropped = paths.paths().to_vec();
                if dropped.is_empty() {
                    return;
                }
                window.close_dialog(cx);
                if dropped.len() == 1
                    && let Some(only) = dropped.first()
                    && only.is_dir()
                {
                    apply_bios_folder_then_play(
                        drop_id.clone(),
                        drop_sys.clone(),
                        only.clone(),
                        drop_params.clone(),
                        drop_fix.clone(),
                        window,
                        cx,
                    );
                } else {
                    import_bios_files_then_play(
                        drop_id.clone(),
                        drop_sys.clone(),
                        dropped,
                        drop_params.clone(),
                        drop_fix.clone(),
                        window,
                        cx,
                    );
                }
            })
            .child(
                div()
                    .text_sm()
                    .font_family(theme.mono_font_family.clone())
                    .child(self.missing.files.join("\n")),
            )
            .child(
                h_flex()
                    .gap_1p5()
                    .items_center()
                    .text_xs()
                    .text_color(muted)
                    .child(Icon::new(IconName::Download).xsmall())
                    .child(t("ui.engine.bios_drop_hint")),
            )
    }

    fn render_footer(
        &self,
        has_detected: bool,
        pending_engine: Option<(String, String)>,
    ) -> DialogFooter {
        let (btn_id, btn_params, btn_fix) =
            (self.id.clone(), self.params.clone(), self.fix.clone());
        let sys_id_files = self.missing.system.clone();
        let sys_id_folder = self.missing.system.clone();
        DialogFooter::new()
            .child(if let Some((engine_id, engine_name)) = pending_engine {
                let (id, params, fix) = (btn_id.clone(), btn_params.clone(), btn_fix.clone());
                Button::new("bios-choose-program")
                    .ghost()
                    .rounded(px(999.))
                    .label(t("ui.engine.choose_program"))
                    .on_click(move |_, window, cx| {
                        window.close_dialog(cx);
                        super::choose_program_then_play(
                            id.clone(),
                            params.clone(),
                            EngineMissing {
                                engine: engine_id.clone(),
                                name: engine_name.clone(),
                                core: None,
                                pinned: None,
                            },
                            fix.clone(),
                            window,
                            cx,
                        );
                    })
            } else {
                Button::new("bios-emulators")
                    .ghost()
                    .rounded(px(999.))
                    .label(t("ui.engine.open_emulators"))
                    .on_click(|_, window, cx| {
                        window.close_dialog(cx);
                        irori_ui::navigate(irori_ui::Route::Emulators, cx);
                    })
            })
            .child(
                Button::new("bios-choose")
                    .outline()
                    .rounded(px(999.))
                    .icon(IconName::FolderOpen)
                    .label(t("ui.engine.choose_bios"))
                    .on_click({
                        let (id, params, fix) =
                            (btn_id.clone(), btn_params.clone(), btn_fix.clone());
                        move |_, window, cx| {
                            window.close_dialog(cx);
                            choose_bios_then_play(
                                id.clone(),
                                sys_id_folder.clone(),
                                params.clone(),
                                fix.clone(),
                                window,
                                cx,
                            );
                        }
                    }),
            )
            .child(
                Button::new("bios-choose-file")
                    .map(|b| {
                        if has_detected {
                            b.outline()
                        } else {
                            b.primary()
                        }
                    })
                    .rounded(px(999.))
                    .icon(IconName::File)
                    .label(t("ui.engine.choose_bios_file"))
                    .on_click(move |_, window, cx| {
                        window.close_dialog(cx);
                        choose_bios_files_then_play(
                            btn_id.clone(),
                            sys_id_files.clone(),
                            btn_params.clone(),
                            btn_fix.clone(),
                            window,
                            cx,
                        );
                    }),
            )
    }
}

impl Render for MissingBiosBody {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (muted, info, radius) = (theme.muted_foreground, theme.info, theme.radius);
        let detected = self.detected.clone();
        let has_detected = detected.is_some();
        let pending_engine = self.pending_engine.clone();

        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .child(t_args("ui.engine.bios", &[("system", &self.missing.name)])),
                    )
                    .when_some(pending_engine.as_ref(), |row, (_, engine)| {
                        let tip: SharedString =
                            t_args("ui.engine.bios_then_install", &[("engine", engine)]);
                        row.child(
                            h_flex()
                                .id("bios-pending-engine-chip")
                                .flex_shrink_0()
                                .gap_1()
                                .px_2()
                                .py_0p5()
                                .rounded_full()
                                .bg(info.opacity(0.14))
                                .border_1()
                                .border_color(info.opacity(0.35))
                                .items_center()
                                .text_xs()
                                .font_semibold()
                                .text_color(info)
                                .tooltip(move |w, cx| plain_tooltip(tip.clone(), w, cx))
                                .child(Icon::new(IconName::Download).xsmall())
                                .child(format!("+ {engine}")),
                        )
                    }),
            )
            .child(self.render_dropzone(cx))
            .when_some(detected, |col, det| {
                let (id, params, sys_id, fix) = (
                    self.id.clone(),
                    self.params.clone(),
                    self.missing.system.clone(),
                    self.fix.clone(),
                );
                let (source, path) = (det.label.clone(), det.path.clone());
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
                                .rounded(px(999.))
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
            .child(self.render_footer(has_detected, pending_engine))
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
    let title = t_args("ui.engine.bios_title", &[("system", &missing.name)]);
    irori_ui::components::open_dialog(window, cx, move |dialog, _, cx| {
        let header = h_flex()
            .items_center()
            .gap_2()
            .child(title.clone())
            .child(info_tip("bios-never-tip", t("ui.engine.bios_never"), cx));
        dialog.title(header).w(width).child(body.clone())
    });
}

fn import_bios_files_then_play(
    id: GameId,
    system_id: String,
    paths: Vec<std::path::PathBuf>,
    params: LaunchParams,
    fix: Entity<PendingFix>,
    window: &mut Window,
    cx: &mut App,
) {
    if paths.is_empty() {
        drop(fix);
        return;
    }
    let b = backend(cx);
    let task = run(cx, async move {
        b.import_system_bios_files(system_id, paths)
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
