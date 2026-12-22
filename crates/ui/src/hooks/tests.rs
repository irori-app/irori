//! Unit tests for `irori_ui::hooks` default fallbacks and registration.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui_kit::TestAppContext;
use irori_core::{GameId, Runner};

use super::{
    Hooks, install, romm_configured, show_unlocks, steam_launch_state, steam_library_hint_shown,
    sync_romm,
};

#[gpui_kit::test]
fn hooks_default_fallbacks_when_uninstalled(cx: &mut TestAppContext) {
    cx.update(|cx| {
        assert!(!romm_configured(cx));
        assert!(!steam_library_hint_shown(cx));
        assert!(sync_romm(cx).is_none());
        assert!(steam_launch_state("42".into(), cx).is_none());
        assert!(!show_unlocks(GameId::new(Runner::Steam, "42"), vec![], cx));
    });
}

#[gpui_kit::test]
fn hooks_dispatch_installed_callbacks(cx: &mut TestAppContext) {
    let called = Arc::new(AtomicBool::new(false));
    let called_clone = called.clone();
    cx.update(|cx| {
        install(
            Hooks {
                romm_configured: Some(Arc::new(|_| true)),
                show_unlocks: Some(Arc::new(move |_, _, _| {
                    called_clone.store(true, Ordering::SeqCst);
                    true
                })),
                ..Hooks::default()
            },
            cx,
        );
        assert!(romm_configured(cx));
        assert!(show_unlocks(GameId::new(Runner::Steam, "42"), vec![], cx));
    });
    assert!(called.load(Ordering::SeqCst));
}
