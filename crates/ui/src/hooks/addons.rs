//! Addons, declarative packs, community catalog, trial bar, and declarative
//! `UiSlotNode` hooks decoupling `irori-ui` and peer feature crates from
//! `irori-extensions-ui` and `crates/irori`.
//!
//! Note: `addons_view` lives on [`super::Hooks`] directly, `game_page_section`
//! renders via [`crate::components::ui_slot_node_to_widget`], and
//! `open_addon_modal` / `open_ext_dev_modal` live in `irori-extensions-ui`.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{AnyElement, AnyView, App, SharedString, Window};
use irori_core::GameId;

use super::Hooks;
use super::manage::CacheableTabHandle;

/// Callback swapping the icon overlay from `pack_dir` (or clearing when `None`).
pub type SwapIconOverlayFn = Arc<dyn Fn(Option<PathBuf>, &mut App) + Send + Sync>;
/// Callback invalidating cached pack navigation and ambient sound handles.
pub type InvalidateSoundPackFn = Arc<dyn Fn() + Send + Sync>;
/// Callback arming `BootGuard` (`boot_sentinel.json`) for an active pack trial ID.
pub type ArmTrialSentinelFn = Arc<dyn Fn(&str) -> anyhow::Result<()> + Send + Sync>;
/// Callback clearing `active_trial` from `BootGuard` (`boot_sentinel.json`).
pub type ClearTrialSentinelFn = Arc<dyn Fn() + Send + Sync>;
/// Renderer building a declarative `sidebar_page` view on demand.
pub type RenderSidebarPageFn = Rc<dyn Fn(&mut Window, &mut App) -> AnyView>;

/// Shell-owned side effects invoked when applying, swapping, or discarding a
/// declarative pack or trial session so `irori-extensions-ui` stays decoupled
/// from `crates/irori`.
#[derive(Clone, Default)]
pub struct PackApplyCallbacks {
    pub swap_icon_overlay: Option<SwapIconOverlayFn>,
    pub invalidate_sound_pack_cache: Option<InvalidateSoundPackFn>,
    pub arm_trial_sentinel: Option<ArmTrialSentinelFn>,
    pub clear_trial_sentinel: Option<ClearTrialSentinelFn>,
}

impl PackApplyCallbacks {
    pub fn swap_icons(&self, pack_dir: Option<PathBuf>, cx: &mut App) {
        if let Some(f) = &self.swap_icon_overlay {
            f(pack_dir, cx);
        }
    }

    pub fn invalidate_sounds(&self) {
        if let Some(f) = &self.invalidate_sound_pack_cache {
            f();
        }
    }

    pub fn arm_trial(&self, trial_id: &str) -> anyhow::Result<()> {
        if let Some(f) = &self.arm_trial_sentinel {
            f(trial_id)
        } else {
            Ok(())
        }
    }

    pub fn clear_trial(&self) {
        if let Some(f) = &self.clear_trial_sentinel {
            f();
        }
    }
}

/// Declarative `sidebar_page` entry contributed by an enabled extension.
#[derive(Clone)]
pub struct AddonSidebarEntry {
    pub ext_id: String,
    pub title: SharedString,
    pub render_page: RenderSidebarPageFn,
}

/// One ordered game reference returned by a `bigpicture_shelf` extension slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddonBpShelfEntry {
    pub runner: String,
    pub app_name: String,
    pub subtitle: Option<String>,
}

/// Validated declarative Big Picture shelf contributed by an extension.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddonBpShelf {
    pub extension_id: String,
    pub title: String,
    pub entries: Vec<AddonBpShelfEntry>,
}

pub type PacksSettingsPanelFn = Arc<dyn Fn(&mut Window, &mut App) -> AnyView>;
pub type ExtensionsManageTabFn = Arc<dyn Fn(&mut Window, &mut App) -> CacheableTabHandle>;
pub type TrialBarViewFn = Arc<dyn Fn(&mut Window, &mut App) -> Option<AnyView>>;
pub type GameCardBadgesFn = Arc<dyn Fn(&GameId, &App) -> Vec<AnyElement>>;
pub type SidebarPagesFn = Arc<dyn Fn(&App) -> Vec<AddonSidebarEntry>>;
pub type BpExtensionShelvesFn = Arc<dyn Fn(&App) -> Vec<AddonBpShelf>>;
pub type BpPacksPanelFn = Arc<dyn Fn(&mut Window, &mut App) -> AnyView>;

