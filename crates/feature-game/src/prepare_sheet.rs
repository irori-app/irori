//! Sheets for first-launch preparation outcomes (only shown when a prerequisite
//! fails) and 1-click selection of bundled redistributables in non-manifested
//! games (itch.io, ZOOM Platform, sideloaded).

use std::collections::HashSet;
use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::{
    App, AppContext as _, Context, IntoElement, ParentElement as _, Render, SharedString,
    Styled as _, Window, div, rems,
};
use irori_core::{GameId, PrepareReport, PrepareStepOutcome};
use irori_services::troubleshoot::{BundledRedist, RedistMatch};
use irori_services::{FirstLaunchOffer, LaunchParams};
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};

use crate::load::Load;
use crate::ops;

/// Open the one-time first-launch prompt on `Play`, letting the player choose
/// between `Prepare for first launch` and `Play directly`. Kept if a launch
/// crashes; permanently skipped once the game opens without errors.
pub fn open_first_launch_prompt(
    id: GameId,
    params: LaunchParams,
    offer: FirstLaunchOffer,
    window: &mut Window,
    cx: &mut App,
) {
    crate::i18n::register();
    let title = backend(cx)
        .game(&id)
        .map(|g| g.title.clone())
        .unwrap_or_else(|| id.app_name.to_string());
    let dialog_title = t_args("game.prepare.prompt_title", &[("title", &title)]);
    let view = cx.new(|_| FirstLaunchPrompt { id, params, offer });
    let width = window.rem_size() * 34.;
    window.open_dialog(cx, move |dialog, _, _| {
        dialog
            .title(dialog_title.clone())
            .width(width)
            .child(view.clone())
    });
}

struct FirstLaunchPrompt {
    id: GameId,
    params: LaunchParams,
    offer: FirstLaunchOffer,
}

