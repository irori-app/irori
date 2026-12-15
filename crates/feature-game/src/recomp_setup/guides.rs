//! One-time first-run guide for `self`-setup ports and executable fallback picker.

use std::path::{Path, PathBuf};

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, ClipboardItem, Context, ElementId, IntoElement, ParentElement as _,
    Render, SharedString, Styled as _, Window, div, rems,
};
use irori_core::GameId;
use irori_recomp::launch::format_path_for_target;
use irori_recomp::{InstalledPcGame, RecompStatus, RomCandidate};
use irori_services::LaunchParams;
use irori_ui::i18n::{t, t_args};
use irori_ui::models;
use irori_ui::style::max_h_scroll;

use super::recomp_store;
use crate::ops::{notify_error, notify_success, play_with_direct};

/// One-time first-run guidance dialog for `self`-setup ports whose own window
/// asks the player to browse for their ROM/ISO.
pub(crate) fn open_first_run_dialog(
    id: GameId,
    status: RecompStatus,
    launch_after: Option<LaunchParams>,
    window: &mut Window,
    cx: &mut App,
) {
    crate::i18n::register();
    let title = t_args("game.recomp.first_run.title", &[("title", &status.title)]);
    let view = cx.new(|cx| FirstRunDialog::new(id, status, launch_after, window, cx));
    let width = window.rem_size() * 44.;
    window.open_dialog(cx, move |dialog, _, _| {
        dialog.title(title.clone()).width(width).child(view.clone())
    });
}

struct FirstRunDialog {
    id: GameId,
    status: RecompStatus,
    launch_after: Option<LaunchParams>,
    suggested: Option<RomCandidate>,
    scanned: bool,
}

impl FirstRunDialog {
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
                let first = task.await.ok().and_then(|v| v.into_iter().next());
                let _ = this.update(cx, |this, cx| {
                    this.suggested = first;
                    this.scanned = true;
                    cx.notify();
                });
            })
            .detach();
        }
        Self {
            id,
            status,
            launch_after,
            suggested: None,
            scanned: false,
        }
    }

    fn continue_and_play(&self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.id.clone();
        let launch_after = self.launch_after.clone();
        if let Some(store) = recomp_store(cx) {
            let app = id.app_name.clone();
            let mark = irori_ui::run(cx, async move { store.mark_first_run_shown(&app).await });
            window
                .spawn(cx, async move |cx| {
                    let _ = mark.await;
                    let _ = cx.update(|window, cx| {
                        window.close_dialog(cx);
                        if let Some(params) = launch_after {
                            play_with_direct(&id, params, window, cx).detach();
                        }
                    });
                })
                .detach();
        } else {
            window.close_dialog(cx);
        }
    }
}

impl Render for FirstRunDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (muted, border, card_bg, radius) = {
            let theme = cx.theme();
            (
                theme.muted_foreground,
                theme.border,
                theme.group_box,
                theme.radius,
            )
        };
        let body = self
            .status
            .requirement
            .clone()
            .unwrap_or_else(|| t("game.recomp.first_run.default_body").to_string());
        let suggested_box = self.suggested.as_ref().map(|cand| {
            let display_path = format_path_for_target(&cand.path, self.status.uses_wine);
            let copy_path = display_path.clone();
            let folder = cand
                .path
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| cand.path.clone());
            v_flex()
                .p_3()
                .gap_2()
                .rounded(radius)
                .border_1()
                .border_color(border)
                .bg(card_bg)
                .child(
                    div()
                        .text_xs()
                        .font_semibold()
                        .child(t("game.recomp.first_run.found_path")),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(SharedString::from(display_path)),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            Button::new("recomp-firstrun-copy")
                                .outline()
                                .xsmall()
                                .icon(IconName::Copy)
                                .label(t("game.recomp.first_run.copy_path"))
                                .on_click(move |_, window, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        copy_path.clone(),
                                    ));
                                    notify_success(window, cx, t("game.recomp.first_run.copied"));
                                }),
                        )
                        .child(
                            Button::new("recomp-firstrun-open")
                                .ghost()
                                .xsmall()
                                .icon(IconName::FolderOpen)
                                .label(t("game.recomp.page.open_folder"))
                                .on_click(move |_, _, _| {
                                    let _ = open::that_detached(&folder);
                                }),
                        ),
                )
        });

        v_flex()
            .gap_4()
            .child(
                Alert::info("recomp-firstrun-info", body).title(t("game.recomp.first_run.heading")),
            )
            .when_some(self.status.player_note.clone(), |col, note| {
                col.child(div().text_sm().text_color(muted).child(note))
            })
            .when(!self.scanned, |col| {
                col.child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(Spinner::new().small())
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child(t("game.recomp.byod.scanning")),
                        ),
                )
            })
            .when_some(suggested_box, |col, card| col.child(card))
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(t("game.recomp.first_run.once_note")),
            )
            .child(
                DialogFooter::new()
                    .child(
                        Button::new("recomp-firstrun-close")
                            .outline()
                            .label(t("game.common.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .when(self.launch_after.is_some(), |f| {
                        f.child(
                            Button::new("recomp-firstrun-play")
                                .primary()
                                .icon(IconName::Play)
                                .label(t("game.recomp.first_run.continue_play"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.continue_and_play(window, cx);
                                })),
                        )
                    }),
            )
    }
}

