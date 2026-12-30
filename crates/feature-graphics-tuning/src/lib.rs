//! Per-game graphics tuning feature: OptiScaler, Frame Generation, ReShade,
//! RenoDX HDR, vkBasalt, Hex Patches, and Quick Mods panels.
//!
//! Public seam:
//! - [`init`] registers the scoped `settings.` translation catalogs.
//! - [`optiscaler_panel_handle`], [`reshade_panel_handle`],
//!   [`renodx_panel_handle`], [`frame_gen_panel_handle`],
//!   [`vkbasalt_panel_handle`], [`hex_patches_panel_handle`],
//!   [`mods_quick_panel_handle`], and [`drop_frame_gen_cached_logos`] build
//!   opaque handles wired into [`irori_ui::hooks::Hooks`].

pub mod frame_gen;
pub mod graphics_mods;
pub mod hex_patches;
mod i18n;
pub mod mods_quick;
pub mod optiscaler;
pub mod optiscaler_key;
pub mod renodx;
pub mod reshade;
pub mod vkbasalt_panel;

use std::rc::Rc;

use gpui_kit::{App, AppContext as _, Window};
use irori_core::GameId;
use irori_ui::hooks::tuning::WindowCallback;
use irori_ui::hooks::{
    ActivatableViewHandle, FrameGenHandle, OptiscalerHandle, RenodxHandle, ReshadeHandle,
    VkBasaltHandle,
};

pub use frame_gen::{FrameGenPanel, drop_cached_logos as drop_frame_gen_cached_logos};
pub use hex_patches::HexPatchesPanel;
pub use i18n::CATALOGS;
pub use mods_quick::ModsQuickPanel;
pub use optiscaler::OptiscalerPanel;
pub use renodx::RenodxPanel;
pub use reshade::ReshadePanel;
pub use vkbasalt_panel::VkBasaltPanel;

use frame_gen::OpenOptiscalerFgRequested;
use graphics_mods::GraphicsModsChanged;
use optiscaler::OpenFrameGenRequested;
use renodx::EnableReshadeRequested;

/// Register the co-located graphics tuning translations and shared catalogs.
pub fn init(_cx: &mut App) {
    i18n::register();
}

/// Build an opaque [`OptiscalerHandle`] for [`irori_ui::hooks::Hooks`].
pub fn optiscaler_panel_handle(id: GameId, window: &mut Window, cx: &mut App) -> OptiscalerHandle {
    i18n::register();
    let entity = cx.new(|cx| OptiscalerPanel::new(id, window, cx));
    let win = window.window_handle();
    let e_act = entity.clone();
    let e_ref = entity.clone();
    let e_probe = entity.clone();
    let e_lane = entity.clone();
    let e_inst = entity.clone();
    let e_fg = entity.clone();
    let e_conf = entity.clone();
    let e_bar = entity.clone();
    let e_chg = entity.clone();
    let e_ofg = entity.clone();
    let e_obs = entity.clone();
    let source_has_unsaved_changes = entity.clone();
    let source_discard_pending_changes = entity.clone();
    OptiscalerHandle {
        has_unsaved_changes: Rc::new(move |cx| {
            source_has_unsaved_changes.read(cx).has_unsaved_changes()
        }),
        discard_pending_changes: Rc::new(move |window, cx| {
            source_discard_pending_changes.update(cx, |o, cx| o.discard_pending_changes(window, cx))
        }),
        view: entity.into(),
        activate: Rc::new(move |window, cx| e_act.update(cx, |o, cx| o.activate(window, cx))),
        refresh: Rc::new(move |window, cx| e_ref.update(cx, |o, cx| o.refresh(window, cx))),
        probe_local_manifest: Rc::new(move |window, cx| {
            e_probe.update(cx, |o, cx| o.probe_local_manifest(window, cx));
        }),
        select_lane: Rc::new(move |lane, cx| e_lane.update(cx, |o, cx| o.select_lane(lane, cx))),
        is_installed_and_enabled: Rc::new(move |cx| e_inst.read(cx).is_installed_and_enabled()),
        active_fg_display: Rc::new(move |cx| e_fg.read(cx).active_fg_display()),
        has_frame_gen_conflict: Rc::new(move |cx| e_conf.read(cx).has_frame_gen_conflict(cx)),
        render_save_bar: Rc::new(move |cx| e_bar.read(cx).render_save_bar(e_bar.clone(), cx)),
        set_on_changed: Rc::new(move |cb, cx| {
            let win = win;
            cx.subscribe(&e_chg, move |_, _: &GraphicsModsChanged, cx| {
                drop(win.update(cx, |_, window, cx| cb(window, cx)));
            })
            .detach();
        }),
        set_on_open_frame_gen: Rc::new(move |cb, cx| {
            let win = win;
            cx.subscribe(&e_ofg, move |_, _: &OpenFrameGenRequested, cx| {
                drop(win.update(cx, |_, window, cx| cb(window, cx)));
            })
            .detach();
        }),
        observe: Rc::new(move |cb, cx| cx.observe(&e_obs, move |_, cx| cb(cx))),
    }
}

