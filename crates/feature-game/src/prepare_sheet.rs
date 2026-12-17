//! Sheets for first-launch preparation outcomes (only shown when a prerequisite
//! fails) and 1-click selection of bundled redistributables in non-manifested
//! games (itch.io, ZOOM Platform, sideloaded).

use std::collections::HashSet;
use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::{
    App, AppContext as _, Context, IntoElement, ParentElement as _, Render, SharedString,
    Styled as _, Window,
};
use irori_core::{GameId, PrepareReport, PrepareStepOutcome};
use irori_services::troubleshoot::{BundledRedist, RedistMatch};
use irori_services::{FirstLaunchOffer, LaunchParams};
use irori_ui::backend;
use irori_ui::components::{
    CapsuleBtn, PillTone, SectionCard, close_modal_button, inline_empty_state, key_value_row,
    modal_footer,
};
use irori_ui::i18n::{t, t_args};

use crate::load::Load;
use crate::ops::{self, muted_sm, muted_xs, open_entity_modal, open_entity_sheet, title_of};

fn defer_after_dialog(
    window: &mut Window,
    cx: &mut App,
    action: impl FnOnce(&mut Window, &mut App) + 'static,
) {
    window.defer(cx, move |window, cx| {
        window.close_dialog(cx);
        action(window, cx);
    });
}

fn defer_after_sheet(
    window: &mut Window,
    cx: &mut App,
    action: impl FnOnce(&mut Window, &mut App) + 'static,
) {
    window.defer(cx, move |window, cx| {
        window.close_sheet(cx);
        action(window, cx);
    });
}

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
    let title = title_of(&id, cx);
    let view = cx.new(|_| FirstLaunchPrompt { id, params, offer });
    open_entity_modal(
        t_args("game.prepare.prompt_title", &[("title", &title)]),
        34.0,
        view,
        window,
        cx,
    );
}

struct FirstLaunchPrompt {
    id: GameId,
    params: LaunchParams,
    offer: FirstLaunchOffer,
}

impl Render for FirstLaunchPrompt {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (id_play, params_play, id_prep) =
            (self.id.clone(), self.params.clone(), self.id.clone());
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

        v_flex()
            .gap_4()
            .children(self.offer.after_crash.then(|| {
                Alert::warning(
                    "first-launch-after-crash",
                    t("game.prepare.prompt_after_crash"),
                )
                .small()
            }))
            .child(muted_sm(body, cx))
            .child(modal_footer(
                None,
                vec![
                    close_modal_button("first-launch-cancel", t("game.common.cancel")),
                    CapsuleBtn {
                        icon: Some(IconName::Play),
                        on_click: Some(Box::new(move |_, window, cx| {
                            let (id, params) = (id_play.clone(), params_play.clone());
                            defer_after_dialog(window, cx, move |w, cx| {
                                ops::play_with_direct(&id, params, w, cx).detach();
                            });
                        })),
                        ..CapsuleBtn::outline(
                            "first-launch-play-directly",
                            t("game.prepare.play_directly"),
                        )
                    }
                    .into_any_element(),
                    CapsuleBtn {
                        icon: Some(IconName::Wrench),
                        on_click: Some(Box::new(move |_, window, cx| {
                            let (id, paths) = (id_prep.clone(), bundled_paths.clone());
                            defer_after_dialog(window, cx, move |w, cx| {
                                ops::prepare_with_bundled(&id, paths, w, cx).detach();
                            });
                        })),
                        ..CapsuleBtn::primary(
                            "first-launch-prepare",
                            t("game.menu.prepare_first_launch"),
                        )
                    }
                    .into_any_element(),
                ],
                cx,
            ))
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
    let title = title_of(&id, cx);
    let view = cx.new(|_| PrepareResultSheet { id, report });
    open_entity_sheet(
        t_args("game.prepare.failed_title", &[("title", &title)]),
        36.0,
        view,
        window,
        cx,
    );
}

struct PrepareResultSheet {
    id: GameId,
    report: PrepareReport,
}

impl Render for PrepareResultSheet {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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

        let rows = self
            .report
            .steps
            .iter()
            .map(|step| {
                let (status_text, tone) = match &step.outcome {
                    PrepareStepOutcome::Installed => {
                        (t("game.prepare.step_installed"), Some(PillTone::Success))
                    }
                    PrepareStepOutcome::AlreadyDone => (t("game.prepare.step_already_done"), None),
                    PrepareStepOutcome::Skipped { .. } => (t("game.prepare.step_skipped"), None),
                    PrepareStepOutcome::Failed { reason } => (
                        t_args("game.prepare.step_failed", &[("reason", reason)]),
                        Some(PillTone::Danger),
                    ),
                };
                key_value_row(
                    step.label.clone().into(),
                    status_text,
                    false,
                    tone,
                    None,
                    cx,
                )
                .into_any_element()
            })
            .collect();

        let (id_log, id_play, id_retry) = (self.id.clone(), self.id.clone(), self.id.clone());

