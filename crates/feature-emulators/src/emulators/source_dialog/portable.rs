//! `Portable` tab of [`AddSourceDialog`]: unified 1-click folder picker that
//! auto-detects either a single portable emulator folder (filling emulator,
//! executable, and protected paths automatically) or a multi-emulator root
//! folder such as `D:\Emulators` (Issue #708) with `Adopt all`.

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::IndexPath;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, IntoElement, ParentElement as _, PathPromptOptions, Styled as _,
    Window, div, rems,
};
use irori_engines::Host;
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::hairline_color;

use super::super::custom::capsule_text_input;
use super::super::ui::{neutral_pill, semantic_pill};
use super::{AddSourceDialog, FieldError};
use crate::common::{PILL, capsule_select, muted_xs, notify_error, notify_success};

impl AddSourceDialog {
    pub(super) fn selected_portable_engine_id(&self, cx: &App) -> Option<String> {
        self.portable_engine
            .read(cx)
            .selected_value()
            .map(|v| v.to_string())
    }

    fn select_portable_engine(
        &mut self,
        engine_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(ix) = self
            .portable_choices
            .iter()
            .position(|c| c.id.as_ref() == engine_id)
        {
            self.portable_engine.update(cx, |s, cx| {
                s.set_selected_index(Some(IndexPath::default().row(ix)), window, cx);
            });
        }
    }

