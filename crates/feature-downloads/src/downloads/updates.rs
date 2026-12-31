//! Updates inside the unified downloads page: Irori self-update banner,
//! game updates (which enqueue into the download queue), and in-place or
//! side-by-side component updates (Wine/Proton, translation layers, runtimes,
//! emulators and RetroArch cores).

#[path = "updates_irori.rs"]
mod irori_banner;

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::progress::Progress;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, Size, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Styled as _, Window, div,
};
use irori_core::{GameId, GameInfo, Runner};
use irori_services::{AutoUpdateHold, ComponentKind, ComponentReport, ComponentUpdate};
#[cfg(test)]
use irori_ui::app_update::restart_into_update;
use irori_ui::components::{CapsuleBtn, CapsuleBtnVariant, SectionTitle};
use irori_ui::i18n::{t, t_args};
use irori_ui::state::run_infallible;
use irori_ui::theme::UiColors;
use irori_ui::{backend, models};

use super::{DownloadsView, game_row_body, list_card, list_row, queue};
use crate::common::{cap_btn, cap_icon_btn, card, notify_error};

/// Game update rows rendered per "Show more" step, as a library can hold hundreds.
pub(super) const GAMES_PAGE: usize = 50;

/// Short label for a component's kind.
pub(super) fn kind_label(kind: ComponentKind) -> SharedString {
    match kind {
        ComponentKind::Wine => t("manage.updates.kind.wine"),
        ComponentKind::Translation => t("manage.updates.kind.translation"),
        ComponentKind::Runtime => t("manage.updates.kind.runtime"),
        ComponentKind::Emulator => t("manage.updates.kind.emulator"),
        ComponentKind::Cores => t("manage.updates.kind.cores"),
    }
}

/// Icon representing a component's kind.
fn kind_icon(kind: ComponentKind) -> IconName {
    match kind {
        ComponentKind::Wine => IconName::Wine,
        ComponentKind::Translation => IconName::Layers,
        ComponentKind::Runtime => IconName::Cpu,
        ComponentKind::Emulator => IconName::Joystick,
        ComponentKind::Cores => IconName::Package,
    }
}

/// What automatic updates are waiting for, in a short notice.
pub(super) fn hold_text(hold: &AutoUpdateHold) -> SharedString {
    match hold {
        AutoUpdateHold::Window(from, until) => t_args(
            "manage.updates.waiting_window",
            &[
                ("from", &format!("{from:02}:00")),
                ("until", &format!("{until:02}:00")),
            ],
        ),
        AutoUpdateHold::Metered => t("manage.updates.waiting_metered"),
    }
}

/// Games with an available update, resolved to their library info and sorted by title.
pub(super) fn sorted_games(
    ids: impl Iterator<Item = GameId>,
    cx: &App,
) -> Vec<(GameId, Arc<GameInfo>)> {
    let b = backend(cx);
    let snapshot = models(cx).library.read(cx).snapshot.clone();
    let mut games: Vec<(GameId, Arc<GameInfo>)> = ids
        .map(|id| {
            let game = snapshot
                .get(&id)
                .cloned()
                .or_else(|| b.game(&id))
                .unwrap_or_else(|| queue::placeholder_game(&id, &id.app_name));
            (id, game)
        })
        .collect();
    irori_core::util::sort_by_key(&mut games, |(_, g)| g.title.to_lowercase());
    games
}