        v_flex()
            .w_full()
            .gap_4()
            .child(Alert::error("prepare-failed-alert", summary))
            .child(muted_xs(t("game.prepare.failed_saved_note"), cx))
            .child(SectionCard::new().rows(rows))
            .child(
                h_flex()
                    .w_full()
                    .justify_end()
                    .flex_wrap()
                    .gap_2()
                    .pt_2()
                    .child(CapsuleBtn {
                        icon: Some(IconName::Stethoscope),
                        on_click: Some(Box::new(move |_, window, cx| {
                            let id = id_log.clone();
                            defer_after_sheet(window, cx, move |w, cx| {
                                crate::open_diagnostics(id, w, cx);
                            });
                        })),
                        ..CapsuleBtn::outline("prepare-open-log", t("game.menu.diagnostics"))
                    })
                    .child(CapsuleBtn {
                        icon: Some(IconName::Play),
                        on_click: Some(Box::new(move |_, window, cx| {
                            let id = id_play.clone();
                            defer_after_sheet(window, cx, move |w, cx| {
                                ops::play_with_direct(&id, LaunchParams::default(), w, cx).detach();
                            });
                        })),
                        ..CapsuleBtn::outline("prepare-play-anyway", t("game.prepare.play_anyway"))
                    })
                    .child(CapsuleBtn {
                        icon: Some(IconName::RefreshCw),
                        on_click: Some(Box::new(move |_, window, cx| {
                            let id = id_retry.clone();
                            defer_after_sheet(window, cx, move |w, cx| {
                                ops::prepare_game(&id, w, cx).detach();
                            });
                        })),
                        ..CapsuleBtn::primary("prepare-retry", t("game.prepare.retry"))
                    }),
            )
    }
}

/// Open the 1-click selector for bundled redistributables inside a game's
/// install directory (itch.io, ZOOM Platform, sideloaded).
pub fn open_bundled_redists_sheet(id: GameId, window: &mut Window, cx: &mut App) {
    let title = title_of(&id, cx);
    let view = cx.new(|cx| BundledRedistsSheet::new(id, window, cx));
    open_entity_sheet(
        t_args("game.prepare.bundled_title", &[("title", &title)]),
        36.0,
        view,
        window,
        cx,
    );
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
        let (b, id) = (backend(cx), self.id.clone());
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
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = match &self.items {
            Load::Idle | Load::Loading => inline_empty_state(
                IconName::Search,
                t("game.prepare.bundled_scanning"),
                None,
                cx,
            )
            .into_any_element(),
            Load::Failed(err) => Alert::error("bundled-scan-error", err.clone()).into_any_element(),
            Load::Ready(list) if list.is_empty() => {
                inline_empty_state(IconName::Info, t("game.prepare.bundled_empty"), None, cx)
                    .into_any_element()
            }
            Load::Ready(list) => {
                let rows = list
                    .iter()
                    .enumerate()
                    .map(|(ix, item)| {
                        let checked = self.selected.contains(&item.rel_path);
                        let path = item.rel_path.clone();
                        let note = if item.already_installed {
                            t("game.prepare.step_already_done")
                        } else if item.match_kind == RedistMatch::RequiredByImports {
                            t("game.prepare.bundled_matched")
                        } else {
                            t("game.prepare.bundled_optional")
                        };
                        v_flex()
                            .w_full()
                            .gap_1()
                            .px_4()
                            .py_2p5()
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
                                muted_xs(format!("{note} · {}", item.rel_path.display()), cx)
                                    .pl_6()
                                    .min_w_0()
                                    .truncate(),
                            )
                            .into_any_element()
                    })
                    .collect();
                SectionCard::new().rows(rows).into_any_element()
            }
        };

        let count = self.selected.len();
        let selected: Vec<PathBuf> = self.selected.iter().cloned().collect();
        let id = self.id.clone();

        v_flex()
            .w_full()
            .gap_4()
            .child(muted_sm(t("game.prepare.bundled_intro"), cx))
            .child(body)
            .child(
                h_flex()
                    .w_full()
                    .justify_end()
                    .flex_wrap()
                    .gap_2()
                    .pt_2()
                    .child(CapsuleBtn {
                        on_click: Some(Box::new(|_, window, cx| {
                            defer_after_sheet(window, cx, |_, _| {});
                        })),
                        ..CapsuleBtn::outline("bundled-cancel", t("game.common.cancel"))
                    })
                    .child(CapsuleBtn {
                        icon: Some(IconName::Wrench),
                        disabled: count == 0,
                        on_click: Some(Box::new(move |_, window, cx| {
                            let (id, paths) = (id.clone(), selected.clone());
                            defer_after_sheet(window, cx, move |w, cx| {
                                ops::install_bundled_redists(&id, paths, w, cx).detach();
                            });
                        })),
                        ..CapsuleBtn::primary(
                            "bundled-install",
                            t_args(
                                "game.prepare.install_count",
                                &[("count", &count.to_string())],
                            ),
                        )
                    }),
            )
    }
}