impl Render for FirstLaunchPrompt {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let id_play = self.id.clone();
        let params_play = self.params.clone();
        let id_prep = self.id.clone();
        let bundled_paths: Vec<PathBuf> = self
            .offer
            .matched_bundled
            .iter()
            .map(|r| r.rel_path.clone())
            .collect();
        let body = if !self.offer.matched_bundled.is_empty() {
            let names = self
                .offer
                .matched_bundled
                .iter()
                .map(|r| r.label.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            t_args(
                "game.prepare.prompt_body_bundled",
                &[
                    ("count", &self.offer.matched_bundled.len().to_string()),
                    ("items", &names),
                ],
            )
        } else {
            t("game.prepare.prompt_body")
        };

        let mut content = v_flex().gap_4();
        if self.offer.after_crash {
            content = content.child(
                Alert::warning(
                    "first-launch-after-crash",
                    t("game.prepare.prompt_after_crash"),
                )
                .small(),
            );
        }
        content
            .child(div().text_sm().text_color(muted).child(body))
            .child(
                h_flex()
                    .w_full()
                    .justify_end()
                    .gap_2()
                    .pt_2()
                    .child(
                        Button::new("first-launch-cancel")
                            .ghost()
                            .label(t("game.common.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("first-launch-play-directly")
                            .outline()
                            .icon(IconName::Play)
                            .label(t("game.prepare.play_directly"))
                            .on_click(move |_, window, cx| {
                                let id = id_play.clone();
                                let params = params_play.clone();
                                let handle = window.window_handle();
                                cx.defer(move |cx| {
                                    let _ = handle.update(cx, |_, window, cx| {
                                        window.close_dialog(cx);
                                        ops::play_with_direct(&id, params, window, cx).detach();
                                    });
                                });
                            }),
                    )
                    .child(
                        Button::new("first-launch-prepare")
                            .primary()
                            .icon(IconName::Wrench)
                            .label(t("game.menu.prepare_first_launch"))
                            .on_click(move |_, window, cx| {
                                let id = id_prep.clone();
                                let paths = bundled_paths.clone();
                                let handle = window.window_handle();
                                cx.defer(move |cx| {
                                    let _ = handle.update(cx, |_, window, cx| {
                                        window.close_dialog(cx);
                                        ops::prepare_with_bundled(&id, paths, window, cx).detach();
                                    });
                                });
                            }),
                    ),
            )
    }
}

/// Open the result sheet after [`ops::prepare_game`] or
/// [`ops::install_bundled_redists`] encounters one or more failed steps.
pub fn open_prepare_result_sheet(
    id: GameId,
    report: PrepareReport,
    window: &mut Window,
    cx: &mut App,
) {
    let title = backend(cx)
        .game(&id)
        .map(|g| g.title.clone())
        .unwrap_or_else(|| id.app_name.to_string());
    let sheet_title = t_args("game.prepare.failed_title", &[("title", &title)]);
    let view = cx.new(|_| PrepareResultSheet { id, report });
    window.open_sheet(cx, move |sheet, _, _| {
        sheet
            .title(sheet_title.clone())
            .size(rems(36.))
            .child(view.clone())
    });
}

struct PrepareResultSheet {
    id: GameId,
    report: PrepareReport,
}

impl Render for PrepareResultSheet {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let border = theme.border;
        let muted = theme.muted_foreground;
        let ok = theme.success;
        let fail = theme.danger;

        let summary = self
            .report
            .failed_steps()
            .next()
            .map(|step| match &step.outcome {
                PrepareStepOutcome::Failed { reason } => t_args(
                    "game.prepare.failed_summary",
                    &[("item", &step.label), ("reason", reason)],
                ),
                _ => t("game.prepare.failed_generic"),
            })
            .unwrap_or_else(|| t("game.prepare.failed_generic"));

        let rows = self.report.steps.iter().map(|step| {
            let (status_text, color) = match &step.outcome {
                PrepareStepOutcome::Installed => (t("game.prepare.step_installed"), ok),
                PrepareStepOutcome::AlreadyDone => (t("game.prepare.step_already_done"), muted),
                PrepareStepOutcome::Skipped { .. } => (t("game.prepare.step_skipped"), muted),
                PrepareStepOutcome::Failed { reason } => (
                    t_args("game.prepare.step_failed", &[("reason", reason)]),
                    fail,
                ),
            };
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap_3()
                .py_2()
                .border_b_1()
                .border_color(border)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .child(step.label.clone()),
                )
                .child(
                    div()
                        .text_xs()
                        .font_semibold()
                        .text_color(color)
                        .child(status_text),
                )
        });

        let id_log = self.id.clone();
        let id_play = self.id.clone();
        let id_retry = self.id.clone();

        v_flex()
            .w_full()
            .gap_4()
            .child(Alert::error("prepare-failed-alert", summary))
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(t("game.prepare.failed_saved_note")),
            )
            .child(v_flex().w_full().children(rows))
            .child(
                h_flex()
                    .w_full()
                    .justify_end()
                    .flex_wrap()
                    .gap_2()
                    .pt_2()
                    .child(
                        Button::new("prepare-open-log")
                            .outline()
                            .icon(IconName::Stethoscope)
                            .label(t("game.menu.diagnostics"))
                            .on_click(move |_, window, cx| {
                                let id = id_log.clone();
                                let handle = window.window_handle();
                                cx.defer(move |cx| {
                                    let _ = handle.update(cx, |_, window, cx| {
                                        window.close_sheet(cx);
                                        crate::open_diagnostics(id, window, cx);
                                    });
                                });
                            }),
                    )
                    .child(
                        Button::new("prepare-play-anyway")
                            .outline()
                            .icon(IconName::Play)
                            .label(t("game.prepare.play_anyway"))
                            .on_click(move |_, window, cx| {
                                let id = id_play.clone();
                                let handle = window.window_handle();
                                cx.defer(move |cx| {
                                    let _ = handle.update(cx, |_, window, cx| {
                                        window.close_sheet(cx);
                                        ops::play_with_direct(
                                            &id,
                                            LaunchParams::default(),
                                            window,
                                            cx,
                                        )
                                        .detach();
                                    });
                                });
                            }),
                    )
                    .child(
                        Button::new("prepare-retry")
                            .primary()
                            .icon(IconName::RefreshCw)
                            .label(t("game.prepare.retry"))
                            .on_click(move |_, window, cx| {
                                let id = id_retry.clone();
                                let handle = window.window_handle();
                                cx.defer(move |cx| {
                                    let _ = handle.update(cx, |_, window, cx| {
                                        window.close_sheet(cx);
                                        ops::prepare_game(&id, window, cx).detach();
                                    });
                                });
                            }),
                    ),
            )
    }
}

/// Open the 1-click selector for bundled redistributables inside a game's
/// install directory (itch.io, ZOOM Platform, sideloaded).
pub fn open_bundled_redists_sheet(id: GameId, window: &mut Window, cx: &mut App) {
    let title = backend(cx)
        .game(&id)
        .map(|g| g.title.clone())
        .unwrap_or_else(|| id.app_name.to_string());
    let sheet_title = t_args("game.prepare.bundled_title", &[("title", &title)]);
    let view = cx.new(|cx| BundledRedistsSheet::new(id, window, cx));
    window.open_sheet(cx, move |sheet, _, _| {
        sheet
            .title(sheet_title.clone())
            .size(rems(36.))
            .child(view.clone())
    });
}

