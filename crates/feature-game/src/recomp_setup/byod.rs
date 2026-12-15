//! Guided BYOD ROM/ISO/folder setup dialog for `Runner::Recomp`.

use std::path::{Path, PathBuf};

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, ElementId, IntoElement, ParentElement as _, PathPromptOptions,
    Render, SharedString, Styled as _, Window, div, rems,
};
use irori_core::GameId;
use irori_recomp::{InstalledPcGame, RecompStatus, RomCandidate};
use irori_services::LaunchParams;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::max_h_scroll;
use irori_ui::{backend, models};

use super::recomp_store;
use crate::ops::{notify_error, notify_success, play_with_direct};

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
    let width = window.rem_size() * 44.;
    window.open_dialog(cx, move |dialog, _, _| {
        dialog.title(title.clone()).width(width).child(view.clone())
    });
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
        if let Some(store) = recomp_store(cx) {
            let app = id.app_name.clone();
            let installed_pc =
                InstalledPcGame::collect_from_library(&models(cx).library.read(cx).snapshot.games);
            let task = irori_ui::run(cx, async move {
                Ok(store.suggest_copies(&app, installed_pc).await)
            });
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
        let id = self.id.clone();
        let launch_after = self.launch_after.clone();
        let task = irori_ui::run(cx, async move { store.configure_byod(&app, source).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = cx.update(|window, cx| match res {
                Ok(_) => {
                    window.close_dialog(cx);
                    if let Some(params) = launch_after {
                        play_with_direct(&id, params, window, cx).detach();
                    } else {
                        notify_success(window, cx, t("game.recomp.byod.linked_ok"));
                    }
                }
                Err(e) => {
                    let _ = this.update(cx, |this, cx| {
                        this.linking = false;
                        cx.notify();
                    });
                    notify_error(window, cx, t("game.recomp.byod.link_failed"), &e);
                }
            });
        })
        .detach();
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
            let Some(chosen) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.link_path(chosen, remember, window, cx);
            });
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
        let (muted, border, card_bg, radius, radius_lg) = {
            let theme = cx.theme();
            (
                theme.muted_foreground,
                theme.border,
                theme.group_box,
                theme.radius,
                theme.radius_lg,
            )
        };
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
        let has_candidates = self
            .candidates
            .as_ref()
            .is_some_and(|list| !list.is_empty());
        let empty_scan = self.candidates.as_ref().is_some_and(Vec::is_empty);
        let pref = picker_preference(self.status.accepts.as_deref());

        let auto_section =
            match &self.candidates {
                None => Some(
                    h_flex()
                        .px_3p5()
                        .py_2p5()
                        .gap_2p5()
                        .items_center()
                        .rounded(radius_lg)
                        .border_1()
                        .border_color(border)
                        .bg(card_bg)
                        .child(Spinner::new().small())
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child(t("game.recomp.byod.scanning")),
                        )
                        .into_any_element(),
                ),
                Some(list) if !list.is_empty() => Some(
                    v_flex()
                        .p_4()
                        .gap_3()
                        .rounded(radius_lg)
                        .border_1()
                        .border_color(border)
                        .bg(card_bg)
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .child(t("game.recomp.byod.found_heading")),
                        )
                        .child(max_h_scroll(
                            "recomp-byod-candidates",
                            rems(10.),
                            v_flex()
                                .w_full()
                                .gap_2()
                                .children(list.iter().enumerate().map(|(ix, cand)| {
                                    let p = cand.path.clone();
                                    h_flex()
                                        .px_3()
                                        .py_2()
                                        .gap_3()
                                        .items_center()
                                        .rounded(radius)
                                        .border_1()
                                        .border_color(border)
                                        .child(
                                            v_flex()
                                                .flex_1()
                                                .min_w_0()
                                                .gap_0p5()
                                                .child(
                                                    div().text_xs().font_medium().truncate().child(
                                                        SharedString::from(cand.label.clone()),
                                                    ),
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(muted)
                                                        .truncate()
                                                        .child(SharedString::from(
                                                            cand.path.display().to_string(),
                                                        )),
                                                ),
                                        )
                                        .child(
                                            Button::new(ElementId::Name(
                                                format!("recomp-cand-{ix}").into(),
                                            ))
                                            .primary()
                                            .small()
                                            .flex_shrink_0()
                                            .disabled(self.linking)
                                            .label(use_label.clone())
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.link_path(p.clone(), false, window, cx);
                                            })),
                                        )
                                })),
                        ))
                        .into_any_element(),
                ),
                Some(_) => None,
            };

        let file_btn = |primary: bool, ghost: bool| {
            let mut btn = Button::new("recomp-pick-file")
                .icon(IconName::FolderInput)
                .disabled(self.linking)
                .label(t("game.recomp.byod.choose_file"))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.pick(false, window, cx);
                }));
            btn = if primary {
                btn.primary()
            } else if ghost {
                btn.ghost()
            } else {
                btn.outline()
            };
            btn
        };
        let folder_btn = |primary: bool, ghost: bool| {
            let mut btn = Button::new("recomp-pick-folder")
                .icon(IconName::FolderOpen)
                .disabled(self.linking)
                .label(t("game.recomp.byod.choose_folder"))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.pick(true, window, cx);
                }));
            btn = if primary {
                btn.primary()
            } else if ghost {
                btn.ghost()
            } else {
                btn.outline()
            };
            btn
        };

        let picker_buttons = match pref {
            PickerPreference::Folder => h_flex()
                .flex_wrap()
                .gap_2()
                .child(folder_btn(!has_candidates, false))
                .child(file_btn(false, true)),
            PickerPreference::File => h_flex()
                .flex_wrap()
                .gap_2()
                .child(file_btn(!has_candidates, false))
                .child(folder_btn(false, true)),
            PickerPreference::Either => h_flex()
                .flex_wrap()
                .gap_2()
                .child(file_btn(!has_candidates, false))
                .child(folder_btn(false, false)),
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
                h_flex()
                    .p_3p5()
                    .gap_2p5()
                    .items_start()
                    .rounded(radius_lg)
                    .border_1()
                    .border_color(border)
                    .child(
                        div()
                            .pt_0p5()
                            .flex_shrink_0()
                            .child(Icon::new(IconName::Info).small().text_color(muted)),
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
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(SharedString::from(note.to_owned())),
                            ),
                    )
            });

        v_flex()
            .gap_4()
            .child(Alert::info("recomp-byod-req", req).title(t("game.recomp.byod.needed_heading")))
            .children(auto_section)
            .child(
                v_flex()
                    .p_4()
                    .gap_3()
                    .rounded(radius_lg)
                    .border_1()
                    .border_color(border)
                    .bg(card_bg)
                    .child(
                        v_flex()
                            .gap_1()
                            .child(div().text_sm().font_semibold().child(manual_heading))
                            .when(empty_scan, |col| {
                                col.child(
                                    div()
                                        .text_xs()
                                        .text_color(muted)
                                        .child(t("game.recomp.byod.no_matches")),
                                )
                            }),
                    )
                    .child(picker_buttons)
                    .child(
                        v_flex()
                            .pt_1()
                            .gap_1()
                            .border_t_1()
                            .border_color(border)
                            .child(
                                Checkbox::new("recomp-remember-parent")
                                    .label(t("game.recomp.byod.remember_folder"))
                                    .checked(self.also_add_global)
                                    .on_change(cx.listener(|this, v: &bool, _, cx| {
                                        this.also_add_global = *v;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                div()
                                    .pl_6()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(t("game.recomp.byod.remember_folder_help")),
                            ),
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
                                    .text_color(muted),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(t("game.recomp.byod.safe_note")),
                            ),
                    )
                    .child(
                        Button::new("recomp-byod-cancel")
                            .outline()
                            .flex_shrink_0()
                            .label(t("game.common.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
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