    fn pick_portable_dir(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t("manage.emulators.source.portable.choose_folder")),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(dir) = paths.into_iter().next() else {
                return;
            };
            if let Err(err) = this.update_in(cx, |this, window, cx| {
                this.portable_error = None;
                this.portable_dir.update(cx, |s, cx| {
                    s.set_value(dir.display().to_string(), window, cx)
                });
                this.inspect_selected_portable_dir(window, cx);
            }) {
                tracing::debug!("portable dialog closed before dir pick: {err:#}");
            }
        })
        .detach();
    }

    fn pick_portable_program(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: cfg!(target_os = "macos"),
            multiple: false,
            prompt: Some(t("manage.emulators.custom.choose_program")),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            if let Err(err) = this.update_in(cx, |this, window, cx| {
                this.portable_error = None;
                this.portable_program.update(cx, |s, cx| {
                    s.set_value(path.display().to_string(), window, cx)
                });
                cx.notify();
            }) {
                tracing::debug!("portable dialog closed before program pick: {err:#}");
            }
        })
        .detach();
    }

    fn inspect_selected_portable_dir(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dir = PathBuf::from(self.portable_dir.read(cx).value().trim());
        if !dir.is_dir() {
            self.detected_multi.clear();
            self.scan_portable_dir(window, cx);
            return;
        }
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { Ok(b.inspect_portable_path(dir).await) });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(found) = task.await else {
                return;
            };
            if let Err(err) = this.update_in(cx, |this, window, cx| {
                if found.len() >= 2 {
                    this.detected_multi = found;
                    this.detected_protected.clear();
                } else if let Some(single) = found.into_iter().next() {
                    this.detected_multi.clear();
                    this.select_portable_engine(&single.engine_id, window, cx);
                    this.portable_program.update(cx, |s, cx| {
                        s.set_value(single.program.display().to_string(), window, cx)
                    });
                    this.detected_protected = single.existing_protected;
                } else {
                    this.detected_multi.clear();
                    this.scan_portable_dir(window, cx);
                }
                cx.notify();
            }) {
                tracing::debug!("portable dialog closed before folder inspect: {err:#}");
            }
        })
        .detach();
    }

    pub(super) fn scan_portable_dir(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dir = PathBuf::from(self.portable_dir.read(cx).value().trim());
        let Some(engine_id) = self.selected_portable_engine_id(cx) else {
            return;
        };
        let extra = Self::parse_preserve_list(self.portable_preserve.read(cx).value().as_ref());
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            let out = b
                .spawn_blocking(move || {
                    let Some(m) = irori_engines::engine(&engine_id) else {
                        return Vec::new();
                    };
                    let candidates =
                        irori_engines::portable::protected_paths(&m, Host::current().os, &extra);
                    if dir.is_dir() {
                        irori_engines::portable::inplace::detect_existing_protected(
                            &dir,
                            &candidates,
                        )
                    } else {
                        Vec::new()
                    }
                })
                .await
                .unwrap_or_default();
            Ok(out)
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(found) = task.await else {
                return;
            };
            if let Err(err) = this.update(cx, |this, cx| {
                this.detected_protected = found;
                cx.notify();
            }) {
                tracing::debug!("portable dialog closed before scan finished: {err:#}");
            }
        })
        .detach();
    }

    fn adopt_portable(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let dir = PathBuf::from(self.portable_dir.read(cx).value().trim());
        if self.detected_multi.len() >= 2 {
            let save_root = self.save_emulators_root;
            self.saving = true;
            cx.notify();
            let b = backend(cx);
            let task = irori_ui::run(
                cx,
                async move { b.adopt_emulators_folder(dir, save_root).await },
            );
            cx.spawn_in(window, async move |this, cx| {
                let res = task.await;
                if let Err(err) = this.update_in(cx, |this, window, cx| {
                    this.saving = false;
                    match res {
                        Ok(list) => {
                            window.close_dialog(cx);
                            notify_success(
                                t_args(
                                    "manage.emulators.source.portable.adopted_many",
                                    &[("count", &list.len().to_string())],
                                ),
                                window,
                                cx,
                            );
                        }
                        Err(e) => {
                            notify_error(
                                t("manage.emulators.source.portable.adopt_failed"),
                                &e,
                                window,
                                cx,
                            );
                            cx.notify();
                        }
                    }
                }) {
                    tracing::debug!("portable dialog closed before root adopt finished: {err:#}");
                }
            })
            .detach();
            return;
        }

        let Some(engine_id) = self.selected_portable_engine_id(cx) else {
            return;
        };
        self.portable_error = None;
        let program = PathBuf::from(self.portable_program.read(cx).value().trim());
        let version = {
            let v = self.portable_version.read(cx).value().trim().to_string();
            (!v.is_empty()).then_some(v)
        };
        let extra = Self::parse_preserve_list(self.portable_preserve.read(cx).value().as_ref());
        let engine_name = irori_engines::engine(&engine_id)
            .map(|m| m.name.clone())
            .unwrap_or_else(|| engine_id.clone());
        self.saving = true;
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            b.adopt_external_portable(&engine_id, dir, program, version, extra)
                .await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(err) = this.update_in(cx, |this, window, cx| {
                this.saving = false;
                match res {
                    Ok(_) => {
                        window.close_dialog(cx);
                        notify_success(
                            t_args(
                                "manage.emulators.source.portable.adopted",
                                &[("engine", &engine_name)],
                            ),
                            window,
                            cx,
                        );
                    }
                    Err(e) => {
                        this.portable_error = FieldError::from_error(&e);
                        if this.portable_error.is_none() {
                            notify_error(
                                t("manage.emulators.source.portable.adopt_failed"),
                                &e,
                                window,
                                cx,
                            );
                        }
                        cx.notify();
                    }
                }
            }) {
                tracing::debug!("portable dialog closed before adopt finished: {err:#}");
            }
        })
        .detach();
    }

    fn render_multi_portable_tab(
        &self,
        folder_row: AnyElement,
        dir_ready: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (radius, secondary, success) = (theme.radius, theme.secondary, theme.success);
        let hairline = hairline_color(cx);
        let count = self.detected_multi.len();
        let items: Vec<AnyElement> = self
            .detected_multi
            .iter()
            .map(|det| {
                h_flex()
                    .w_full()
                    .px_2p5()
                    .py_1p5()
                    .gap_2()
                    .items_center()
                    .justify_between()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .min_w_0()
                            .child(Icon::new(IconName::Check).xsmall().text_color(success))
                            .child(
                                div()
                                    .text_sm()
                                    .font_medium()
                                    .truncate()
                                    .child(det.engine_name.clone()),
                            ),
                    )
                    .when(!det.existing_protected.is_empty(), |row| {
                        row.child(muted_xs(
                            det.existing_protected
                                .iter()
                                .take(3)
                                .cloned()
                                .collect::<Vec<_>>()
                                .join(", "),
                            cx,
                        ))
                    })
                    .into_any_element()
            })
            .collect();

        v_flex()
            .w_full()
            .gap_3()
            .child(folder_row)
            .child(
                v_flex()
                    .w_full()
                    .rounded(radius)
                    .bg(secondary)
                    .border_1()
                    .border_color(hairline)
                    .children(items),
            )
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(muted_xs(
                        t("manage.emulators.source.portable.scan_on_open"),
                        cx,
                    ))
                    .child(
                        Switch::new("portable-save-root-sw")
                            .small()
                            .checked(self.save_emulators_root)
                            .on_change(cx.listener(|this, on: &bool, _, cx| {
                                this.save_emulators_root = *on;
                                cx.notify();
                            })),
                    ),
            )
            .child(
                DialogFooter::new()
                    .child(
                        Button::new("source-portable-cancel")
                            .ghost()
                            .rounded(PILL)
                            .label(t("manage.emulators.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("source-portable-adopt")
                            .primary()
                            .rounded(PILL)
                            .icon(IconName::ShieldCheck)
                            .label(t_args(
                                "manage.emulators.source.portable.adopt_all",
                                &[("count", &count.to_string())],
                            ))
                            .loading(self.saving)
                            .disabled(!dir_ready || self.saving)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.adopt_portable(window, cx);
                            })),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn render_portable_tab(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (radius, secondary, success) = (theme.radius, theme.secondary, theme.success);
        let hairline = hairline_color(cx);
        let dir_ready = !self.portable_dir.read(cx).value().trim().is_empty();
        let is_multi = self.detected_multi.len() >= 2;

        let folder_row = Self::field(
            t("manage.emulators.source.portable.folder"),
            h_flex()
                .gap_2()
                .items_center()
                .child(div().flex_1().min_w_0().child(capsule_text_input(
                    &self.portable_dir,
                    self.saving,
                    window,
                    cx,
                )))
                .child(
                    Button::new("portable-pick-dir")
                        .outline()
                        .small()
                        .rounded(PILL)
                        .icon(IconName::FolderOpen)
                        .label(t("manage.emulators.custom.choose"))
                        .disabled(self.saving)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.pick_portable_dir(window, cx);
                        })),
                ),
        );

        if is_multi {
            return self.render_multi_portable_tab(folder_row, dir_ready, cx);
        }

        let prog_ready = !self.portable_program.read(cx).value().trim().is_empty();
        let ready = self.selected_portable_engine_id(cx).is_some()
            && dir_ready
            && prog_ready
            && !self.saving;

        let extra = Self::parse_preserve_list(self.portable_preserve.read(cx).value().as_ref());
        let expected_paths = self
            .selected_portable_engine_id(cx)
            .and_then(|id| irori_engines::engine(&id))
            .map(|m| irori_engines::portable::protected_paths(&m, Host::current().os, &extra))
            .unwrap_or_default();

        let chips_list: Vec<(String, bool)> = if !self.detected_protected.is_empty() {
            expected_paths
                .iter()
                .map(|p| {
                    let exists = self
                        .detected_protected
                        .iter()
                        .any(|d| d.eq_ignore_ascii_case(p));
                    (p.clone(), exists)
                })
                .collect()
        } else {
            expected_paths.into_iter().map(|p| (p, false)).collect()
        };

        v_flex()
            .w_full()
            .gap_3()
            .child(folder_row)
            .child(Self::field(
                t("manage.emulators.source.portable.emulator"),
                capsule_select(&self.portable_engine, IconName::Gamepad2, None, window, cx),
            ))
            .child(Self::field(
                t("manage.emulators.custom.program"),
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(div().flex_1().min_w_0().child(capsule_text_input(
                        &self.portable_program,
                        self.saving,
                        window,
                        cx,
                    )))
                    .child(
                        Button::new("portable-pick-prog")
                            .outline()
                            .small()
                            .rounded(PILL)
                            .icon(IconName::FolderOpen)
                            .label(t("manage.emulators.custom.choose"))
                            .disabled(self.saving)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.pick_portable_program(window, cx);
                            })),
                    ),
            ))
            .child(
                h_flex()
                    .w_full()
                    .gap_2p5()
                    .child(div().w(rems(11.)).child(Self::field(
                        t("manage.emulators.source.portable.version"),
                        capsule_text_input(&self.portable_version, self.saving, window, cx),
                    )))
                    .child(div().flex_1().min_w_0().child(Self::field(
                        t("manage.emulators.source.preserve"),
                        capsule_text_input(&self.portable_preserve, self.saving, window, cx),
                    ))),
            )
            .children(self.portable_error.as_ref().map(|error| error.render(cx)))
            .when(!chips_list.is_empty(), |col| {
                col.child(Self::field(
                    t("manage.emulators.source.portable.protected"),
                    h_flex()
                        .w_full()
                        .p_2p5()
                        .gap_1p5()
                        .flex_wrap()
                        .rounded(radius)
                        .bg(secondary)
                        .border_1()
                        .border_color(hairline)
                        .children(chips_list.into_iter().take(12).map(|(p, exists)| {
                            if exists {
                                semantic_pill(p, success, cx).into_any_element()
                            } else {
                                neutral_pill(p, cx).into_any_element()
                            }
                        })),
                ))
            })
            .child(
                DialogFooter::new()
                    .child(
                        Button::new("source-portable-cancel")
                            .ghost()
                            .rounded(PILL)
                            .label(t("manage.emulators.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("source-portable-adopt")
                            .primary()
                            .rounded(PILL)
                            .icon(IconName::ShieldCheck)
                            .label(t("manage.emulators.source.portable.adopt"))
                            .loading(self.saving)
                            .disabled(!ready)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.adopt_portable(window, cx);
                            })),
                    ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests;
