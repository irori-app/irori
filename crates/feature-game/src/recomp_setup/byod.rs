//! Guided BYOD ROM/ISO/folder setup dialog for `Runner::Recomp`.

use std::path::{Path, PathBuf};

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, ElementId, IntoElement, ParentElement as _, PathPromptOptions,
    Render, SharedString, Styled as _, Window, div, rems,
};
use irori_core::GameId;
use irori_services::LaunchParams;
use irori_ui::backend;
use irori_ui::components::close_modal_button;
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::recomp::{RecompStatus, RomCandidate};
use irori_ui::style::max_h_scroll;
use irori_ui::surface::{surface, surface_box};
use irori_ui::theme::UiColors;

use super::{
    btn_ghost, btn_outline, btn_primary, candidate_row, muted_xs, open_recomp_modal, recomp_store,
    run_recomp_save, scanning_row, suggest_copies_task,
};

/// Open the guided BYOD setup modal for linking the player's own ROM/ISO/folder.
pub(crate) fn open_byod_dialog(
    id: GameId,
    status: RecompStatus,
    launch_after: Option<LaunchParams>,
    window: &mut Window,
    cx: &mut App,
) {
    crate::i18n::register();
    let title = t_args("game.recomp.byod.title", &[("title", &status.title)]);
    let view = cx.new(|cx| ByodSetupDialog::new(id, status, launch_after, window, cx));
    open_recomp_modal(title, view, window, cx);
}

struct ByodSetupDialog {
    id: GameId,
    status: RecompStatus,
    launch_after: Option<LaunchParams>,
    candidates: Option<Vec<RomCandidate>>,
    also_add_global: bool,
    linking: bool,
}

impl ByodSetupDialog {
    fn new(
        id: GameId,
        status: RecompStatus,
        launch_after: Option<LaunchParams>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        if let Some(task) = suggest_copies_task(id.app_name.clone(), cx) {
            cx.spawn_in(window, async move |this, cx| {
                let found = task.await.unwrap_or_default();
                let _ = this.update(cx, |this, cx| {
                    this.candidates = Some(found);
                    cx.notify();
                });
            })
            .detach();
        }
        Self {
            id,
            status,
            launch_after,
            candidates: None,
            also_add_global: true,
            linking: false,
        }
    }

    fn link_path(
        &mut self,
        source: PathBuf,
        remember_parent: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(store) = recomp_store(cx) else {
            return;
        };
        if remember_parent {
            let folder = if source.is_dir() {
                source.clone()
            } else {
                source
                    .parent()
                    .map(Path::to_path_buf)
                    .unwrap_or_else(|| source.clone())
            };
            let folder_str = folder.to_string_lossy().into_owned();
            if !folder_str.trim().is_empty() {
                let b = backend(cx);
                let worker = b.clone();
                drop(b.spawn_blocking(move || {
                    worker.settings.update_app(|s| {
                        if !s.recomp_sources.iter().any(|p| p == &folder_str) {
                            s.recomp_sources.push(folder_str);
                        }
                    });
                }));
            }
        }
        self.linking = true;
        cx.notify();
        let app = self.id.app_name.clone();
        let task = irori_ui::run(cx, async move { store.configure_byod(&app, source).await });
        run_recomp_save(
            task,
            self.id.clone(),
            self.launch_after.clone(),
            (
                t("game.recomp.byod.linked_ok"),
                t("game.recomp.byod.link_failed"),
            ),
            |this| this.linking = false,
            window,
            cx,
        );
    }

    fn pick(&mut self, directories: bool, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: !directories,
            directories,
            multiple: false,
            prompt: Some(if directories {
                t("game.recomp.byod.pick_folder_prompt")
            } else {
                t("game.recomp.byod.pick_file_prompt")
            }),
        });
        let remember = self.also_add_global;
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = prompt.await else {
                return;
            };
            if let Some(chosen) = paths.into_iter().next() {
                let _ = this.update_in(cx, |this, w, cx| this.link_path(chosen, remember, w, cx));
            }
        })
        .detach();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PickerPreference {
    File,
    Folder,
    Either,
}

fn picker_preference(accepts: Option<&str>) -> PickerPreference {
    match accepts
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("file" | "iso") => PickerPreference::File,
        Some("folder") => PickerPreference::Folder,
        _ => PickerPreference::Either,
    }
}

