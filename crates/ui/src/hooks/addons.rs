//! Addons, declarative packs, community catalog, trial bar, and declarative
//! `UiSlotNode` hooks decoupling `irori-ui` and peer feature crates from
//! `irori-extensions-ui` and `crates/irori`.

use irori_packs::composition::IconOverlayStore;
use std::sync::Arc;

use gpui_kit::{AnyElement, AnyView, App, Entity, Window};
use irori_core::{GameId, GameInfo};
use irori_packs::scenes::templates::Slot;
use irori_settings_schema::settings::widgets::View;
gpui_kit::actions!(library_shelf, [ToggleShelfToolbar]);
pub(crate) type ShelfFn = fn(
    &mut Option<AnyView>,
    bool,
    Arc<irori_settings_schema::settings::widgets::Panel>,
    Arc<[Arc<GameInfo>]>,
    &mut Window,
    &mut App,
) -> AnyElement;
pub(crate) type PanelFn = fn(View, &mut Window, &mut App) -> AnyElement;
pub(crate) type Headlines = crate::state::BackendTask<Option<Vec<(String, String)>>>;
pub(crate) type ImageFn =
    fn(&GameInfo, irori_packs::desktop::ImageSpec, (f32, f32), &mut App) -> gpui_kit::Div;
pub(crate) type NamedCardFn = fn(
    &Arc<GameInfo>,
    &str,
    (f32, f32),
    (bool, bool),
    Option<irori_packs::desktop::ImageSpec>,
    &App,
) -> Option<AnyElement>;
pub(crate) type CardFn =
    fn(&Arc<GameInfo>, Slot, (f32, f32), (bool, bool), Option<&Window>, &App) -> Option<AnyElement>;
/// Optional desktop binding. Keep the carousel independent unless a theme requests it.
pub type OrbitLink = (usize, std::rc::Rc<dyn Fn(usize, &mut App)>);
pub(crate) type OrbitFn = fn(
    &irori_packs::scenes::templates::stage::Orbit,
    &[Arc<GameInfo>],
    (f32, f32),
    bool,
    Entity<crate::art::LruImageCache>,
    Option<OrbitLink>,
) -> AnyElement;
pub(crate) type BadgeFn = fn(&GameId, &str, &App) -> Vec<AnyElement>;
pub(crate) type NamedSlotFn =
    fn(&str, &str, Option<Arc<GameInfo>>, Option<&str>, &mut Window, &mut App) -> AnyElement;
pub fn card(cx: &App) -> Option<CardFn> {
    hook(cx, |a| a.card)
}
pub fn named_badge(id: &GameId, name: &str, cx: &App) -> Vec<AnyElement> {
    hook(cx, |a| a.named_badge).map_or_else(Vec::new, |f| f(id, name, cx))
}
pub use irori_ui_kit::ext_collections::{
    AddonBpShelf, AddonBpShelfEntry, AddonSidebarEntry, BpExtensionShelvesFn, BpPacksPanelFn,
    ClearTrialSentinelFn, CustomizePackFn, EnsureExtCollectionsFn, ExtCollection,
    ExtCollectionsState, ExtCollectionsWithRevFn, InvalidateSoundPackFn, PacksSettingsPanelFn,
    RenderSidebarPageFn, SidebarPagesFn, TrialBarViewFn,
};

use super::Hooks;
use super::manage::CacheableTabHandle;

pub(crate) type SwapIconOverlayFn = Arc<dyn Fn(Option<IconOverlayStore>, &mut App) + Send + Sync>;
pub(crate) type ArmTrialSentinelFn = Arc<dyn Fn(&str) -> anyhow::Result<()> + Send + Sync>;
pub(crate) type ExtensionsManageTabFn = Arc<dyn Fn(&mut Window, &mut App) -> CacheableTabHandle>;
pub(crate) type GameCardBadgesFn = Arc<dyn Fn(&GameId, &App) -> Vec<AnyElement>>;
pub(crate) type LibraryAddMenuFn = Arc<
    dyn Fn(
        gpui_kit::component::menu::PopupMenu,
        &mut Window,
        &mut App,
    ) -> gpui_kit::component::menu::PopupMenu,
>;
pub(crate) type LibrarySyncFn = Arc<
    dyn Fn(
        &str,
        Option<&str>,
        Option<&str>,
        &[String],
        &mut App,
    ) -> (Option<String>, Option<String>, bool),
>;
pub(crate) type TriggerMomentFn = Arc<dyn Fn(&str, &str, &mut Window, &mut App)>;
pub(crate) type ExtGameMenuFn = Arc<
    dyn Fn(
        gpui_kit::component::menu::PopupMenu,
        &GameId,
        bool,
        bool,
        &mut Window,
        &mut gpui_kit::Context<gpui_kit::component::menu::PopupMenu>,
    ) -> gpui_kit::component::menu::PopupMenu,
>;

/// Shell-owned side effects invoked when applying, swapping, or discarding a
/// declarative pack or trial session.
#[derive(Clone, Default)]
pub struct PackApplyCallbacks {
    pub swap_icon_overlay: Option<SwapIconOverlayFn>,
    pub invalidate_sound_pack_cache: Option<InvalidateSoundPackFn>,
    pub arm_trial_sentinel: Option<ArmTrialSentinelFn>,
    pub clear_trial_sentinel: Option<ClearTrialSentinelFn>,
}

