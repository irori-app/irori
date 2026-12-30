//! Shared ranked executable chooser dialog for stores without a mandatory
//! game manifest (`itch.io`, `ZOOM Platform`, `Recomp`, `Sideload`).
//!
//! Triggered automatically from [`crate::save_conflict::resolve_launch_error`]
//! when launching hits [`irori_core::ExecutableChoiceRequired`], or opened on
//! demand from the Game Page when the user wants to switch executables.
//! All filesystem scanning runs off the GPUI UI thread via [`irori_services::Backend`].

use std::path::{Path, PathBuf};

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::list::ListItem;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, ElementId, FocusHandle, Focusable, InteractiveElement as _,
    IntoElement, KeyDownEvent, ParentElement as _, Render, SharedString, Styled as _, Window, div,
    rems,
};
use irori_core::{
    ExecutableCandidate, ExecutableChoiceRequired, ExecutableSignal, ExecutableSource, GameId,
};
use irori_services::LaunchParams;

use crate::save_conflict::play_again;
use irori_ui::i18n::{t, t_args};
use irori_ui::state::{backend, run};
use irori_ui::style::{max_h_scroll, visible_size};

/// Handle [`ExecutableChoiceRequired`] launch errors across every screen.
pub(crate) fn resolve(
    id: &GameId,
    params: &LaunchParams,
    error: &anyhow::Error,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    if ExecutableChoiceRequired::of(error).is_none() {
        return false;
    }
    open(id.clone(), Some(params.clone()), window, cx);
    true
}

/// Open the ranked executable chooser for `id`. When `launch_after` is `Some`,
/// selecting an executable immediately starts the game with those parameters.
pub fn open(id: GameId, launch_after: Option<LaunchParams>, window: &mut Window, cx: &mut App) {
    let b = backend(cx);
    let game = b.game(&id);
    let title = game
        .as_ref()
        .map(|g| g.title.clone())
        .unwrap_or_else(|| id.app_name.to_string());
    let install_path = game
        .as_ref()
        .and_then(|g| g.install_path())
        .unwrap_or_default();
    let current_exe = game
        .as_ref()
        .and_then(|g| g.install.as_ref())
        .map(|i| i.executable.clone())
        .unwrap_or_default();
    let user_chosen = game
        .as_ref()
        .and_then(|g| g.install.as_ref())
        .is_some_and(|i| i.executable_user_chosen);
    let heading = t_args("ui.exe_picker.title", &[("title", &title)]);
    let view = cx.new(|cx| {
        ExePickerDialog::new(
            id,
            title,
            install_path,
            current_exe,
            user_chosen,
            launch_after,
            window,
            cx,
        )
    });
    let rem = window.rem_size();
    let width = (rem * 38.).min((visible_size(window).width - rem * 4.).max(rem * 20.));
    irori_ui::components::open_dialog(window, cx, move |dialog, _, _| {
        dialog.title(heading.clone()).w(width).child(view.clone())
    });
}

struct ExePickerDialog {
    focus: FocusHandle,
    id: GameId,
    title: String,
    install_path: PathBuf,
    current_exe: String,
    user_chosen: bool,
    launch_after: Option<LaunchParams>,
    candidates: Option<Vec<ExecutableCandidate>>,
    selected: usize,
    saving: bool,
}

impl Focusable for ExePickerDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl ExePickerDialog {
    #[allow(
        clippy::too_many_arguments,
        reason = "internal helper takes explicit parameters matching its call site"
    )]
    fn new(
        id: GameId,
        title: String,
        install_path: PathBuf,
        current_exe: String,
        user_chosen: bool,
        launch_after: Option<LaunchParams>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        let b = backend(cx);
        let lookup = id.clone();
        let task = run(cx, async move { b.executable_candidates(&lookup).await });
        cx.spawn_in(window, async move |this, cx| {
            let found = task.await.unwrap_or_default();
            let _ = this.update_in(cx, |this, window, cx| {
                let current_ix = found.iter().position(|c| this.matches_current(&c.rel_path));
                this.selected = current_ix.unwrap_or(0);
                this.candidates = Some(found);
                this.focus.focus(window, cx);
                cx.notify();
            });
        })
        .detach();
        Self {
            focus,
            id,
            title,
            install_path,
            current_exe,
            user_chosen,
            launch_after,
            candidates: None,
            selected: 0,
            saving: false,
        }
    }

    fn matches_current(&self, rel: &Path) -> bool {
        if self.current_exe.trim().is_empty() {
            return false;
        }
        let cur = Path::new(self.current_exe.trim());
        cur == rel
            || cur
                .strip_prefix(&self.install_path)
                .is_ok_and(|stripped| stripped == rel)
    }

    fn save_choice(&mut self, choice: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        self.saving = true;
        cx.notify();
        let b = backend(cx);
        let id = self.id.clone();
        let title = self.title.clone();
        let launch_after = self.launch_after.clone();
        let is_reset = choice.is_none();
        let task = run(cx, async move { b.set_game_executable(&id, choice).await });
        let id_after = self.id.clone();
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = cx.update(|window, cx| match res {
                Ok(()) => {
                    window.close_dialog(cx);
                    if let Some(params) = launch_after {
                        if !is_reset {
                            play_again(id_after, params, &title, window, cx);
                        } else {
                            window.push_notification(
                                Notification::success(t("ui.exe_picker.reset")),
                                cx,
                            );
                        }
                    } else {
                        let msg = if is_reset {
                            t("ui.exe_picker.reset")
                        } else {
                            t("ui.exe_picker.saved")
                        };
                        window.push_notification(Notification::success(msg), cx);
                    }
                }
                Err(e) => {
                    let _ = this.update(cx, |this, cx| {
                        this.saving = false;
                        cx.notify();
                    });
                    window.push_notification(
                        Notification::error(format!("{e:#}")).title(t("ui.exe_picker.save_failed")),
                        cx,
                    );
                }
            });
        })
        .detach();
    }

    fn confirm_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(list) = &self.candidates else {
            return;
        };
        let Some(cand) = list.get(self.selected) else {
            return;
        };
        self.save_choice(Some(cand.rel_string()), window, cx);
    }

    fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let start_dir = self.install_path.clone();
        let prompt = t("ui.exe_picker.browse_prompt");
        let pick = irori_ui::file_picker::pick_file_in_dir(start_dir, prompt, cx);
        cx.spawn_in(window, async move |this, cx| {
            let Some(path) = pick.await else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                let rel = path
                    .strip_prefix(&this.install_path)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .into_owned();
                this.save_choice(Some(rel), window, cx);
            });
        })
        .detach();
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let count = self.candidates.as_ref().map_or(0, Vec::len);
        if count == 0 {
            return;
        }
        let last = count.saturating_sub(1);
        match event.keystroke.key.as_str() {
            "up" => self.selected = self.selected.saturating_sub(1),
            "down" => self.selected = (self.selected + 1).min(last),
            "home" => self.selected = 0,
            "end" => self.selected = last,
            "enter" | "space" => {
                cx.stop_propagation();
                self.confirm_selected(window, cx);
                return;
            }
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }
}

