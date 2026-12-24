//! Steam Workshop catalog actions and UI helpers for [`ModStoreSection`].

use anyhow::Result;
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div,
};
use irori_core::{GameId, Runner};
use irori_services::Backend;
use irori_services_mods::ModStoreSearchPage;
use irori_services_mods::ModsServiceExt as _;
use irori_services_mods::{ModStoreAction, ModStoreCard, StoreModProviderKind, StoreModSort};
use irori_ui::components::CapsuleBtnVariant;
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::surface;
use irori_ui::theme::UiColors;

use crate::common::{cap_btn, notify_success, segmented_pill, segmented_track};

use super::{CatalogLoad, ModStoreSection, WorkshopScope, ui};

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
    pub(super) fn mark_workshop_card_subscribed(&mut self, card_id: &str, cx: &mut Context<Self>) {
        if let CatalogLoad::Ready(page) = &mut self.catalog {
            if let Some(entry) = page.cards.iter_mut().find(|c| c.id == card_id) {
                entry.installed_mod_id = Some(card_id.to_string());
                entry.has_update = false;
            }
            self.rebuild_filtered_cards();
        }
        if let Some(detail) = &mut self.detail_page
            && detail.card.id == card_id
        {
            detail.card.installed_mod_id = Some(card_id.to_string());
            detail.card.has_update = false;
        }
        cx.notify();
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
        if self.selected_game.is_none()
            || self.is_selected_running(cx)
            || self.downloading_card_id.is_some()
            || self.bulk.is_some()
        {
            return;
        }
        self.downloading_card_id = Some(card.id.clone());
        cx.notify();
        self.spawn_game_op(
            move |b, id| async move { b.workshop_unsubscribe(&id, published_file_id).await },
            move |this, res, window, cx| {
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
            },
            window,
            cx,
        );
    }

    pub(super) fn render_workshop_subbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let primary = UiColors::of(cx).primary;
        let scope_tabs = segmented_track(cx)
            .id("mod-store-workshop-scope")
            .child(
                segmented_pill(
                    "mod-store-workshop-browse",
                    self.workshop_scope == WorkshopScope::Browse,
                    primary,
                    cx,
                )
                .child(t("manage.mod_store.workshop.browse"))
                .on_click(cx.listener(|this, _, w, cx| {
                    if this.workshop_scope != WorkshopScope::Browse {
                        this.workshop_scope = WorkshopScope::Browse;
                        this.selected_category = None;
                        this.load_catalog(1, false, w, cx);
                    }
                })),
            )
            .child(
                segmented_pill(
                    "mod-store-workshop-subscribed",
                    self.workshop_scope == WorkshopScope::Subscribed,
                    primary,
                    cx,
                )
                .child(t("manage.mod_store.workshop.subscribed"))
                .on_click(cx.listener(|this, _, w, cx| {
                    if this.workshop_scope != WorkshopScope::Subscribed {
                        this.workshop_scope = WorkshopScope::Subscribed;
                        this.selected_category = None;
                        this.load_catalog(1, false, w, cx);
                    }
                })),
            );
        h_flex()
            .w_full()
            .flex_shrink_0()
            .items_center()
            .justify_between()
            .gap_2()
            .child(scope_tabs)
            .child(cap_btn(
                "mod-store-workshop-refresh",
                CapsuleBtnVariant::Outline,
                Some(IconName::RefreshCw),
                t("manage.mod_store.workshop.refresh"),
                cx.listener(|this, _, w, cx| this.load_catalog(1, false, w, cx)),
            ))
            .into_any_element()
    }

    pub(super) fn render_aurelia_unavailable(&self, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        surface(cx)
            .id("mod-store-workshop-enable-aurelia")
            .w_full()
            .items_start()
            .gap_3()
            .p_6()
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(Icon::new(IconName::Puzzle).small().text_color(c.primary))
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .text_color(c.fg)
                            .child(t("manage.mod_store.workshop.aurelia_title")),
                    ),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(c.muted)
                    .child(t("manage.mod_store.workshop.aurelia_desc")),
            )
            .child(cap_btn(
                "mod-store-workshop-enable-aurelia-btn",
                CapsuleBtnVariant::Primary,
                Some(IconName::Settings),
                t("manage.mod_store.workshop.enable_aurelia"),
                |_, _, cx| irori_ui::hooks::request_store_runner(Runner::Steam, cx),
            ))
            .into_any_element()
    }

    pub(super) fn render_workshop_error_actions(
        &self,
        auth_required: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let retry = cap_btn(
            "mod-store-workshop-retry",
            CapsuleBtnVariant::Outline,
            Some(IconName::RefreshCw),
            t("manage.mod_store.workshop.retry"),
            cx.listener(|this, _, w, cx| this.load_catalog(1, false, w, cx)),
        );
        if auth_required {
            h_flex()
                .items_center()
                .gap_2()
                .child(cap_btn(
                    "mod-store-workshop-aurelia-login",
                    CapsuleBtnVariant::Primary,
                    Some(IconName::LogIn),
                    t("manage.steam.aurelia.login_button"),
                    |_, w, cx| irori_ui::hooks::open_aurelia_login(w, cx),
                ))
                .child(retry)
                .into_any_element()
        } else {
            retry.into_any_element()
        }
    }
}
