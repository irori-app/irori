//! Performance HUD settings feature (MangoHud on Linux, Metal HUD on macOS,
//! RTSS on Windows).
//!
//! Public seam:
//! - [`init`] registers the scoped `settings.` translation catalogs.
//! - [`hud_panel_handle`] builds an opaque [`irori_ui::hooks::HudPanelHandle`]
//!   for `SettingsView` and `GameSettingsView`.
//! - [`hud::HudPanel`] and [`hud::HudPanelScope`] expose the panel directly for
//!   tests and embedding.

pub mod hud;
mod i18n;

use std::rc::Rc;

use gpui_kit::{App, AppContext as _, Window};
use irori_ui::hooks::{HudPanelHandle, HudPanelScope, OpenFpsCapCb};

pub use hud::{HudPanel, HudPreview, ShortcutRecorder};
pub use i18n::CATALOGS;

/// Register the co-located HUD translations and shared `settings.` catalog.
pub fn init(_cx: &mut App) {
    i18n::register();
}

/// Build an opaque Performance HUD panel handle for [`irori_ui::hooks::Hooks`].
pub fn hud_panel_handle(
    scope: HudPanelScope,
    pinned_preview: bool,
    on_open_fps_cap: Option<OpenFpsCapCb>,
    window: &mut Window,
    cx: &mut App,
) -> HudPanelHandle {
    i18n::register();
    let entity = cx.new(|cx| {
        let mut panel = HudPanel::new(scope, None, window, cx).with_pinned_preview(pinned_preview);
        if let Some(cb) = on_open_fps_cap {
            panel = panel.with_open_fps_cap(cb);
        }
        panel
    });
    let view = entity.clone().into();
    let entity_work = entity.clone();
    let binding = entity.downgrade();
    let overview = entity.downgrade();
    let entity_tab = entity;
    HudPanelHandle {
        view,
        bind_frame_rate: Rc::new(move |form, cx| {
            if let Some(entity) = binding.upgrade() {
                entity.update(cx, |p, cx| p.bind_frame_rate(form, cx));
            }
        }),
        show_overview: Rc::new(move |cx| {
            if let Some(entity) = overview.upgrade() {
                entity.update(cx, |p, cx| p.show_overview(cx));
            }
        }),
        has_active_work: Rc::new(move |cx| entity_work.read(cx).has_active_work(cx)),
        set_tab_by_id: Rc::new(move |tab, cx| {
            entity_tab.update(cx, |h, cx| h.set_tab_by_id(tab, cx))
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