/// Hook bundle installed by `irori` shell from `irori-extensions-ui`.
#[derive(Clone, Default)]
pub struct AddonsHooks {
    pub packs_settings_panel: Option<PacksSettingsPanelFn>,
    pub extensions_manage_tab: Option<ExtensionsManageTabFn>,
    pub trial_bar_view: Option<TrialBarViewFn>,
    pub game_card_badges: Option<GameCardBadgesFn>,
    pub sidebar_pages: Option<SidebarPagesFn>,
    pub bp_extension_shelves: Option<BpExtensionShelvesFn>,
    pub bp_packs_panel: Option<BpPacksPanelFn>,
    pub pack_apply: PackApplyCallbacks,
}

/// Whether `irori-extensions-ui` addon hooks are wired in this build.
pub fn has_addons(cx: &App) -> bool {
    cx.try_global::<Hooks>().is_some_and(|h| {
        h.addons.packs_settings_panel.is_some() || h.addons.extensions_manage_tab.is_some()
    })
}

/// Build the Packs & Slots settings panel embedded in `Settings > Appearance`.
pub fn packs_settings_panel(window: &mut Window, cx: &mut App) -> Option<AnyView> {
    let f = cx
        .try_global::<Hooks>()
        .and_then(|h| h.addons.packs_settings_panel.clone())?;
    Some(f(window, cx))
}

/// Build the Extensions & Catalog tab embedded in `Stores & Accounts`.
pub fn extensions_manage_tab(window: &mut Window, cx: &mut App) -> Option<CacheableTabHandle> {
    let f = cx
        .try_global::<Hooks>()
        .and_then(|h| h.addons.extensions_manage_tab.clone())?;
    Some(f(window, cx))
}

/// Build the persistent `TrialBar` view for the shell when a Quick Peek or
/// `TrialSession` is active.
pub fn trial_bar_view(window: &mut Window, cx: &mut App) -> Option<AnyView> {
    let f = cx
        .try_global::<Hooks>()
        .and_then(|h| h.addons.trial_bar_view.clone())?;
    f(window, cx)
}

/// Render cached `game_card_badge` declarative elements for `id` (zero IPC on
/// the UI thread).
pub fn game_card_badges(id: &GameId, cx: &App) -> Vec<AnyElement> {
    if let Some(f) = cx
        .try_global::<Hooks>()
        .and_then(|h| h.addons.game_card_badges.clone())
    {
        f(id, cx)
    } else {
        Vec::new()
    }
}

/// Return declarative `sidebar_page` entries contributed by enabled extensions.
pub fn sidebar_pages(cx: &App) -> Vec<AddonSidebarEntry> {
    if let Some(f) = cx
        .try_global::<Hooks>()
        .and_then(|h| h.addons.sidebar_pages.clone())
    {
        f(cx)
    } else {
        Vec::new()
    }
}

/// Return cached `bigpicture_shelf` data contributed by enabled extensions.
pub fn bp_extension_shelves(cx: &App) -> Vec<AddonBpShelf> {
    if let Some(f) = cx
        .try_global::<Hooks>()
        .and_then(|h| h.addons.bp_extension_shelves.clone())
    {
        f(cx)
    } else {
        Vec::new()
    }
}

/// Build the Big Picture Packs & Trial panel embedded in Big Picture settings.
pub fn bp_packs_panel(window: &mut Window, cx: &mut App) -> Option<AnyView> {
    let f = cx
        .try_global::<Hooks>()
        .and_then(|h| h.addons.bp_packs_panel.clone())?;
    Some(f(window, cx))
}

/// Return the shell-installed [`PackApplyCallbacks`].
pub fn pack_apply_callbacks(cx: &App) -> PackApplyCallbacks {
    cx.try_global::<Hooks>()
        .map(|h| h.addons.pack_apply.clone())
        .unwrap_or_default()
}
