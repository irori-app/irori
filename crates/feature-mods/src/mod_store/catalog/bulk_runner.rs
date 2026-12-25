//! Selection actions, sequential queue execution, FOMOD pause/resume, and
//! summary reporting for bulk installs in `Stores > Mods`.

use std::path::PathBuf;

use gpui_kit::{App, Context, Modifiers, Window};
use irori_core::GameId;
use irori_services_mods::{
    InstallOutcome, ModProgress, ModStoreCard, ModsServiceExt as _, StoreInstallOutcome,
    StoreModProviderKind,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, run};

use crate::common::{notify_info, notify_success, notify_warning};

use super::super::bulk::{
    BulkFailureReport, BulkItem, BulkPlan, BulkQueue, BulkSummary, default_cap,
};
use super::super::selection::{MAX_BULK_ITEMS, card_skip_reason};
use super::super::{CatalogLoad, ModStoreSection, WorkshopScope, fomod};
use super::bulk_bar::open_bulk_confirm_modal;

enum BulkStepOutcome {
    Store(StoreInstallOutcome),
    Archive(InstallOutcome),
}

impl ModStoreSection {
    pub(in super::super) fn is_bulk_running_for_selected(&self) -> bool {
        self.bulk
            .as_ref()
            .is_some_and(|q| self.selected_game.as_ref() == Some(&q.game))
    }

    pub(in super::super) fn can_bulk_select(&self, cx: &App) -> bool {
        let installed = self.selected_game_info().is_some_and(|g| g.is_installed);
        let workshop_sub = self.provider == StoreModProviderKind::SteamWorkshop
            && self.workshop_scope == WorkshopScope::Subscribed;
        installed
            && !workshop_sub
            && !super::super::collections::is_collections_view(self)
            && !self.is_selected_running(cx)
            && self.bulk.is_none()
            && matches!(self.catalog, CatalogLoad::Ready(_))
    }

    pub(super) fn toggle_bulk_select_mode(&mut self, cx: &mut Context<Self>) {
        if self.selection.is_active() {
            self.selection.end();
        } else if self.can_bulk_select(cx) {
            self.selection.start();
        }
        cx.notify();
    }

    pub(in super::super) fn select_all_eligible(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_bulk_select(cx) {
            return;
        }
        let outcome = self.selection.select_all(&self.cached_filtered_cards);
        if outcome.capped {
            notify_info(
                t_args(
                    "manage.mod_store.bulk.cap_reached",
                    &[("max", &MAX_BULK_ITEMS.to_string())],
                ),
                window,
                cx,
            );
        }
        cx.notify();
    }

    pub(super) fn clear_bulk_selection(&mut self, cx: &mut Context<Self>) {
        self.selection.clear();
        cx.notify();
    }

    pub(super) fn handle_card_click(
        &mut self,
        card: ModStoreCard,
        modifiers: Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let want_select = self.selection.is_active() || modifiers.secondary() || modifiers.shift;
        if want_select {
            if !self.can_bulk_select(cx) || card_skip_reason(&card).is_some() {
                return;
            }
            let outcome = if modifiers.shift {
                self.selection
                    .extend_to(&card.id, &self.cached_filtered_cards)
            } else {
                self.selection.toggle(&card.id, &self.cached_filtered_cards)
            };
            if outcome.capped {
                notify_info(
                    t_args(
                        "manage.mod_store.bulk.cap_reached",
                        &[("max", &MAX_BULK_ITEMS.to_string())],
                    ),
                    window,
                    cx,
                );
            }
            cx.notify();
            return;
        }
        self.open_detail_page(card, window, cx);
    }

    pub(super) fn request_bulk_install_from_selection(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_bulk_select(cx) {
            return;
        }
        let Some(game) = self.selected_game_info() else {
            return;
        };
        let picked = self.selection.picked(&self.cached_filtered_cards);
        let plan = BulkPlan::from_cards(picked, default_cap());
        self.dispatch_bulk_plan(game.id(), game.title.clone(), plan, window, cx);
    }