fn candidate_badge(ix: usize, cand: &ExecutableCandidate) -> Option<SharedString> {
    if cand.signals.contains(&ExecutableSignal::ToolPenalty) {
        return Some(t("ui.exe_picker.badge_launcher"));
    }
    if ix == 0
        && matches!(
            cand.source,
            ExecutableSource::Manifest
                | ExecutableSource::EngineLayout
                | ExecutableSource::NameMatch
        )
    {
        return Some(t("ui.exe_picker.badge_recommended"));
    }
    if cand.signals.contains(&ExecutableSignal::WrapperScript) {
        return Some(t("ui.exe_picker.badge_script"));
    }
    None
}

impl Render for ExePickerDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let saving = self.saving;
        let has_selection = self
            .candidates
            .as_ref()
            .is_some_and(|list| list.get(self.selected).is_some());
        let primary_label = if self.launch_after.is_some() {
            t("ui.exe_picker.select_play")
        } else {
            t("ui.exe_picker.select")
        };

        let body = match &self.candidates {
            None => h_flex()
                .gap_2()
                .py_3()
                .items_center()
                .child(Spinner::new().small())
                .child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(t("ui.exe_picker.scanning")),
                )
                .into_any_element(),
            Some(list) if list.is_empty() => div()
                .py_2()
                .text_xs()
                .text_color(muted)
                .child(t("ui.exe_picker.none_found"))
                .into_any_element(),
            Some(list) => max_h_scroll(
                "exe-picker-candidates",
                rems(16.),
                v_flex()
                    .w_full()
                    .gap_1()
                    .children(list.iter().enumerate().map(|(ix, cand)| {
                        let rel = cand.rel_string();
                        let is_current = self.matches_current(&cand.rel_path);
                        let badge = candidate_badge(ix, cand);
                        let rel_click = rel.clone();
                        ListItem::new(ElementId::Name(format!("exe-candidate-{ix}").into()))
                            .py_2()
                            .selected(ix == self.selected)
                            .accessibility_label(rel.clone())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.selected = ix;
                                this.save_choice(Some(rel_click.clone()), window, cx);
                            }))
                            .child(
                                h_flex()
                                    .w_full()
                                    .items_center()
                                    .gap_2()
                                    .child(div().flex_1().min_w_0().text_sm().truncate().child(rel))
                                    .when(is_current, |el| {
                                        el.child(
                                            Tag::secondary()
                                                .xsmall()
                                                .flex_shrink_0()
                                                .child(t("ui.exe_picker.badge_current")),
                                        )
                                    })
                                    .when_some(badge, |el, label| {
                                        el.child(
                                            Tag::secondary().xsmall().flex_shrink_0().child(label),
                                        )
                                    }),
                            )
                    })),
            )
            .into_any_element(),
        };

        v_flex()
            .id("exe-picker-dialog")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .gap_3()
            .child(
                div()
                    .text_sm()
                    .text_color(muted)
                    .child(t("ui.exe_picker.intro")),
            )
            .child(body)
            .child(
                DialogFooter::new()
                    .child(
                        Button::new("exe-picker-browse")
                            .outline()
                            .disabled(saving)
                            .label(t("ui.exe_picker.browse"))
                            .on_click(cx.listener(|this, _, window, cx| this.browse(window, cx))),
                    )
                    .when(self.user_chosen, |footer| {
                        footer.child(
                            Button::new("exe-picker-reset")
                                .ghost()
                                .disabled(saving)
                                .label(t("ui.exe_picker.use_automatic"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.save_choice(None, window, cx)
                                })),
                        )
                    })
                    .child(
                        Button::new("exe-picker-cancel")
                            .ghost()
                            .disabled(saving)
                            .label(t("ui.exe_picker.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .when(has_selection, |footer| {
                        footer.child(
                            Button::new("exe-picker-confirm")
                                .primary()
                                .disabled(saving)
                                .label(primary_label)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.confirm_selected(window, cx)
                                })),
                        )
                    }),
            )
    }
}