struct BundledRedistsSheet {
    id: GameId,
    items: Load<Vec<BundledRedist>>,
    selected: HashSet<PathBuf>,
}

impl BundledRedistsSheet {
    fn new(id: GameId, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            id,
            items: Load::Loading,
            selected: HashSet::new(),
        };
        this.load(window, cx);
        this
    }

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let id = self.id.clone();
        let task = irori_ui::run(cx, async move { Ok(b.bundled_redists(&id).await) });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if let Ok(list) = &result {
                    this.selected = list
                        .iter()
                        .filter(|r| {
                            !r.already_installed && r.match_kind == RedistMatch::RequiredByImports
                        })
                        .map(|r| r.rel_path.clone())
                        .collect();
                }
                this.items = Load::from_result(result);
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for BundledRedistsSheet {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let border = theme.border;
        let muted = theme.muted_foreground;

        let body = match &self.items {
            Load::Idle | Load::Loading => div()
                .text_sm()
                .text_color(muted)
                .child(t("game.prepare.bundled_scanning"))
                .into_any_element(),
            Load::Failed(err) => Alert::error("bundled-scan-error", err.clone()).into_any_element(),
            Load::Ready(list) if list.is_empty() => div()
                .text_sm()
                .text_color(muted)
                .child(t("game.prepare.bundled_empty"))
                .into_any_element(),
            Load::Ready(list) => {
                let rows = list.iter().enumerate().map(|(ix, item)| {
                    let checked = self.selected.contains(&item.rel_path);
                    let path = item.rel_path.clone();
                    let note = if item.already_installed {
                        t("game.prepare.step_already_done")
                    } else if item.match_kind == RedistMatch::RequiredByImports {
                        t("game.prepare.bundled_matched")
                    } else {
                        t("game.prepare.bundled_optional")
                    };
                    let subtitle = format!("{} · {}", note, item.rel_path.display());
                    v_flex()
                        .w_full()
                        .gap_1()
                        .py_2()
                        .border_b_1()
                        .border_color(border)
                        .child(
                            Checkbox::new(SharedString::from(format!("bundled-redist-{ix}")))
                                .label(item.label.clone())
                                .checked(checked)
                                .on_click(cx.listener(move |this, v: &bool, _, cx| {
                                    if *v {
                                        this.selected.insert(path.clone());
                                    } else {
                                        this.selected.remove(&path);
                                    }
                                    cx.notify();
                                })),
                        )
                        .child(
                            div()
                                .pl_6()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .text_color(muted)
                                .child(subtitle),
                        )
                });
                v_flex().w_full().children(rows).into_any_element()
            }
        };

        let count = self.selected.len();
        let selected: Vec<PathBuf> = self.selected.iter().cloned().collect();
        let id = self.id.clone();

        v_flex()
            .w_full()
            .gap_4()
            .child(
                div()
                    .text_sm()
                    .text_color(muted)
                    .child(t("game.prepare.bundled_intro")),
            )
            .child(body)
            .child(
                h_flex()
                    .w_full()
                    .justify_end()
                    .flex_wrap()
                    .gap_2()
                    .pt_2()
                    .child(
                        Button::new("bundled-cancel")
                            .outline()
                            .label(t("game.common.cancel"))
                            .on_click(|_, window, cx| {
                                let handle = window.window_handle();
                                cx.defer(move |cx| {
                                    let _ = handle.update(cx, |_, window, cx| {
                                        window.close_sheet(cx);
                                    });
                                });
                            }),
                    )
                    .child(
                        Button::new("bundled-install")
                            .primary()
                            .icon(IconName::Wrench)
                            .disabled(count == 0)
                            .label(t_args(
                                "game.prepare.install_count",
                                &[("count", &count.to_string())],
                            ))
                            .on_click(move |_, window, cx| {
                                let id = id.clone();
                                let paths = selected.clone();
                                let handle = window.window_handle();
                                cx.defer(move |cx| {
                                    let _ = handle.update(cx, |_, window, cx| {
                                        window.close_sheet(cx);
                                        ops::install_bundled_redists(&id, paths, window, cx)
                                            .detach();
                                    });
                                });
                            }),
                    ),
            )
    }
}