impl DownloadsView {
    /// Ask the stores, component sources and GitHub now.
    pub(super) fn check_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.checking {
            return;
        }
        self.checking = true;
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            b.refresh_updates().await;
            b.check_components().await;
            if b.app_update().kind.can_check_manually() {
                b.check_app_update().await?;
            }
            Ok(())
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.checking = false;
                if let Err(e) = result {
                    notify_error(t("manage.updates.check_failed"), &e, window, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn update_game(&self, id: GameId, title: String, cx: &mut Context<Self>) {
        backend(cx).enqueue_update(id, title, Default::default());
    }

    fn ignore_game(&self, id: &GameId, title: &str, window: &mut Window, cx: &mut Context<Self>) {
        backend(cx).ignore_game_updates(id);
        window.push_notification(
            Notification::info(t_args("manage.updates.ignored", &[("title", title)])),
            cx,
        );
    }

    fn update_component(&self, id: String, cx: &mut Context<Self>) {
        let b = backend(cx);
        // Outcomes reach the user as a notice (with rollback shortcut for
        // in-place Wine updates) and inline on the component's row.
        run_infallible(cx, async move {
            let _ = b.update_component(&id).await;
        })
        .detach();
    }

    fn skip_component(&self, id: String, skip: bool, cx: &mut Context<Self>) {
        let b = backend(cx);
        run_infallible(cx, async move { b.skip_component_update(&id, skip).await }).detach();
    }

    fn copy_irori_command(&mut self, command: &str, window: &mut Window, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(command.to_string()));
        self.irori_copied = true;
        cx.notify();
        self.irori_copy_reset = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            let _ = this.update(cx, |this, cx| {
                this.irori_copied = false;
                this.irori_copy_reset = None;
                cx.notify();
            });
        }));
    }

    #[cfg(test)]
    pub(crate) fn trigger_restart_irori_for_test(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        restart_into_update(window, cx).detach();
    }

    /// Alerts from auto-update scheduling or failed store/component checks.
    pub(super) fn render_update_alerts(
        &self,
        report: &ComponentReport,
        failed_stores: &[Runner],
        cx: &App,
    ) -> Vec<AnyElement> {
        let mut alerts = Vec::new();
        if let Some(hold) = report.auto_hold.as_ref() {
            alerts.push(Alert::info("auto-hold", hold_text(hold)).into_any_element());
        }
        for (ix, runner) in failed_stores.iter().enumerate() {
            let store = irori_ui::i18n::runner_name(runner);
            alerts.push(
                Alert::warning(
                    ElementId::Name(format!("update-check-{ix}").into()),
                    t_args(
                        "manage.updates.store_check_failed",
                        &[("store", store.as_str())],
                    ),
                )
                .into_any_element(),
            );
        }
        if let Some(banner) = crate::common::github_rate_limit_banner_for_reset(
            "component-rate-limit",
            report.rate_limited_until,
            Some(t("manage.updates.component_check_failed")),
            cx,
        ) {
            alerts.push(banner);
        }
        if let Some(err) = report.check_errors.first() {
            alerts.push(
                Alert::warning("component-check", err.clone())
                    .title(t("manage.updates.component_check_failed"))
                    .into_any_element(),
            );
        }
        alerts
    }

    fn render_game_update(
        &self,
        ix: usize,
        id: GameId,
        game: Arc<GameInfo>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let queued = models(cx)
            .downloads
            .read(cx)
            .queue
            .active
            .iter()
            .any(|i| i.id == id);
        let c = UiColors::of(cx);
        let key = id.key();
        let open_key = format!("game-update-open-{key}");
        let open_id = id.clone();
        let title = game.title.clone();
        let actions: Vec<AnyElement> = if queued {
            vec![
                div()
                    .text_xs()
                    .text_color(c.muted)
                    .child(t("manage.updates.in_queue"))
                    .into_any_element(),
            ]
        } else {
            let (update_id, update_title) = (id.clone(), title.clone());
            let (ignore_id, ignore_title) = (id.clone(), title.clone());
            vec![
                CapsuleBtn {
                    tooltip: Some(t("manage.updates.ignore_tooltip")),
                    ..cap_btn(
                        ElementId::Name(format!("ignore-{key}").into()),
                        CapsuleBtnVariant::Ghost,
                        None,
                        t("manage.updates.ignore"),
                        cx.listener(move |this, _, window, cx| {
                            this.ignore_game(&ignore_id, &ignore_title, window, cx)
                        }),
                    )
                }
                .into_any_element(),
                cap_btn(
                    ElementId::Name(format!("queue-update-{key}").into()),
                    CapsuleBtnVariant::Outline,
                    None,
                    t("manage.updates.update"),
                    cx.listener(move |this, _, _, cx| {
                        this.update_game(update_id.clone(), update_title.clone(), cx)
                    }),
                )
                .into_any_element(),
            ]
        };
        let detail = queue::store_label(id.runner);
        list_row(ElementId::Name(format!("game-update-{key}").into()), ix, &c)
            .debug_selector(move || format!("update-{key}"))
            .w_full()
            .child(game_row_body(
                ElementId::Name(open_key.into()),
                None,
                open_id,
                game,
                title,
                (
                    div()
                        .text_sm()
                        .truncate()
                        .text_color(c.muted)
                        .child(detail)
                        .into_any_element(),
                    None,
                ),
                cx,
            ))
            .child(h_flex().flex_shrink_0().gap_2().children(actions))
            .into_any_element()
    }

    pub(super) fn render_game_updates(
        &self,
        games: Vec<(GameId, Arc<GameInfo>)>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if games.is_empty() {
            return None;
        }
        let total = games.len();
        let shown = total.min(self.games_shown);
        let more = total > shown;
        let rows: Vec<AnyElement> = games
            .into_iter()
            .take(shown)
            .enumerate()
            .map(|(ix, (id, game))| self.render_game_update(ix, id, game, cx))
            .collect();
        let heading = format!("{} · {total}", t("manage.updates.section.games"));
        Some(
            v_flex()
                .gap_2()
                .child(super::section_header(SectionTitle::new(heading)))
                .child(list_card(cx).children(rows))
                .when(more, |this| {
                    this.child(h_flex().justify_center().child(CapsuleBtn {
                        on_click: Some(Box::new(cx.listener(|this, _, _, cx| {
                            this.games_shown += GAMES_PAGE;
                            cx.notify();
                        }))),
                        ..CapsuleBtn::ghost("updates-more", t("manage.updates.show_more"))
                    }))
                })
                .into_any_element(),
        )
    }

    fn render_component(
        &self,
        update: &ComponentUpdate,
        running: bool,
        percent: Option<f32>,
        error: Option<String>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let id = update.id.clone();
        let element = |name: &str| ElementId::Name(format!("{name}-{id}").into());

        let icon_box = div()
            .p_2()
            .rounded(cx.theme().radius)
            .bg(c.muted_bg)
            .flex_shrink_0()
            .child(
                Icon::new(kind_icon(update.kind))
                    .small()
                    .text_color(c.muted),
            );

        let mut actions: Vec<AnyElement> = Vec::new();
        let detail = if update.external {
            format!(
                "{} · {}",
                t("manage.updates.updated_by_flatpak"),
                update.latest
            )
        } else {
            if let Some(url) = update.notes_url.clone() {
                actions.push(
                    cap_icon_btn(
                        element("notes"),
                        Size::Small,
                        IconName::ExternalLink,
                        t("manage.updates.release_notes"),
                        move |_, _, cx| {
                            if let Some(url) = irori_ui::web_url(&url) {
                                cx.open_url(&url);
                            }
                        },
                    )
                    .into_any_element(),
                );
            }
            if running {
                let target = id.clone();
                actions.push(
                    cap_btn(
                        element("cancel"),
                        CapsuleBtnVariant::Ghost,
                        None,
                        t("manage.updates.cancel"),
                        move |_, _, cx| backend(cx).cancel_component_update(&target),
                    )
                    .into_any_element(),
                );
                actions.push(
                    CapsuleBtn {
                        loading: true,
                        label: Some(match percent {
                            Some(p) => t_args(
                                "manage.updates.updating_percent",
                                &[("percent", &format!("{p:.0}"))],
                            ),
                            None => t("manage.updates.updating"),
                        }),
                        ..CapsuleBtn::new(element("updating"), CapsuleBtnVariant::Outline)
                    }
                    .into_any_element(),
                );
            } else if update.skipped {
                let target = id.clone();
                actions.push(
                    cap_btn(
                        element("unskip"),
                        CapsuleBtnVariant::Ghost,
                        None,
                        t("manage.updates.unskip"),
                        cx.listener(move |this, _, _, cx| {
                            this.skip_component(target.clone(), false, cx)
                        }),
                    )
                    .into_any_element(),
                );
            } else {
                let (skip, install) = (id.clone(), id.clone());
                actions.push(
                    cap_btn(
                        element("skip"),
                        CapsuleBtnVariant::Ghost,
                        None,
                        t("manage.updates.skip"),
                        cx.listener(move |this, _, _, cx| {
                            this.skip_component(skip.clone(), true, cx)
                        }),
                    )
                    .into_any_element(),
                );
                actions.push(
                    cap_btn(
                        element("update"),
                        CapsuleBtnVariant::Outline,
                        None,
                        t("manage.updates.update"),
                        cx.listener(move |this, _, _, cx| {
                            this.update_component(install.clone(), cx)
                        }),
                    )
                    .into_any_element(),
                );
            }

            let mut d = format!("{} → {}", update.installed, update.latest);
            if update.in_place {
                d = format!("{d} · {}", t("manage.updates.replaces_build"));
            }
            if update.skipped {
                d = format!("{d} · {}", t("manage.updates.skipped"));
            }
            d
        };

        let selector_id = id.clone();
        v_flex()
            .when(!update.external, |col| {
                col.debug_selector(move || format!("component-update-{selector_id}"))
            })
            .gap_2()
            .child(
                h_flex()
                    .w_full()
                    .gap_3()
                    .items_center()
                    .child(icon_box)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .min_w_0()
                                    .child(
                                        div().font_medium().truncate().child(update.name.clone()),
                                    )
                                    .child(
                                        Tag::secondary().xsmall().child(kind_label(update.kind)),
                                    ),
                            )
                            .child(div().text_xs().truncate().text_color(c.muted).child(detail))
                            .when_some(error.filter(|_| !update.external), |this, e| {
                                this.child(div().text_xs().text_color(c.danger).child(e))
                            }),
                    )
                    .when(!actions.is_empty(), |row| {
                        row.child(h_flex().flex_shrink_0().gap_2().children(actions))
                    }),
            )
            .when_some(
                percent.filter(|_| running && !update.external),
                |this, p| this.child(Progress::new(element("progress")).value(p)),
            )
            .into_any_element()
    }

    pub(super) fn render_component_updates(
        &self,
        report: &ComponentReport,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if report.updates.is_empty() {
            return None;
        }
        let muted = cx.theme().muted_foreground;
        let show_side_by_side_note = report
            .updates
            .iter()
            .any(|u| u.kind == ComponentKind::Wine && !u.in_place);
        let rows: Vec<AnyElement> = report
            .updates
            .iter()
            .map(|u| {
                let running = report.running.contains(&u.id);
                let percent = report.progress.get(&u.id).copied();
                let error = report.failed.get(&u.id).cloned();
                self.render_component(u, running, percent, error, cx)
            })
            .collect();
        let heading = format!(
            "{} · {}",
            t("manage.updates.section.components"),
            report.updates.len()
        );
        Some(
            v_flex()
                .gap_2()
                .child(super::section_header(SectionTitle::new(heading)))
                .when(show_side_by_side_note, |this| {
                    this.child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(t("manage.updates.components_note")),
                    )
                })
                .child(card(cx).children(rows))
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kind_labels_use_concise_copy() {
        crate::i18n::register();
        assert_eq!(kind_label(ComponentKind::Wine), "Wine / Proton");
        assert_eq!(kind_label(ComponentKind::Translation), "Translation");
        assert_eq!(kind_label(ComponentKind::Cores), "Cores");
        assert_eq!(kind_label(ComponentKind::Emulator), "Emulator");
        assert_eq!(kind_label(ComponentKind::Runtime), "Runtime");
    }

    #[test]
    fn hold_texts_format_window_and_metered() {
        crate::i18n::register();
        assert_eq!(
            hold_text(&AutoUpdateHold::Metered),
            "Auto-updates paused on metered connection"
        );
        assert_eq!(
            hold_text(&AutoUpdateHold::Window(2, 6)),
            "Auto-updates scheduled for 02:00–06:00"
        );
    }
}
