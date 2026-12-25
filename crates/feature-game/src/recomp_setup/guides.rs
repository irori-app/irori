//! One-time first-run guide for `self`-setup ports and executable fallback picker.

use std::path::{Path, PathBuf};

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::{
    Disableable as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, ClipboardItem, Context, ElementId, IntoElement, ParentElement as _,
    Render, SharedString, Styled as _, Window, div, rems,
};
use irori_core::GameId;
use irori_services::LaunchParams;
use irori_ui::components::{close_modal_button, modal_footer};
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::recomp::format_path_for_target;
use irori_ui::store_ports::recomp::{RecompStatus, RomCandidate};
use irori_ui::style::max_h_scroll;
use irori_ui::surface::surface;
use irori_ui::theme::UiColors;

use super::{
    btn_outline, btn_primary, candidate_row, finish_or_launch, muted_xs, open_folder_btn,
    open_recomp_modal, recomp_store, run_recomp_save, scanning_row, suggest_copies_task,
};
use crate::ops::notify_success;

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
    open_recomp_modal(title, view, window, cx);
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
        if let Some(task) = suggest_copies_task(id.app_name.clone(), cx) {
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
        let (id, launch_after) = (self.id.clone(), self.launch_after.clone());
        let Some(store) = recomp_store(cx) else {
            window.close_dialog(cx);
            return;
        };
        let app = id.app_name.clone();
        let mark = irori_ui::run(cx, async move { store.mark_first_run_shown(&app).await });
        window
            .spawn(cx, async move |cx| {
                let _ = mark.await;
                let _ = cx.update(|w, cx| finish_or_launch(&id, launch_after, None, w, cx));
            })
            .detach();
    }
}

impl Render for FirstRunDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = UiColors::of(cx).muted;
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
            let copy_btn =
                btn_outline("recomp-firstrun-copy", t("game.recomp.first_run.copy_path"))
                    .xsmall()
                    .icon(IconName::Copy)
                    .on_click(move |_, w, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(copy_path.clone()));
                        notify_success(t("game.recomp.first_run.copied"), w, cx);
                    });
            surface(cx)
                .p_3()
                .gap_2()
                .child(
                    div()
                        .text_xs()
                        .font_semibold()
                        .child(t("game.recomp.first_run.found_path")),
                )
                .child(muted_xs(display_path, cx))
                .child(h_flex().gap_2().child(copy_btn).child(open_folder_btn(
                    "recomp-firstrun-open",
                    folder,
                    false,
                )))
        });

        let mut actions = vec![close_modal_button(
            "recomp-firstrun-close",
            t("game.common.cancel"),
        )];
        if self.launch_after.is_some() {
            actions.push(
                btn_primary(
                    "recomp-firstrun-play",
                    t("game.recomp.first_run.continue_play"),
                )
                .icon(IconName::Play)
                .on_click(cx.listener(|this, _, w, cx| this.continue_and_play(w, cx)))
                .into_any_element(),
            );
        }

        v_flex()
            .gap_4()
            .child(
                Alert::info("recomp-firstrun-info", body).title(t("game.recomp.first_run.heading")),
            )
            .when_some(self.status.player_note.clone(), |col, note| {
                col.child(div().text_sm().text_color(muted).child(note))
            })
            .when(!self.scanned, |col| {
                col.child(scanning_row(t("game.recomp.byod.scanning"), cx))
            })
            .children(suggested_box)
            .child(muted_xs(t("game.recomp.first_run.once_note"), cx))
            .child(modal_footer(None, actions, cx))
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
    open_recomp_modal(title, view, window, cx);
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
        let task = irori_ui::run(cx, async move { store.set_executable(&app, rel).await });
        run_recomp_save(
            task,
            self.id.clone(),
            self.launch_after.clone(),
            (t("game.recomp.exe.saved"), t("game.recomp.exe.save_failed")),
            |this| this.saving = false,
            window,
            cx,
        );
    }
}

impl Render for ExePickerDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = UiColors::of(cx).muted;
        let install_dir = PathBuf::from(&self.install_path);
        let btn_label = if self.launch_after.is_some() {
            t("game.recomp.exe.select_play")
        } else {
            t("game.recomp.exe.select")
        };

        let body = match &self.candidates {
            None => scanning_row(t("game.recomp.exe.scanning"), cx).into_any_element(),
            Some(list) if list.is_empty() => {
                muted_xs(t("game.recomp.exe.none_found"), cx).into_any_element()
            }
            Some(list) => {
                let rows = v_flex()
                    .w_full()
                    .gap_1p5()
                    .children(list.iter().enumerate().map(|(ix, path)| {
                        let rel = path
                            .strip_prefix(&install_dir)
                            .unwrap_or(path)
                            .to_string_lossy()
                            .into_owned();
                        let rel_click = rel.clone();
                        let btn = btn_primary(
                            ElementId::Name(format!("recomp-exe-{ix}").into()),
                            btn_label.clone(),
                        )
                        .disabled(self.saving)
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.choose(rel_click.clone(), w, cx);
                        }));
                        candidate_row(SharedString::from(rel), None, btn, cx)
                    }));
                max_h_scroll("recomp-guide-exes", rems(12.), rows).into_any_element()
            }
        };

        let actions = vec![
            open_folder_btn("recomp-exe-open-folder", install_dir, true).into_any_element(),
            close_modal_button("recomp-exe-cancel", t("game.common.cancel")),
        ];

        v_flex()
            .gap_4()
            .child(
                div()
                    .text_sm()
                    .text_color(muted)
                    .child(t("game.recomp.exe.intro")),
            )
            .child(body)
            .child(modal_footer(None, actions, cx))
    }
}