/// Build an opaque [`ReshadeHandle`] for [`irori_ui::hooks::Hooks`].
pub fn reshade_panel_handle(
    id: GameId,
    on_changed: WindowCallback,
    window: &mut Window,
    cx: &mut App,
) -> ReshadeHandle {
    i18n::register();
    let entity = cx.new(|cx| ReshadePanel::new(id, window, cx));
    let win = window.window_handle();
    cx.subscribe(&entity, move |_, _: &GraphicsModsChanged, cx| {
        drop(win.update(cx, |_, window, cx| on_changed(window, cx)));
    })
    .detach();
    let e_act = entity.clone();
    let e_ref = entity.clone();
    let e_sib = entity.clone();
    let e_active = entity.clone();
    let e_key = entity.clone();
    let e_effects = entity.clone();
    let e_obs = entity.clone();
    let source_is_installed = entity.clone();
    ReshadeHandle {
        is_installed: Rc::new(move |cx| source_is_installed.read(cx).is_installed()),
        view: entity.into(),
        activate: Rc::new(move |window, cx| e_act.update(cx, |r, cx| r.activate(window, cx))),
        refresh: Rc::new(move |window, cx| e_ref.update(cx, |r, cx| r.refresh(window, cx))),
        enable_from_sibling: Rc::new(move |window, cx| {
            e_sib.update(cx, |r, cx| r.enable_from_sibling(window, cx));
        }),
        is_active: Rc::new(move |cx| e_active.read(cx).is_active()),
        overlay_key_label: Rc::new(move |cx| e_key.read(cx).overlay_key_label()),
        effects_key_label: Rc::new(move |cx| e_effects.read(cx).effects_key_label()),
        observe: Rc::new(move |cb, cx| cx.observe(&e_obs, move |_, cx| cb(cx))),
    }
}

/// Build an opaque [`RenodxHandle`] for [`irori_ui::hooks::Hooks`].
pub fn renodx_panel_handle(
    id: GameId,
    on_changed: WindowCallback,
    on_enable_reshade: WindowCallback,
    window: &mut Window,
    cx: &mut App,
) -> RenodxHandle {
    i18n::register();
    let entity = cx.new(|cx| RenodxPanel::new(id, window, cx));
    let win = window.window_handle();
    cx.subscribe(&entity, move |_, _: &GraphicsModsChanged, cx| {
        drop(win.update(cx, |_, window, cx| on_changed(window, cx)));
    })
    .detach();
    cx.subscribe(&entity, move |_, _: &EnableReshadeRequested, cx| {
        drop(win.update(cx, |_, window, cx| on_enable_reshade(window, cx)));
    })
    .detach();
    let e_act = entity.clone();
    let e_ref = entity.clone();
    let source_is_installed = entity.clone();
    let source_is_active = entity.clone();
    let source_observe = entity.clone();
    RenodxHandle {
        is_installed: Rc::new(move |cx| source_is_installed.read(cx).is_installed()),
        is_active: Rc::new(move |cx| source_is_active.read(cx).is_active()),
        observe: Rc::new(move |cb, cx| cx.observe(&source_observe, move |_, cx| cb(cx))),
        view: entity.into(),
        activate: Rc::new(move |window, cx| e_act.update(cx, |r, cx| r.activate(window, cx))),
        refresh: Rc::new(move |window, cx| e_ref.update(cx, |r, cx| r.refresh(window, cx))),
    }
}

