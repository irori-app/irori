//! Focused BIOS folders dialog: lets the user save a dedicated BIOS folder
//! or import individual BIOS files per console (starting with consoles whose
//! emulators are already installed), apply auto-detected BIOS folders in one
//! click, or point at one optional shared BIOS folder for everything.

use std::collections::HashMap;
use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, ExternalPaths, InteractiveElement as _,
    IntoElement, ParentElement as _, PathPromptOptions, Render, SharedString, Styled as _,
    Subscription, Window, div, rems,
};
use irori_engines::bios::{DetectedBiosFolder, SystemBios, SystemState};
use irori_engines::systems;
use irori_services::EngineStatus;
use irori_ui::components::SystemLogo;
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use super::ops::engine_ops;
use super::{SHOWCASE_ORDER, bios_line, muted_xs, system_monogram};
use crate::common::notify_error;

fn eid(prefix: &str, id: &str) -> ElementId {
    ElementId::Name(format!("{prefix}-{id}").into())
}

/// Open the BIOS folders manager modal.
pub(crate) fn open_bios_dialog(window: &mut Window, cx: &mut App) {
    crate::i18n::register();
    let dialog = cx.new(|cx| BiosDialog::new(window, cx));
    let width =
        (window.rem_size() * 48.).min(window.viewport_size().width - window.rem_size() * 4.);
    window.open_dialog(cx, move |d, _, _| {
        let close = Button::new("bios-dialog-close")
            .outline()
            .label(t("manage.emulators.close"))
            .on_click(|_, window, cx| window.close_dialog(cx));
        d.title(t("manage.emulators.bios.dialog_title"))
            .width(width)
            .child(dialog.clone())
            .footer(DialogFooter::new().child(close))
    });
}

struct BiosDialog {
    statuses: Option<Vec<EngineStatus>>,
    bios: HashMap<String, SystemBios>,
    detected: Vec<DetectedBiosFolder>,
    busy: Option<String>,
    _subscriptions: Vec<Subscription>,
}

