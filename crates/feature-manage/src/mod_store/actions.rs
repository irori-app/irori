//! Mod Store install, download, and Steam Workshop subscription actions.

use anyhow::Result;
use gpui_kit::{Context, Window};
use irori_core::GameId;
use irori_services::{
    Backend, ModProgress, ModStoreAction, ModStoreCard, ModStoreSearchPage, StoreInstallOutcome,
    StoreModProviderKind, StoreModSort,
};
use irori_ui::i18n::t_args;
use irori_ui::{backend, run};

use crate::common::notify_success;

use super::{CatalogLoad, ModStoreSection, WorkshopScope, fomod, nexus_window, ui};

pub(super) async fn fetch_workshop_subscribed_page(
    b: &Backend,
    id: &GameId,
    query: &str,
    sort: StoreModSort,
) -> Result<ModStoreSearchPage> {
    let items = b.workshop_subscribed(id).await?;
    let fallback_app_id = id.app_name.parse::<u32>().unwrap_or(0);
    let needle = query.trim().to_ascii_lowercase();
    let mut cards: Vec<ModStoreCard> = items
        .into_iter()
        .map(|c| c.into_store_card(fallback_app_id))
        .filter(|c| {
            needle.is_empty()
                || c.name.to_ascii_lowercase().contains(&needle)
                || c.author.to_ascii_lowercase().contains(&needle)
                || c.summary.to_ascii_lowercase().contains(&needle)
                || c.categories
                    .iter()
                    .any(|t| t.to_ascii_lowercase().contains(&needle))
        })
        .collect();
    match sort {
        StoreModSort::Popular | StoreModSort::Downloads => {
            irori_core::util::sort_by_key(&mut cards, |c| std::cmp::Reverse(c.downloads));
        }
        StoreModSort::Endorsements => {
            irori_core::util::sort_by_key(&mut cards, |c| std::cmp::Reverse(c.likes));
        }
        StoreModSort::Updated => {}
    }
    let total = cards.len();
    Ok(ModStoreSearchPage {
        cards,
        total,
        has_more: false,
        ..ModStoreSearchPage::default()
    })
}

impl ModStoreSection {
    pub(super) fn download_card(
        &mut self,
        card: ModStoreCard,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.selected_game.clone() else {
            return;
        };
        if self.is_selected_running(cx) || self.downloading_card_id.is_some() {
            return;
        }
        self.downloading_card_id = Some(card.id.clone());
        cx.notify();
        let b = backend(cx).clone();
        let progress = ModProgress::default();
        let card_clone = card.clone();
        let id_for_task = id.clone();
        let task = run(cx, async move {
            b.install_store_mod_card(&id_for_task, &card_clone, progress)
                .await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.downloading_card_id = None;
                match res {
                    Ok(StoreInstallOutcome::Installed { names }) => {
                        let summary = if names.len() <= 1 {
                            t_args(
                                "manage.mod_store.installed_one",
                                &[(
                                    "name",
                                    names.first().map(String::as_str).unwrap_or(&card.name),
                                )],
                            )
                        } else {
                            t_args(
                                "manage.mod_store.installed_many",
                                &[
                                    ("name", card.name.as_str()),
                                    ("count", &(names.len() - 1).to_string()),
                                ],
                            )
                        };
                        notify_success(summary, window, cx);
                        if matches!(card.action, ModStoreAction::SteamWorkshopSubscribe { .. }) {
                            if let CatalogLoad::Ready(page) = &mut this.catalog {
                                if let Some(entry) = page.cards.iter_mut().find(|c| c.id == card.id)
                                {
                                    entry.installed_mod_id = Some(card.id.clone());
                                    entry.has_update = false;
                                }
                                this.rebuild_filtered_cards();
                            }
                            if let Some(detail) = &mut this.detail_page
                                && detail.card.id == card.id
                            {
                                detail.card.installed_mod_id = Some(card.id.clone());
                                detail.card.has_update = false;
                            }
                            cx.notify();
                        } else {
                            this.load_installed(window, cx);
                        }
                    }
                    Ok(StoreInstallOutcome::WaitingForNxm { url, mod_name }) => {
                        let opened_in_app =
                            if let ModStoreAction::NexusBrowser { domain, mod_id, .. } =
                                &card.action
                            {
                                let job = nexus_window::PendingNexusJob {
                                    game_id: id.clone(),
                                    domain: domain.clone(),
                                    mod_id: *mod_id,
                                    mod_name: card.name.clone(),
                                    version: card.version.clone(),
                                    author: (!card.author.is_empty()).then(|| card.author.clone()),
                                    summary: (!card.summary.is_empty())
                                        .then(|| card.summary.clone()),
                                };
                                nexus_window::open_nexus_mod_window(
                                    job,
                                    url.clone(),
                                    cx.entity().downgrade(),
                                    window,
                                    cx,
                                )
                            } else {
                                false
                            };
                        if !opened_in_app && let Some(valid) = irori_ui::web_url(&url) {
                            cx.open_url(&valid);
                        }
                        this.waiting_nxm = Some((mod_name, url));
                        cx.notify();
                    }
                    Ok(StoreInstallOutcome::NeedsFomod(prompt)) => {
                        fomod::open_fomod_dialog(prompt, cx.entity().downgrade(), window, cx);
                        cx.notify();
                    }
                    Err(e) => {
                        ui::push_error_toast(&e, window, cx);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub(super) fn unsubscribe_workshop_card(
        &mut self,
        card: ModStoreCard,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ModStoreAction::SteamWorkshopSubscribe {
            published_file_id, ..
        } = card.action
        else {
            return;
        };
        let Some(id) = self.selected_game.clone() else {
            return;
        };
        if self.is_selected_running(cx) || self.downloading_card_id.is_some() {
            return;
        }
        self.downloading_card_id = Some(card.id.clone());
        cx.notify();
        let b = backend(cx).clone();
        let task = run(cx, async move {
            b.workshop_unsubscribe(&id, published_file_id).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.downloading_card_id = None;
                match res {
                    Ok(()) => {
                        if let CatalogLoad::Ready(page) = &mut this.catalog {
                            if this.provider == StoreModProviderKind::SteamWorkshop
                                && this.workshop_scope == WorkshopScope::Subscribed
                            {
                                page.cards.retain(|c| c.id != card.id);
                                page.total = page.cards.len();
                            } else if let Some(entry) =
                                page.cards.iter_mut().find(|c| c.id == card.id)
                            {
                                entry.installed_mod_id = None;
                                entry.has_update = false;
                            }
                            this.rebuild_catalog_cache();
                        }
                        if let Some(detail) = &mut this.detail_page
                            && detail.card.id == card.id
                        {
                            detail.card.installed_mod_id = None;
                            detail.card.has_update = false;
                        }
                        notify_success(
                            t_args(
                                "manage.mod_store.workshop.unsubscribed_notice",
                                &[("name", card.name.as_str())],
                            ),
                            window,
                            cx,
                        );
                    }
                    Err(e) => ui::push_error_toast(&e, window, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }
}