impl Render for ByodSetupDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = UiColors::of(cx);
        let req = self
            .status
            .requirement
            .clone()
            .unwrap_or_else(|| t("game.recomp.byod.default_requirement").to_string());
        let use_label = if self.launch_after.is_some() {
            t("game.recomp.byod.use_and_play")
        } else {
            t("game.recomp.byod.use_file")
        };
        let has_candidates = self.candidates.as_ref().is_some_and(|l| !l.is_empty());
        let empty_scan = self.candidates.as_ref().is_some_and(Vec::is_empty);

        let auto_section = match &self.candidates {
            None => Some(
                surface_box(cx)
                    .px_3p5()
                    .py_2p5()
                    .child(scanning_row(t("game.recomp.byod.scanning"), cx))
                    .into_any_element(),
            ),
            Some(list) if !list.is_empty() => {
                let rows = v_flex()
                    .w_full()
                    .gap_2()
                    .children(list.iter().enumerate().map(|(ix, cand)| {
                        let p = cand.path.clone();
                        let btn = btn_primary(
                            ElementId::Name(format!("recomp-cand-{ix}").into()),
                            use_label.clone(),
                        )
                        .disabled(self.linking)
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.link_path(p.clone(), false, w, cx);
                        }));
                        candidate_row(
                            SharedString::from(cand.label.clone()),
                            Some(SharedString::from(cand.path.display().to_string())),
                            btn,
                            cx,
                        )
                    }));
                Some(
                    surface(cx)
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .child(t("game.recomp.byod.found_heading")),
                        )
                        .child(max_h_scroll("recomp-byod-candidates", rems(10.), rows))
                        .into_any_element(),
                )
            }
            Some(_) => None,
        };

        let pick_btn = |dirs: bool, primary: bool, ghost: bool| {
            let (id, icon, label) = if dirs {
                (
                    "recomp-pick-folder",
                    IconName::FolderOpen,
                    t("game.recomp.byod.choose_folder"),
                )
            } else {
                (
                    "recomp-pick-file",
                    IconName::FolderInput,
                    t("game.recomp.byod.choose_file"),
                )
            };
            let base = if primary {
                btn_primary(id, label)
            } else if ghost {
                btn_ghost(id, label)
            } else {
                btn_outline(id, label)
            };
            base.icon(icon)
                .disabled(self.linking)
                .on_click(cx.listener(move |this, _, w, cx| this.pick(dirs, w, cx)))
        };
        let (first_btn, second_btn) = match picker_preference(self.status.accepts.as_deref()) {
            PickerPreference::Folder => (
                pick_btn(true, !has_candidates, false),
                pick_btn(false, false, true),
            ),
            PickerPreference::File => (
                pick_btn(false, !has_candidates, false),
                pick_btn(true, false, true),
            ),
            PickerPreference::Either => (
                pick_btn(false, !has_candidates, false),
                pick_btn(true, false, false),
            ),
        };
        let manual_heading = if has_candidates {
            t("game.recomp.byod.manual_heading_alt")
        } else {
            t("game.recomp.byod.manual_heading")
        };

        let player_note = self
            .status
            .player_note
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|note| {
                surface_box(cx)
                    .flex()
                    .p_3p5()
                    .gap_2p5()
                    .items_start()
                    .child(
                        div()
                            .pt_0p5()
                            .flex_shrink_0()
                            .child(Icon::new(IconName::Info).small().text_color(c.muted)),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .child(t("game.recomp.byod.first_launch_heading")),
                            )
                            .child(muted_xs(note.to_owned(), cx)),
                    )
            });

        v_flex()
            .gap_4()
            .child(Alert::info("recomp-byod-req", req).title(t("game.recomp.byod.needed_heading")))
            .children(auto_section)
            .child(
                surface(cx)
                    .child(
                        v_flex()
                            .gap_1()
                            .child(div().text_sm().font_semibold().child(manual_heading))
                            .when(empty_scan, |col| {
                                col.child(muted_xs(t("game.recomp.byod.no_matches"), cx))
                            }),
                    )
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap_2()
                            .child(first_btn)
                            .child(second_btn),
                    )
                    .child(
                        v_flex()
                            .pt_1()
                            .gap_1()
                            .border_t_1()
                            .border_color(c.hairline)
                            .child(
                                Checkbox::new("recomp-remember-parent")
                                    .label(t("game.recomp.byod.remember_folder"))
                                    .checked(self.also_add_global)
                                    .on_change(cx.listener(|this, v: &bool, _, cx| {
                                        this.also_add_global = *v;
                                        cx.notify();
                                    })),
                            )
                            .child(muted_xs(t("game.recomp.byod.remember_folder_help"), cx).pl_6()),
                    ),
            )
            .children(player_note)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .pt_1()
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_2()
                            .child(
                                Icon::new(IconName::Shield)
                                    .small()
                                    .flex_shrink_0()
                                    .text_color(c.muted),
                            )
                            .child(
                                muted_xs(t("game.recomp.byod.safe_note"), cx)
                                    .flex_1()
                                    .min_w_0(),
                            ),
                    )
                    .child(close_modal_button(
                        "recomp-byod-cancel",
                        t("game.common.cancel"),
                    )),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{PickerPreference, picker_preference};

    #[test]
    fn picker_preference_follows_catalog_accepts() {
        assert_eq!(picker_preference(Some("file")), PickerPreference::File);
        assert_eq!(picker_preference(Some("ISO")), PickerPreference::File);
        assert_eq!(picker_preference(Some("folder")), PickerPreference::Folder);
        assert_eq!(
            picker_preference(Some("folder or iso")),
            PickerPreference::Either
        );
        assert_eq!(picker_preference(None), PickerPreference::Either);
    }
}
