//! Inline BIOS management actions and status rows for the Add game dialog.

use gpui_kit::ClickEvent;
use gpui_kit::component::Size;
use irori_ui::components::{CapsuleBtn, PillTone};
use irori_ui::theme::UiColors;

use crate::dialogs::{CapsuleBtnExt as _, icon_btn, muted_xs, outline_btn, primary_btn};

use super::helpers::{hero_card, set_input};
use super::*;

fn xs_btn(
    id: &'static str,
    lbl: SharedString,
    ic: IconName,
    cb: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> CapsuleBtn {
    outline_btn(id, lbl, cb)
        .with_size(Size::XSmall)
        .with_icon(ic)
}

fn xs_icon(
    id: &'static str,
    ic: IconName,
    tip: SharedString,
    cb: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> CapsuleBtn {
    icon_btn(id, ic, tip, cb)
        .with_size(Size::XSmall)
        .with_compact()
}

fn format_bios_files(status: &SystemBios, state: FileState) -> String {
    status
        .files
        .iter()
        .filter(|f| f.state == state)
        .take(3)
        .map(|f| match &f.region {
            Some(r) => format!("{} ({r})", f.name),
            None => f.name.clone(),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

impl SideloadDialog {
    pub(super) fn load_bios(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            Ok(futures::join!(b.bios_statuses(), b.engine_statuses()))
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok((bios, engines)) = task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.s.bios = bios.into_iter().map(|s| (s.system.clone(), s)).collect();
                this.s.engine_statuses = engines;
                cx.notify();
            });
        })
        .detach();
    }

    fn run_bios_update<T: Send + 'static>(
        &mut self,
        task: irori_ui::state::BackendTask<anyhow::Result<T>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| match task.await {
            Ok(_) => {
                let _ = this.update_in(cx, |this, w, cx| {
                    this.load_bios(w, cx);
                    cx.notify();
                });
            }
            Err(e) => {
                let _ = this.update(cx, |this, cx| this.set_error(format!("{e:#}").into(), cx));
            }
        })
        .detach();
    }

    fn pick_bios_files(&mut self, system_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(t("library.sideload.bios.add_file")),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = prompt.await else {
                return;
            };
            if paths.is_empty() {
                return;
            }
            let _ = this.update_in(cx, |this, w, cx| {
                let b = backend(cx);
                let task = irori_ui::run(cx, async move {
                    b.import_system_bios_files(system_id, paths).await
                });
                this.run_bios_update(task, w, cx);
            });
        })
        .detach();
    }

    fn handle_bios_drop(
        &mut self,
        system_id: String,
        dropped: &[PathBuf],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = backend(cx);
        if dropped.len() == 1 && dropped[0].is_dir() {
            let dir = dropped[0].clone();
            let task = irori_ui::run(
                cx,
                async move { b.set_system_bios_folder(system_id, dir).await },
            );
            self.run_bios_update(task, window, cx);
        } else {
            let files: Vec<PathBuf> = dropped.iter().filter(|p| p.is_file()).cloned().collect();
            if !files.is_empty() {
                let task = irori_ui::run(cx, async move {
                    b.import_system_bios_files(system_id, files).await
                });
                self.run_bios_update(task, window, cx);
            }
        }
    }

    fn clear_bios_folder(
        &mut self,
        system_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = backend(cx);
        let task = irori_ui::run(
            cx,
            async move { b.clear_system_bios_folder(&system_id).await },
        );
        self.run_bios_update(task, window, cx);
    }

    fn pick_bios_folder(&mut self, system_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = crate::dialogs::pick_path(true, t("library.sideload.bios.choose"), cx);
        cx.spawn_in(window, async move |this, cx| {
            let Some(path) = prompt.await else { return };
            let _ = this.update_in(cx, |this, w, cx| {
                let b = backend(cx);
                let task = irori_ui::run(cx, async move {
                    b.set_system_bios_folder(system_id, path).await
                });
                this.run_bios_update(task, w, cx);
            });
        })
        .detach();
    }

    pub(super) fn render_bios_row(
        &self,
        sys: &'static irori_engines::System,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let (c, drop_bg) = (UiColors::of(cx), cx.theme().drop_target);
        let app = backend(cx).settings.app();
        let own = app
            .system_bios_folders
            .get(&sys.id)
            .filter(|s| !s.trim().is_empty())
            .cloned();
        let has_own = own.is_some();
        let folder = own.unwrap_or_else(|| app.bios_folder.clone());
        let has_folder = !folder.trim().is_empty();
        let bios_path = PathBuf::from(&folder);

        let (icon, color, status_text) = match self.s.bios.get(&sys.id) {
            Some(st) => match st.state {
                SystemState::Ready => (
                    IconName::CircleCheck,
                    c.success,
                    t("library.sideload.bios.ready"),
                ),
                SystemState::Missing => (
                    IconName::TriangleAlert,
                    c.warning,
                    t_args(
                        "library.sideload.bios.missing",
                        &[("files", &format_bios_files(st, FileState::Missing))],
                    ),
                ),
                SystemState::Unrecognized => (
                    IconName::TriangleAlert,
                    c.warning,
                    t_args(
                        "library.sideload.bios.unrecognized",
                        &[("files", &format_bios_files(st, FileState::Unrecognized))],
                    ),
                ),
                SystemState::Optional => (
                    IconName::Info,
                    c.muted,
                    t_args(
                        "library.sideload.bios.optional",
                        &[("files", &format_bios_files(st, FileState::Missing))],
                    ),
                ),
            },
            None => {
                let names = sys
                    .bios
                    .files
                    .iter()
                    .take(3)
                    .map(|f| f.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                (
                    IconName::Cpu,
                    c.muted,
                    t_args("library.sideload.bios.checking", &[("files", &names)]),
                )
            }
        };
        let folder_line: SharedString = if has_folder {
            folder.into()
        } else {
            t("library.sideload.bios.not_chosen")
        };
        let (id_drop, id_clear, id_files, id_pick) = (
            sys.id.clone(),
            sys.id.clone(),
            sys.id.clone(),
            sys.id.clone(),
        );

        let left = v_flex()
            .flex_1()
            .min_w_0()
            .gap_0p5()
            .child(
                h_flex()
                    .gap_1p5()
                    .items_center()
                    .min_w_0()
                    .child(Icon::new(icon).xsmall().text_color(color).flex_shrink_0())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .font_medium()
                            .text_color(if color == c.muted { c.fg } else { color })
                            .truncate()
                            .child(status_text),
                    ),
            )
            .child(muted_xs(folder_line, cx).truncate());
        let actions = h_flex()
            .flex_shrink_0()
            .gap_1p5()
            .items_center()
            .when(has_folder, |r| {
                r.child(xs_icon(
                    "sideload-open-bios-folder",
                    IconName::ExternalLink,
                    t("library.sideload.bios.open_folder"),
                    move |_, _, cx| cx.reveal_path(&bios_path),
                ))
            })
            .when(has_own, |r| {
                r.child(xs_icon(
                    "sideload-clear-bios-folder",
                    IconName::X,
                    t("library.sideload.bios.clear_folder"),
                    cx.listener(move |t, _, w, cx| t.clear_bios_folder(id_clear.clone(), w, cx)),
                ))
            })
            .child(xs_btn(
                "sideload-add-bios-file",
                t("library.sideload.bios.add_file"),
                IconName::File,
                cx.listener(move |t, _, w, cx| t.pick_bios_files(id_files.clone(), w, cx)),
            ))
            .child(xs_btn(
                "sideload-choose-bios",
                t("library.sideload.bios.choose"),
                IconName::FolderOpen,
                cx.listener(move |t, _, w, cx| t.pick_bios_folder(id_pick.clone(), w, cx)),
            ));

        h_flex()
            .id("sideload-bios-card")
            .w_full()
            .px_3()
            .py_2()
            .gap_3()
            .items_center()
            .justify_between()
            .rounded(rems(0.75))
            .bg(c.secondary.opacity(0.35))
            .border_1()
            .border_color(if color == c.warning {
                c.warning.opacity(0.45)
            } else {
                c.hairline
            })
            .drag_over::<ExternalPaths>(move |s, _, _, _| s.border_color(c.primary).bg(drop_bg))
            .on_drop(cx.listener(move |t, paths: &ExternalPaths, w, cx| {
                t.handle_bios_drop(id_drop.clone(), paths.paths(), w, cx)
            }))
            .child(left)
            .child(actions)
            .into_any_element()
    }

    pub(super) fn register_detected_emulator(
        &mut self,
        manifest: std::sync::Arc<irori_engines::EngineManifest>,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (b, engine_id, engine_name) = (backend(cx), manifest.id.clone(), manifest.name.clone());
        let selected_sys = self.selected_rom_system(cx);
        let had_ready = selected_sys.as_deref().is_some_and(|sys| {
            irori_engines::choices_for(sys).iter().any(|c| {
                self.s
                    .engine_statuses
                    .iter()
                    .any(|st| st.manifest.id == c.engine && st.plays(c))
            })
        });
        let suggested = super::helpers::title_from_executable(&path);
        let task = irori_ui::run(cx, async move {
            b.set_engine_program(&engine_id, Some(path)).await?;
            b.set_engine_default(&engine_id, "custom").await?;
            if !had_ready
                && let Some(sys_id) = selected_sys
                && manifest.systems.iter().any(|s| s == &sys_id)
            {
                b.set_system_engine(
                    &sys_id,
                    Some(&irori_engines::EngineRef {
                        engine: engine_id,
                        core: None,
                    }),
                );
            }
            Ok(())
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, w, cx| match result {
                Ok(()) => {
                    set_input(&this.executable, String::new(), w, cx);
                    if suggested
                        .as_deref()
                        .is_some_and(|s| text(&this.title, cx).eq_ignore_ascii_case(s))
                    {
                        set_input(&this.title, String::new(), w, cx);
                    }
                    this.error = None;
                    this.load_bios(w, cx);
                    irori_ui::toast::Toast::success(t_args(
                        "library.sideload.emulator_exe_registered",
                        &[("engine", &engine_name)],
                    ))
                    .push(w, cx);
                    cx.notify();
                }
                Err(e) => irori_ui::toast::notify_error(
                    t_args(
                        "library.sideload.emulator_exe_register_failed",
                        &[("engine", &engine_name)],
                    ),
                    &e,
                    w,
                    cx,
                ),
            });
        })
        .detach();
    }

    pub(super) fn render_emulator_exe_warning(
        &self,
        manifest: std::sync::Arc<irori_engines::EngineManifest>,
        path: PathBuf,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let name = manifest.name.clone();
        let reg = primary_btn(
            "sideload-register-emulator",
            t_args(
                "library.sideload.emulator_exe_register",
                &[("engine", &name)],
            ),
            cx.listener(move |t, _, w, cx| {
                t.register_detected_emulator(manifest.clone(), path.clone(), w, cx)
            }),
        )
        .with_debug("sideload-register-emulator")
        .with_size(Size::XSmall)
        .with_icon(IconName::FolderOpen);
        let mut card = hero_card(
            "sideload-emulator-exe-warning",
            IconName::TriangleAlert,
            PillTone::Warning,
            t("library.sideload.emulator_exe_warning_title"),
            t_args(
                "library.sideload.emulator_exe_warning_body",
                &[("engine", &name)],
            ),
        );
        card.actions.push(reg.into_any_element());
        card.into_any_element()
    }
}