impl BiosDialog {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let ops = engine_ops(cx);
        let settings = models(cx).settings.clone();
        let subscriptions = vec![
            cx.observe_in(&ops, window, |this, _, window, cx| this.load(window, cx)),
            cx.observe_in(&settings, window, |this, _, window, cx| {
                this.load(window, cx)
            }),
        ];
        let mut this = Self {
            statuses: None,
            bios: HashMap::new(),
            detected: Vec::new(),
            busy: None,
            _subscriptions: subscriptions,
        };
        this.load(window, cx);
        this
    }

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            let (statuses, bios, detected) = futures::join!(
                b.engine_statuses(),
                b.bios_statuses(),
                b.detected_bios_folders(),
            );
            Ok((statuses, bios, detected))
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok((statuses, bios, detected)) = task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.statuses = Some(statuses);
                this.bios = bios.into_iter().map(|b| (b.system.clone(), b)).collect();
                this.detected = detected;
                cx.notify();
            });
        })
        .detach();
    }

    fn run_bios_op(
        &mut self,
        busy_key: String,
        window: &mut Window,
        cx: &mut Context<Self>,
        work: impl std::future::Future<Output = anyhow::Result<irori_engines::bios::BiosIndex>>
        + Send
        + 'static,
    ) {
        self.busy = Some(busy_key);
        cx.notify();
        let task = irori_ui::run(cx, work);
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = None;
                match res {
                    Ok(_) => this.load(window, cx),
                    Err(e) => {
                        notify_error(t("manage.emulators.folders.scan_failed"), &e, window, cx)
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn apply_detected(
        &mut self,
        detected: DetectedBiosFolder,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = backend(cx);
        let path = detected.path;
        if detected.systems.len() == 1
            && let Some(sys_id) = detected.systems.into_iter().next()
        {
            let key = sys_id.clone();
            self.run_bios_op(key, window, cx, async move {
                b.set_system_bios_folder(sys_id, path).await
            });
        } else {
            self.run_bios_op("shared".into(), window, cx, async move {
                b.set_bios_folder(path).await
            });
        }
    }

    fn pick_shared_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t("manage.emulators.bios.choose")),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = prompt.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                let b = backend(cx);
                this.run_bios_op("shared".into(), window, cx, async move {
                    b.set_bios_folder(path).await
                });
            });
        })
        .detach();
    }

    fn clear_shared_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        self.run_bios_op("shared".into(), window, cx, async move {
            b.clear_bios_folder().await
        });
    }

    fn pick_system_folder(
        &mut self,
        system_id: String,
        system_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t_args(
                "manage.emulators.bios.choose_for_system",
                &[("system", &system_name)],
            )),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = prompt.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                let b = backend(cx);
                let key = system_id.clone();
                let id = system_id.clone();
                this.run_bios_op(key, window, cx, async move {
                    b.set_system_bios_folder(id, path).await
                });
            });
        })
        .detach();
    }

    fn pick_system_files(
        &mut self,
        system_id: String,
        system_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(t_args(
                "manage.emulators.bios.choose_file_for_system",
                &[("system", &system_name)],
            )),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = prompt.await else {
                return;
            };
            if paths.is_empty() {
                return;
            }
            let _ = this.update_in(cx, |this, window, cx| {
                let b = backend(cx);
                let key = system_id.clone();
                let id = system_id.clone();
                this.run_bios_op(key, window, cx, async move {
                    b.import_system_bios_files(id, paths).await
                });
            });
        })
        .detach();
    }

    fn handle_system_drop(
        &mut self,
        system_id: String,
        dropped: &[PathBuf],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if dropped.is_empty() || self.busy.is_some() {
            return;
        }
        let b = backend(cx);
        let key = system_id.clone();
        if dropped.len() == 1 && dropped[0].is_dir() {
            let dir = dropped[0].clone();
            self.run_bios_op(key, window, cx, async move {
                b.set_system_bios_folder(system_id, dir).await
            });
        } else {
            let files: Vec<PathBuf> = dropped.iter().filter(|p| p.is_file()).cloned().collect();
            if files.is_empty() {
                return;
            }
            self.run_bios_op(key, window, cx, async move {
                b.import_system_bios_files(system_id, files).await
            });
        }
    }

    fn clear_system_folder(
        &mut self,
        system_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = backend(cx);
        let key = system_id.clone();
        self.run_bios_op(key, window, cx, async move {
            b.clear_system_bios_folder(&system_id).await
        });
    }

    fn system_installed(sys_id: &str, statuses: &[EngineStatus], cx: &App) -> bool {
        let chosen = backend(cx).system_engine(sys_id, statuses);
        let custom_installed = statuses.iter().any(|st| {
            st.manifest.custom
                && st.is_installed()
                && st.manifest.systems.iter().any(|s| s == sys_id)
        });
        custom_installed
            || irori_engines::choices_for(sys_id)
                .iter()
                .chain(chosen.iter())
                .any(|c| {
                    statuses.iter().any(|st| {
                        st.manifest.id == c.engine
                            && st.is_installed()
                            && c.core.as_deref().is_none_or(|core| st.has_core(core))
                    })
                })
    }

    fn render_system_row(
        &self,
        sys: &'static systems::System,
        installed: bool,
        saved_folder: Option<&str>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (border, radius, bg, secondary, muted, warning, primary, drop_bg) = (
            theme.border,
            theme.radius,
            theme.background,
            theme.secondary,
            theme.muted_foreground,
            theme.warning,
            theme.primary,
            theme.drop_target,
        );
        let status = self.bios.get(&sys.id);
        let state = status.map(|b| b.state).unwrap_or(SystemState::Missing);
        let bios_detail = status.and_then(bios_line);
        let is_missing_required = matches!(state, SystemState::Missing | SystemState::Unrecognized);
        let has_saved = saved_folder.is_some_and(|s| !s.trim().is_empty());
        let saved_path = saved_folder
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from);
        let is_busy = self.busy.as_deref() == Some(sys.id.as_str());

        let status_tag = match state {
            SystemState::Ready => Tag::success()
                .xsmall()
                .child(t("manage.emulators.bios.ready")),
            SystemState::Missing => Tag::warning()
                .xsmall()
                .child(t("manage.emulators.platform.missing_bios")),
            SystemState::Unrecognized => Tag::warning()
                .xsmall()
                .child(t("manage.emulators.bios.tag_unverified")),
            SystemState::Optional => Tag::secondary()
                .xsmall()
                .child(t("manage.emulators.bios.tag_optional")),
        };

        let logo = SystemLogo::of(&sys.id, rems(4.25), rems(1.85))
            .map(IntoElement::into_any_element)
            .unwrap_or_else(|| system_monogram(&sys.short, true, cx).into_any_element());
        let logo_box = div()
            .w(rems(5.0))
            .h(rems(2.5))
            .px_1p5()
            .rounded(radius)
            .bg(secondary)
            .border_1()
            .border_color(border)
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .child(logo);

        let folder_subtitle: Option<(bool, SharedString)> = match (saved_folder, state) {
            (Some(dir), SystemState::Ready) if !dir.trim().is_empty() => {
                Some((false, SharedString::from(dir.to_string())))
            }
            (Some(dir), _) if !dir.trim().is_empty() => {
                let extra = bios_detail
                    .as_ref()
                    .map(|(_, line)| format!("{dir} · {line}"))
                    .unwrap_or_else(|| dir.to_string());
                Some((is_missing_required, SharedString::from(extra)))
            }
            (_, SystemState::Ready) => Some((false, t("manage.emulators.bios.using_shared"))),
            _ => bios_detail,
        };

        let file_id = sys.id.clone();
        let file_name = sys.name.clone();
        let choose_id = sys.id.clone();
        let choose_name = sys.name.clone();
        let clear_id = sys.id.clone();
        let drop_id = sys.id.clone();
        let choose_label = if has_saved {
            t("manage.emulators.bios.change_folder")
        } else {
            t("manage.emulators.bios.folder_short")
        };

        let file_btn = Button::new(eid("bios-file-sys", &sys.id))
            .xsmall()
            .icon(IconName::File)
            .label(t("manage.emulators.bios.add_file"))
            .loading(is_busy)
            .disabled(self.busy.is_some())
            .on_click(cx.listener(move |this, _, window, cx| {
                this.pick_system_files(file_id.clone(), file_name.clone(), window, cx)
            }));
        let file_btn = if installed && is_missing_required && !has_saved {
            file_btn.primary()
        } else {
            file_btn.outline()
        };

        let folder_btn = Button::new(eid("bios-choose-sys", &sys.id))
            .outline()
            .xsmall()
            .icon(IconName::FolderOpen)
            .label(choose_label)
            .disabled(self.busy.is_some())
            .on_click(cx.listener(move |this, _, window, cx| {
                this.pick_system_folder(choose_id.clone(), choose_name.clone(), window, cx)
            }));

        h_flex()
            .id(eid("bios-row", &sys.id))
            .w_full()
            .px_3()
            .py_2p5()
            .gap_3()
            .items_center()
            .justify_between()
            .rounded(radius)
            .bg(bg)
            .border_1()
            .border_color(if installed && is_missing_required {
                warning.opacity(0.45)
            } else {
                border
            })
            .drag_over::<ExternalPaths>(move |style, _, _, _| {
                style.border_color(primary).bg(drop_bg)
            })
            .on_drop(cx.listener(move |this, paths: &ExternalPaths, window, cx| {
                this.handle_system_drop(drop_id.clone(), paths.paths(), window, cx)
            }))
            .child(logo_box)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .flex_wrap()
                            .child(div().text_sm().font_semibold().child(sys.name.clone()))
                            .child(status_tag),
                    )
                    .when_some(folder_subtitle, |col, (is_warn, text)| {
                        col.child(
                            div()
                                .text_xs()
                                .truncate()
                                .text_color(if is_warn { warning } else { muted })
                                .child(text),
                        )
                    }),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .gap_1p5()
                    .items_center()
                    .when_some(saved_path, |row, dir| {
                        row.child(
                            Button::new(eid("bios-open-sys", &sys.id))
                                .ghost()
                                .xsmall()
                                .compact()
                                .icon(IconName::ExternalLink)
                                .tooltip(t("manage.emulators.bios.open_folder"))
                                .on_click(move |_, _, cx| cx.reveal_path(&dir)),
                        )
                        .child(
                            Button::new(eid("bios-clear-sys", &sys.id))
                                .ghost()
                                .xsmall()
                                .compact()
                                .icon(IconName::X)
                                .tooltip(t("manage.emulators.bios.clear_folder"))
                                .disabled(self.busy.is_some())
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.clear_system_folder(clear_id.clone(), window, cx)
                                })),
                        )
                    })
                    .child(file_btn)
                    .child(folder_btn),
            )
            .into_any_element()
    }
}