/// Build an opaque [`FrameGenHandle`] for [`irori_ui::hooks::Hooks`].
pub fn frame_gen_panel_handle(
    id: GameId,
    optiscaler: Option<OptiscalerHandle>,
    on_open_optiscaler_fg: WindowCallback,
    window: &mut Window,
    cx: &mut App,
) -> FrameGenHandle {
    i18n::register();
    let entity = cx.new(|_| FrameGenPanel::new(id).with_optiscaler_handle(optiscaler));
    let win = window.window_handle();
    cx.subscribe(&entity, move |_, _: &OpenOptiscalerFgRequested, cx| {
        drop(win.update(cx, |_, window, cx| on_open_optiscaler_fg(window, cx)));
    })
    .detach();
    let e_act = entity.clone();
    let e_dot = entity.clone();
    let e_tip = entity.clone();
    let e_obs = entity.clone();
    FrameGenHandle {
        view: entity.into(),
        activate: Rc::new(move |window, cx| e_act.update(cx, |f, cx| f.activate(window, cx))),
        sidebar_dot: Rc::new(move |cx| e_dot.read(cx).sidebar_dot(cx)),
        sidebar_warning_tooltip: Rc::new(move |cx| e_tip.read(cx).sidebar_warning_tooltip(cx)),
        observe: Rc::new(move |cb, cx| cx.observe(&e_obs, move |_, cx| cb(cx))),
    }
}

/// Build an opaque [`VkBasaltHandle`] for [`irori_ui::hooks::Hooks`].
pub fn vkbasalt_panel_handle(id: GameId, window: &mut Window, cx: &mut App) -> VkBasaltHandle {
    i18n::register();
    let entity = cx.new(|cx| VkBasaltPanel::new(id, window, cx));
    let e_act = entity.clone();
    let e_key = entity.clone();
    let e_obs = entity.clone();
    let source_available = entity.clone();
    let source_active = entity.clone();
    VkBasaltHandle {
        is_active: Rc::new(move |cx| source_active.read(cx).active(cx)),
        available: Rc::new(move |cx| source_available.read(cx).available()),
        view: entity.into(),
        activate: Rc::new(move |window, cx| e_act.update(cx, |v, cx| v.activate(window, cx))),
        set_toggle_key: Rc::new(move |key, window, cx| {
            e_key.update(cx, |v, cx| v.set_toggle_key(key, window, cx));
        }),
        observe: Rc::new(move |cb, cx| cx.observe(&e_obs, move |_, cx| cb(cx))),
    }
}

/// Build an opaque [`ActivatableViewHandle`] for [`HexPatchesPanel`].
pub fn hex_patches_panel_handle(
    id: GameId,
    window: &mut Window,
    cx: &mut App,
) -> ActivatableViewHandle {
    i18n::register();
    let entity = cx.new(|cx| HexPatchesPanel::new(id, window, cx));
    let e_act = entity.clone();
    let e_obs = entity.clone();
    ActivatableViewHandle {
        view: entity.into(),
        activate: Rc::new(move |window, cx| e_act.update(cx, |h, cx| h.activate(window, cx))),
        set_embedded: Rc::new(|_, _| {}),
        observe_in: Rc::new(move |cb, window, cx| {
            let win = window.window_handle();
            cx.observe(&e_obs, move |_, cx| {
                drop(win.update(cx, |_, window, cx| cb(window, cx)));
            })
        }),
    }
}

/// Build an opaque [`ActivatableViewHandle`] for [`ModsQuickPanel`].
pub fn mods_quick_panel_handle(
    id: GameId,
    _window: &mut Window,
    cx: &mut App,
) -> ActivatableViewHandle {
    i18n::register();
    let entity = cx.new(|_| ModsQuickPanel::new(id, false));
    let e_act = entity.clone();
    let e_emb = entity.clone();
    let e_obs = entity.clone();
    ActivatableViewHandle {
        view: entity.into(),
        activate: Rc::new(move |window, cx| e_act.update(cx, |m, cx| m.activate(window, cx))),
        set_embedded: Rc::new(move |embedded, cx| {
            e_emb.update(cx, |m, _| m.set_embedded(embedded));
        }),
        observe_in: Rc::new(move |cb, window, cx| {
            let win = window.window_handle();
            cx.observe(&e_obs, move |_, cx| {
                drop(win.update(cx, |_, window, cx| cb(window, cx)));
            })
        }),
    }
}

#[cfg(test)]
pub(crate) fn lock_test_settings() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod ui_tests;