    pub(in super::super) fn request_bulk_install_archives(
        &mut self,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.bulk.is_some() || self.is_selected_running(cx) {
            return;
        }
        let Some(game) = self.selected_game_info().filter(|g| g.is_installed) else {
            return;
        };
        let plan = BulkPlan::from_archives(paths, default_cap());
        if plan.skipped > 0 {
            notify_info(
                t_args(
                    "manage.mod_store.bulk.cap_reached",
                    &[("max", &MAX_BULK_ITEMS.to_string())],
                ),
                window,
                cx,
            );
        }
        self.dispatch_bulk_plan(game.id(), game.title.clone(), plan, window, cx);
    }

    fn dispatch_bulk_plan(
        &mut self,
        game_id: GameId,
        game_title: String,
        plan: BulkPlan,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if plan.items.is_empty() {
            return;
        }
        if plan.needs_confirmation() {
            open_bulk_confirm_modal(
                cx.entity().downgrade(),
                game_id,
                game_title,
                plan,
                window,
                cx,
            );
        } else {
            self.start_bulk(game_id, game_title, plan.items, window, cx);
        }
    }

    pub(super) fn start_bulk(
        &mut self,
        game_id: GameId,
        game_title: String,
        items: Vec<BulkItem>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.bulk.is_some() || items.is_empty() {
            return;
        }
        self.selection.end();
        self.bulk_failures = None;
        self.bulk_retry = None;
        self.bulk_folded = false;
        self.bulk = Some(BulkQueue::new(game_id, game_title, items));
        self.bulk_step(window, cx);
    }

    fn bulk_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(queue) = self.bulk.as_mut() else {
            return;
        };
        if backend(cx).is_running(&queue.game) {
            queue.stop_running();
        }
        let Some(item) = queue.next() else {
            if queue.is_finished() {
                self.finish_bulk(window, cx);
            } else {
                cx.notify();
            }
            return;
        };
        let (b, gid) = (backend(cx), queue.game.clone());
        let task = run(cx, async move {
            match item {
                BulkItem::Card(card) => b
                    .install_store_mod_card(&gid, &card, ModProgress::default())
                    .await
                    .map(BulkStepOutcome::Store),
                BulkItem::Archive { path, .. } => b
                    .install_mod_archive(&gid, path)
                    .await
                    .map(BulkStepOutcome::Archive),
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(e) = this.update_in(cx, |this, w, cx| this.bulk_record(res, w, cx)) {
                tracing::debug!("mod store closed during bulk step: {e:#}");
            }
        })
        .detach();
        cx.notify();
    }

    fn bulk_record(
        &mut self,
        res: anyhow::Result<BulkStepOutcome>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let workshop_id = self
            .bulk
            .as_ref()
            .and_then(BulkQueue::current_workshop_card_id);
        let progress_prefix = self.bulk.as_ref().map(|q| {
            let (step, total, _) = q.progress();
            format!("{step}/{total}")
        });
        let fomod_prompt = match res {
            Ok(BulkStepOutcome::Store(StoreInstallOutcome::Installed { .. }))
            | Ok(BulkStepOutcome::Archive(InstallOutcome::Installed { .. })) => {
                if let Some(q) = self.bulk.as_mut() {
                    q.record_ok();
                }
                if let Some(ws_id) = workshop_id {
                    self.mark_workshop_card_subscribed(&ws_id, cx);
                }
                None
            }
            Ok(BulkStepOutcome::Store(StoreInstallOutcome::NeedsFomod(prompt)))
            | Ok(BulkStepOutcome::Archive(InstallOutcome::Choose(prompt))) => {
                if let Some(q) = self.bulk.as_mut() {
                    q.pause_fomod();
                }
                Some(prompt)
            }
            Ok(BulkStepOutcome::Store(StoreInstallOutcome::WaitingForNxm { .. })) => {
                if let Some(q) = self.bulk.as_mut() {
                    q.record_err(t("manage.mod_store.bulk.skip_nexus_browser").to_string());
                }
                None
            }
            Err(e) => {
                if let Some(q) = self.bulk.as_mut() {
                    q.record_err(format!("{e:#}"));
                }
                None
            }
        };

        if let Some(mut prompt) = fomod_prompt {
            if let Some(prefix) = progress_prefix {
                prompt.mod_name = format!("{prefix} · {}", prompt.mod_name);
            }
            fomod::open_fomod_dialog(prompt, cx.entity().downgrade(), window, cx);
            cx.notify();
            return;
        }
        self.bulk_step(window, cx);
    }