impl Render for BiosDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(statuses) = self.statuses.as_ref() else {
            return h_flex()
                .py_8()
                .justify_center()
                .child(Spinner::new())
                .into_any_element();
        };
        let theme = cx.theme();
        let (border, radius, secondary, muted, info) = (
            theme.border,
            theme.radius,
            theme.secondary.opacity(0.35),
            theme.muted_foreground,
            theme.info,
        );
        let app = backend(cx).settings.app();
        let shared_folder = app.bios_folder.clone();
        let has_shared = !shared_folder.trim().is_empty();
        let shared_path = has_shared.then(|| PathBuf::from(&shared_folder));
        let per_system = app.system_bios_folders.clone();
        let shared_busy = self.busy.as_deref() == Some("shared");

        let detected_cards: Vec<AnyElement> = self
            .detected
            .iter()
            .enumerate()
            .map(|(ix, det)| {
                let sys_names: Vec<String> = det
                    .systems
                    .iter()
                    .take(4)
                    .map(|id| {
                        systems::get(id)
                            .map(|s| s.short.clone())
                            .unwrap_or_else(|| id.clone())
                    })
                    .collect();
                let summary = t_args(
                    "manage.emulators.bios.detected_found",
                    &[("source", &det.label), ("systems", &sys_names.join(", "))],
                );
                let det_clone = det.clone();
                h_flex()
                    .w_full()
                    .px_3()
                    .py_2()
                    .gap_3()
                    .items_center()
                    .justify_between()
                    .rounded(radius)
                    .bg(info.opacity(0.1))
                    .border_1()
                    .border_color(info.opacity(0.35))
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
                                    .gap_0p5()
                                    .child(div().text_xs().font_medium().truncate().child(summary))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(muted)
                                            .truncate()
                                            .child(det.path.display().to_string()),
                                    ),
                            ),
                    )
                    .child(
                        Button::new(ElementId::Name(format!("bios-use-detected-{ix}").into()))
                            .primary()
                            .xsmall()
                            .label(t("manage.emulators.bios.use_detected"))
                            .disabled(self.busy.is_some())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.apply_detected(det_clone.clone(), window, cx)
                            })),
                    )
                    .into_any_element()
            })
            .collect();

        let shared_card = h_flex()
            .w_full()
            .px_3()
            .py_2p5()
            .gap_3()
            .items_center()
            .justify_between()
            .rounded(radius)
            .bg(secondary)
            .border_1()
            .border_color(border)
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2p5()
                    .items_center()
                    .child(Icon::new(IconName::Cpu).small().text_color(muted))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .child(t("manage.emulators.bios.shared_title")),
                            )
                            .child(div().text_xs().text_color(muted).truncate().child(
                                if has_shared {
                                    SharedString::from(shared_folder)
                                } else {
                                    t("manage.emulators.bios.shared_hint")
                                },
                            )),
                    ),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .gap_1p5()
                    .items_center()
                    .when_some(shared_path, |row, dir| {
                        row.child(
                            Button::new("bios-open-shared")
                                .ghost()
                                .xsmall()
                                .compact()
                                .icon(IconName::ExternalLink)
                                .tooltip(t("manage.emulators.bios.open_folder"))
                                .on_click(move |_, _, cx| cx.reveal_path(&dir)),
                        )
                        .child(
                            Button::new("bios-clear-shared")
                                .ghost()
                                .xsmall()
                                .compact()
                                .icon(IconName::X)
                                .tooltip(t("manage.emulators.bios.clear_folder"))
                                .disabled(self.busy.is_some())
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.clear_shared_folder(window, cx)
                                })),
                        )
                    })
                    .child(
                        Button::new("bios-choose-shared")
                            .outline()
                            .xsmall()
                            .icon(IconName::FolderOpen)
                            .label(if has_shared {
                                t("manage.emulators.bios.change_folder")
                            } else {
                                t("manage.emulators.bios.choose")
                            })
                            .loading(shared_busy)
                            .disabled(self.busy.is_some())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.pick_shared_folder(window, cx)
                            })),
                    ),
            );

        let showcase_rank = |id: &str| {
            SHOWCASE_ORDER
                .iter()
                .position(|s| *s == id)
                .unwrap_or(usize::MAX)
        };
        let mut installed_systems: Vec<&'static systems::System> = Vec::new();
        let mut other_systems: Vec<&'static systems::System> = Vec::new();
        for sys in systems::all() {
            if sys.bios.files.is_empty() {
                continue;
            }
            if Self::system_installed(&sys.id, statuses, cx) {
                installed_systems.push(sys);
            } else {
                other_systems.push(sys);
            }
        }
        irori_core::util::sort_by_key(&mut installed_systems, |sys| {
            let needs_bios = self.bios.get(&sys.id).is_some_and(|b| {
                matches!(b.state, SystemState::Missing | SystemState::Unrecognized)
            });
            (!needs_bios, showcase_rank(&sys.id))
        });
        irori_core::util::sort_by_key(&mut other_systems, |sys| {
            let has_own = per_system
                .get(&sys.id)
                .is_some_and(|s| !s.trim().is_empty());
            (!has_own, showcase_rank(&sys.id))
        });

        let installed_rows: Vec<AnyElement> = installed_systems
            .iter()
            .map(|sys| {
                self.render_system_row(sys, true, per_system.get(&sys.id).map(String::as_str), cx)
            })
            .collect();
        let other_rows: Vec<AnyElement> = other_systems
            .iter()
            .map(|sys| {
                self.render_system_row(sys, false, per_system.get(&sys.id).map(String::as_str), cx)
            })
            .collect();

        let systems = v_flex()
            .id("bios-systems-scroll")
            .size_full()
            .overflow_y_scrollbar()
            .pr_3()
            .gap_3()
            .child(
                v_flex()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(muted)
                            .child(t("manage.emulators.bios.section_installed")),
                    )
                    .when(installed_rows.is_empty(), |col| {
                        col.child(muted_xs(t("manage.emulators.bios.none_installed"), cx))
                    })
                    .children(installed_rows),
            )
            .when(!other_rows.is_empty(), |col| {
                col.child(
                    v_flex()
                        .debug_selector(|| "bios-systems-other".into())
                        .gap_2()
                        .pt_1()
                        .child(
                            div()
                                .text_xs()
                                .font_semibold()
                                .text_color(muted)
                                .child(t("manage.emulators.bios.section_other")),
                        )
                        .children(other_rows),
                )
            });

        v_flex()
            .id("bios-dialog")
            .debug_selector(|| "bios-dialog".into())
            .w_full()
            .gap_3()
            .child(muted_xs(t("manage.emulators.bios.description"), cx))
            .children(detected_cards)
            .child(shared_card)
            .child(
                // Keep `max_h` outside `overflow_y_scrollbar()`: `Scrollable`
                // retains `max_size` on its inner content element, which caps
                // content height to the viewport and disables vertical scroll.
                v_flex()
                    .debug_selector(|| "bios-systems-viewport".into())
                    .w_full()
                    .max_h(rems(25.))
                    .child(
                        v_flex()
                            .flex_1()
                            .w_full()
                            .overflow_hidden()
                            .child(div().flex_1().w_full().overflow_hidden().child(systems)),
                    ),
            )
            .into_any_element()
    }
}