impl PackApplyCallbacks {
    pub fn swap_icons(&self, icons: Option<IconOverlayStore>, cx: &mut App) {
        if let Some(f) = &self.swap_icon_overlay {
            f(icons, cx);
        }
    }
    pub fn invalidate_sounds(&self) {
        if let Some(f) = &self.invalidate_sound_pack_cache {
            f();
        }
    }
    pub fn arm_trial(&self, trial_id: &str) -> anyhow::Result<()> {
        self.arm_trial_sentinel
            .as_ref()
            .map_or(Ok(()), |f| f(trial_id))
    }
    pub fn clear_trial(&self) {
        if let Some(f) = &self.clear_trial_sentinel {
            f();
        }
    }
}

/// Hook bundle installed by `irori` shell from `irori-extensions-ui`.
#[derive(Clone, Default)]
pub struct AddonsHooks {
    pub game_image: Option<ImageFn>,
    pub library_shelf: Option<ShelfFn>,
    pub widget_panel: Option<PanelFn>,
    pub named_slot: Option<NamedSlotFn>,
    pub studio_mixer: Option<fn(Option<super::studio::StudioCopy>, &mut Window, &mut App)>,
    pub headlines: Option<fn(&App) -> Headlines>,
    pub card: Option<CardFn>,
    pub named_card: Option<NamedCardFn>,
    pub region_strip: Option<crate::pack_theme::library::Strip>,
    pub region_feature: Option<crate::pack_theme::library::Feature>,
    pub orbit: Option<OrbitFn>,
    pub named_badge: Option<BadgeFn>,
    pub packs_settings_panel: Option<PacksSettingsPanelFn>,
    pub extensions_manage_tab: Option<ExtensionsManageTabFn>,
    pub trial_bar_view: Option<TrialBarViewFn>,
    pub game_card_badges: Option<GameCardBadgesFn>,
    pub sidebar_pages: Option<SidebarPagesFn>,
    pub bp_extension_shelves: Option<BpExtensionShelvesFn>,
    pub customize_pack: Option<CustomizePackFn>,
    pub bp_packs_panel: Option<BpPacksPanelFn>,
    pub ensure_ext_collections: Option<EnsureExtCollectionsFn>,
    pub ext_collections_with_rev: Option<ExtCollectionsWithRevFn>,
    pub library_add_menu: Option<LibraryAddMenuFn>,
    pub library_sync: Option<LibrarySyncFn>,
    pub trigger_moment: Option<TriggerMomentFn>,
    pub ext_game_menu: Option<ExtGameMenuFn>,
    pub pack_apply: PackApplyCallbacks,
}

pub fn hook<R>(cx: &App, f: impl FnOnce(&AddonsHooks) -> Option<R>) -> Option<R> {
    cx.try_global::<Hooks>().and_then(|h| f(&h.addons))
}

pub fn has_addons(cx: &App) -> bool {
    cx.try_global::<Hooks>().is_some_and(|h| {
        h.addons.packs_settings_panel.is_some() || h.addons.extensions_manage_tab.is_some()
    })
}
pub fn packs_settings_panel(window: &mut Window, cx: &mut App) -> Option<AnyView> {
    hook(cx, |a| a.packs_settings_panel.clone()).map(|f| f(window, cx))
}
pub fn extensions_manage_tab(window: &mut Window, cx: &mut App) -> Option<CacheableTabHandle> {
    hook(cx, |a| a.extensions_manage_tab.clone()).map(|f| f(window, cx))
}
pub fn trial_bar_view(window: &mut Window, cx: &mut App) -> Option<AnyView> {
    hook(cx, |a| a.trial_bar_view.clone()).and_then(|f| f(window, cx))
}
pub fn game_card_badges(id: &GameId, cx: &App) -> Vec<AnyElement> {
    hook(cx, |a| a.game_card_badges.clone()).map_or_else(Vec::new, |f| f(id, cx))
}
pub fn sidebar_pages(cx: &App) -> Vec<AddonSidebarEntry> {
    crate::ext_collections::unique_pages(
        hook(cx, |a| a.sidebar_pages.clone()).map_or_else(Vec::new, |f| f(cx)),
    )
}
pub fn bp_extension_shelves(cx: &App) -> Vec<AddonBpShelf> {
    hook(cx, |a| a.bp_extension_shelves.clone()).map_or_else(Vec::new, |f| f(cx))
}
pub fn bp_packs_panel(window: &mut Window, cx: &mut App) -> Option<AnyView> {
    hook(cx, |a| a.bp_packs_panel.clone()).map(|f| f(window, cx))
}
pub fn ensure_ext_collections(cx: &mut App) -> Option<Entity<ExtCollectionsState>> {
    hook(cx, |a| a.ensure_ext_collections.clone()).map(|f| f(cx))
}
pub fn ext_collections_with_rev(cx: &App) -> (u64, Arc<Vec<ExtCollection>>) {
    hook(cx, |a| a.ext_collections_with_rev.clone()).map_or_else(|| (0, Arc::default()), |f| f(cx))
}
pub fn pack_apply_callbacks(cx: &App) -> PackApplyCallbacks {
    hook(cx, |a| Some(a.pack_apply.clone())).unwrap_or_default()
}
pub fn named_slot(
    provider: &str,
    slot_id: &str,
    game: Option<Arc<GameInfo>>,
    fallback_text: Option<&str>,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let f = hook(cx, |a| a.named_slot)?;
    Some(f(provider, slot_id, game, fallback_text, window, cx))
}