    pub(in super::super) fn bulk_fomod_installed(&mut self) {
        if let Some(q) = self.bulk.as_mut() {
            q.fomod_installed();
        }
    }

    pub(in super::super) fn bulk_fomod_closed(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let was_waiting = self.bulk.as_ref().is_some_and(BulkQueue::is_waiting_fomod);
        if !was_waiting {
            return;
        }
        if let Some(q) = self.bulk.as_mut() {
            q.resume_fomod();
        }
        self.bulk_step(window, cx);
    }

    pub(super) fn request_cancel_bulk(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if let Some(q) = self.bulk.as_mut() {
            q.request_cancel();
        }
        cx.notify();
    }

    fn finish_bulk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut queue) = self.bulk.take() else {
            return;
        };
        if !queue.retry.is_empty() {
            self.bulk_retry = Some((queue.game.clone(), std::mem::take(&mut queue.retry)));
        }
        let summary = queue.into_summary();
        if !summary.failed.is_empty() {
            self.bulk_failures = Some(BulkFailureReport {
                game_title: summary.game_title.clone(),
                failures: summary.failed.clone(),
            });
        }
        push_bulk_summary_toast(&summary, window, cx);
        cx.notify();
    }
}

fn push_bulk_summary_toast(summary: &BulkSummary, window: &mut Window, cx: &mut App) {
    if summary.stopped_for_running {
        notify_warning(
            t_args(
                "manage.mod_store.bulk.stopped_running",
                &[("game", summary.game_title.as_str())],
            ),
            window,
            cx,
        );
        return;
    }
    if summary.cancelled {
        if summary.installed == 0 {
            notify_info(
                t("manage.mod_store.bulk.summary_cancelled_none"),
                window,
                cx,
            );
        } else {
            notify_info(
                t_args(
                    "manage.mod_store.bulk.summary_cancelled",
                    &[
                        ("installed", &summary.installed.to_string()),
                        ("total", &summary.total.to_string()),
                    ],
                ),
                window,
                cx,
            );
        }
        return;
    }
    let failed = summary.failed.len();
    if failed > 0 && summary.installed > 0 {
        notify_warning(
            t_args(
                "manage.mod_store.bulk.summary_mixed",
                &[
                    ("installed", &summary.installed.to_string()),
                    ("failed", &failed.to_string()),
                ],
            ),
            window,
            cx,
        );
    } else if failed > 0 {
        let msg = if failed == 1 {
            t("manage.mod_store.bulk.summary_failed_one")
        } else {
            t_args(
                "manage.mod_store.bulk.summary_failed_other",
                &[("count", &failed.to_string())],
            )
        };
        notify_warning(msg, window, cx);
    } else if summary.installed > 0 {
        let msg = if summary.installed == 1 {
            t("manage.mod_store.bulk.summary_ok_one")
        } else {
            t_args(
                "manage.mod_store.bulk.summary_ok_other",
                &[("count", &summary.installed.to_string())],
            )
        };
        notify_success(msg, window, cx);
    }
}

#[cfg(test)]
impl ModStoreSection {
    pub(crate) fn bulk_selection_active_for_test(&self) -> bool {
        self.selection.is_active()
    }

    pub(crate) fn bulk_selected_count_for_test(&self) -> usize {
        self.selection.len()
    }

    pub(crate) fn can_bulk_select_for_test(&self, cx: &App) -> bool {
        self.can_bulk_select(cx)
    }

    pub(crate) fn has_detail_page_for_test(&self) -> bool {
        self.detail_page.is_some()
    }

    pub(crate) fn toggle_bulk_select_for_test(&mut self, cx: &mut Context<Self>) {
        self.toggle_bulk_select_mode(cx);
    }

    pub(crate) fn click_catalog_card_for_test(
        &mut self,
        ix: usize,
        modifiers: Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(card) = self.cached_filtered_cards.get(ix).cloned() {
            self.handle_card_click(card, modifiers, window, cx);
        }
    }

    pub(crate) fn set_installed_subview_for_test(
        &mut self,
        installed: bool,
        cx: &mut Context<Self>,
    ) {
        self.sub_view = if installed {
            super::super::ModStoreSubView::Installed
        } else {
            super::super::ModStoreSubView::Catalog
        };
        cx.notify();
    }

    pub(crate) fn request_bulk_install_for_test(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.request_bulk_install_from_selection(window, cx);
    }
}
