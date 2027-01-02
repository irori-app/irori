//! The store's source picker, and the Wabbajack modlists as one of its
//! sources.

use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{Icon, Side, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, IntoElement as _, ParentElement as _, SharedString, Styled as _, Window,
    div,
};
use irori_core::Runner;
use irori_services_mods::StoreModProviderKind;
use irori_ui::components::StoreLogo;
use irori_ui::i18n::t;

use crate::common::tonal_secondary_btn;
use crate::mod_store::{ModStoreSection, WorkshopScope, collections};

fn source_icon(source: StoreModProviderKind) -> Icon {
    match source {
        StoreModProviderKind::All => Icon::new(IconName::Layers),
        StoreModProviderKind::Thunderstore => StoreLogo::Thunderstore.icon(),
        StoreModProviderKind::GameBanana => StoreLogo::GameBanana.icon(),
        StoreModProviderKind::Nexus => StoreLogo::NexusMods.icon(),
        StoreModProviderKind::SteamWorkshop => StoreLogo::Steam.icon(),
    }
}

impl ModStoreSection {
    fn select_provider(
        &mut self,
        prov: StoreModProviderKind,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let leaving = std::mem::take(&mut self.collections.show_modlists);
        if self.provider != prov || leaving {
            self.provider = prov;
            if prov == StoreModProviderKind::SteamWorkshop {
                self.workshop_scope = WorkshopScope::Browse;
            }
            self.selected_category = None;
            if collections::is_collections_view(self) {
                self.load_collections(0, false, w, cx);
            } else {
                self.load_catalog(1, false, w, cx);
            }
        }
    }

    pub(super) fn render_provider_group(
        &self,
        is_steam_game: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut providers: Vec<StoreModProviderKind> = StoreModProviderKind::FILTERS.to_vec();
        if is_steam_game {
            providers.push(StoreModProviderKind::SteamWorkshop);
        }
        let label_for = |prov: StoreModProviderKind| {
            if prov == StoreModProviderKind::All {
                t("manage.mod_store.picker.all")
            } else if prov == StoreModProviderKind::SteamWorkshop {
                t("manage.mod_store.tab.workshop")
            } else {
                SharedString::from(prov.label())
            }
        };
        let modlists = self.collections.show_modlists;
        let wabbajack = irori_services_mods::wabbajack::offered();
        // No source is checked while the modlists are on show.
        let active = (!modlists).then_some(self.provider);
        let label = active.map_or_else(|| "Wabbajack".into(), label_for);
        let icon = active.map_or_else(|| Icon::new(IconName::Package), source_icon);
        let section = cx.entity().downgrade();
        tonal_secondary_btn("mod-store-source", IconName::Store, label, 0.75, cx)
            .icon(icon)
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, window, _| {
                menu = menu
                    .min_w(window.rem_size() * 15.)
                    .check_side(Side::Right)
                    .label(t("manage.mod_store.picker.source"));
                for &prov in &providers {
                    let section = section.clone();
                    menu = menu.item(
                        PopupMenuItem::new(label_for(prov))
                            .icon(source_icon(prov))
                            .checked(active == Some(prov))
                            .on_click(move |_, w, cx| {
                                if let Err(err) =
                                    section.update(cx, |this, cx| this.select_provider(prov, w, cx))
                                {
                                    tracing::debug!(?err, "store closed before source selection");
                                }
                            }),
                    );
                }
                if wabbajack {
                    let section = section.clone();
                    menu = menu.item(
                        PopupMenuItem::new("Wabbajack")
                            .icon(Icon::new(IconName::Package))
                            .checked(modlists)
                            .on_click(move |_, w, cx| {
                                if let Err(err) = section.update(cx, |this, cx| {
                                    this.collections.show_modlists = true;
                                    this.ensure_modlists(w, cx);
                                    cx.notify();
                                }) {
                                    tracing::debug!(?err, "store closed before source selection");
                                }
                            }),
                    );
                }
                menu
            })
            .into_any_element()
    }

    /// The store while the modlists are on show. They bring their own search.
    pub(crate) fn render_modlists_catalog(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_steam_game = self
            .selected_game
            .as_ref()
            .is_some_and(|id| id.runner == Runner::Steam);
        let provider_group = self.render_provider_group(is_steam_game, cx);
        v_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .gap_2p5()
            .children(self.render_game_hero(window, cx))
            .child(h_flex().flex_shrink_0().child(provider_group))
            .children(
                self.collections
                    .modlists
                    .clone()
                    .map(|view| div().flex_1().min_h_0().w_full().child(view)),
            )
            .into_any_element()
    }
}