/// One-time executable picker when a release archive has multiple or
/// non-standard binaries.
pub(crate) fn open_exe_picker_dialog(
    id: GameId,
    status: RecompStatus,
    launch_after: Option<LaunchParams>,
    window: &mut Window,
    cx: &mut App,
) {
    crate::i18n::register();
    let title = t_args("game.recomp.exe.title", &[("title", &status.title)]);
    let view = cx.new(|cx| ExePickerDialog::new(id, status, launch_after, window, cx));
    let width = window.rem_size() * 44.;
    window.open_dialog(cx, move |dialog, _, _| {
        dialog.title(title.clone()).width(width).child(view.clone())
    });
}

struct ExePickerDialog {
    id: GameId,
    install_path: String,
    launch_after: Option<LaunchParams>,
    candidates: Option<Vec<PathBuf>>,
    saving: bool,
}

impl ExePickerDialog {
    fn new(
        id: GameId,
        status: RecompStatus,
        launch_after: Option<LaunchParams>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        if let Some(store) = recomp_store(cx) {
            let app = id.app_name.clone();
            let task = irori_ui::run(cx, async move {
                Ok(store.list_installed_executables(&app).await)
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
            install_path: status.install_path,
            launch_after,
            candidates: None,
            saving: false,
        }
    }

    fn choose(&mut self, rel: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(store) = recomp_store(cx) else {
            return;
        };
        self.saving = true;
        cx.notify();
        let app = self.id.app_name.clone();
        let id = self.id.clone();
        let launch_after = self.launch_after.clone();
        let task = irori_ui::run(cx, async move { store.set_executable(&app, rel).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = cx.update(|window, cx| match res {
                Ok(()) => {
                    window.close_dialog(cx);
                    if let Some(params) = launch_after {
                        play_with_direct(&id, params, window, cx).detach();
                    } else {
                        notify_success(window, cx, t("game.recomp.exe.saved"));
                    }
                }
                Err(e) => {
                    let _ = this.update(cx, |this, cx| {
                        this.saving = false;
                        cx.notify();
                    });
                    notify_error(window, cx, t("game.recomp.exe.save_failed"), &e);
                }
            });
        })
        .detach();
    }
}

impl Render for ExePickerDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (muted, border, card_bg, radius) = {
            let theme = cx.theme();
            (
                theme.muted_foreground,
                theme.border,
                theme.group_box,
                theme.radius,
            )
        };
        let install_dir = PathBuf::from(&self.install_path);
        let btn_label = if self.launch_after.is_some() {
            t("game.recomp.exe.select_play")
        } else {
            t("game.recomp.exe.select")
        };

        v_flex()
            .gap_4()
            .child(
                div()
                    .text_sm()
                    .text_color(muted)
                    .child(t("game.recomp.exe.intro")),
            )
            .child(match &self.candidates {
                None => h_flex()
                    .gap_2()
                    .items_center()
                    .child(Spinner::new().small())
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(t("game.recomp.exe.scanning")),
                    )
                    .into_any_element(),
                Some(list) if list.is_empty() => div()
                    .text_xs()
                    .text_color(muted)
                    .child(t("game.recomp.exe.none_found"))
                    .into_any_element(),
                Some(list) => max_h_scroll(
                    "recomp-guide-exes",
                    rems(12.),
                    v_flex()
                        .w_full()
                        .gap_1p5()
                        .children(list.iter().enumerate().map(|(ix, path)| {
                            let rel = path
                                .strip_prefix(&install_dir)
                                .unwrap_or(path)
                                .to_string_lossy()
                                .into_owned();
                            let rel_click = rel.clone();
                            h_flex()
                                .px_3()
                                .py_2()
                                .gap_2()
                                .items_center()
                                .rounded(radius)
                                .border_1()
                                .border_color(border)
                                .bg(card_bg)
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_xs()
                                        .truncate()
                                        .child(SharedString::from(rel)),
                                )
                                .child(
                                    Button::new(ElementId::Name(format!("recomp-exe-{ix}").into()))
                                        .primary()
                                        .small()
                                        .disabled(self.saving)
                                        .label(btn_label.clone())
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.choose(rel_click.clone(), window, cx);
                                        })),
                                )
                        })),
                )
                .into_any_element(),
            })
            .child(
                DialogFooter::new()
                    .child(
                        Button::new("recomp-exe-open-folder")
                            .outline()
                            .icon(IconName::FolderOpen)
                            .label(t("game.recomp.page.open_folder"))
                            .on_click(move |_, _, _| {
                                let _ = open::that_detached(&install_dir);
                            }),
                    )
                    .child(
                        Button::new("recomp-exe-cancel")
                            .outline()
                            .label(t("game.common.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
            )
    }
}
