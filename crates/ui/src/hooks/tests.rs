//! Unit tests for `irori_ui::hooks` default fallbacks and registration.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui_kit::TestAppContext;
use irori_core::{GameId, Runner};

use super::{
    AddonBpShelf, AddonBpShelfEntry, AddonsHooks, Hooks, PackApplyCallbacks, bp_extension_shelves,
    game_card_badges, has_addons, install, pack_apply_callbacks, romm_configured, show_unlocks,
    sidebar_pages, steam_launch_state, steam_library_hint_shown, sync_romm,
};

#[gpui_kit::test]
fn hooks_default_fallbacks_when_uninstalled(cx: &mut TestAppContext) {
    cx.update(|cx| {
        assert!(!romm_configured(cx));
        assert!(!steam_library_hint_shown(cx));
        assert!(sync_romm(cx).is_none());
        assert!(steam_launch_state("42".into(), cx).is_none());
        assert!(!show_unlocks(GameId::new(Runner::Steam, "42"), vec![], cx));
        assert!(!has_addons(cx));
        assert!(game_card_badges(&GameId::new(Runner::Steam, "42"), cx).is_empty());
        assert!(sidebar_pages(cx).is_empty());
        assert!(bp_extension_shelves(cx).is_empty());
        assert!(pack_apply_callbacks(cx).swap_icon_overlay.is_none());
    });
}

#[gpui_kit::test]
fn hooks_dispatch_installed_callbacks(cx: &mut TestAppContext) {
    let called = Arc::new(AtomicBool::new(false));
    let called_clone = called.clone();
    let invalidated = Arc::new(AtomicBool::new(false));
    let invalidated_clone = invalidated.clone();
    cx.update(|cx| {
        install(
            Hooks {
                romm_configured: Some(Arc::new(|_| true)),
                show_unlocks: Some(Arc::new(move |_, _, _| {
                    called_clone.store(true, Ordering::SeqCst);
                    true
                })),
                addons: AddonsHooks {
                    bp_extension_shelves: Some(Arc::new(|_| {
                        vec![AddonBpShelf {
                            extension_id: "community.short".into(),
                            title: "Short Games".into(),
                            entries: vec![AddonBpShelfEntry {
                                runner: "steam".into(),
                                app_name: "620".into(),
                                subtitle: Some("3h".into()),
                            }],
                        }]
                    })),
                    pack_apply: PackApplyCallbacks {
                        invalidate_sound_pack_cache: Some(Arc::new(move || {
                            invalidated_clone.store(true, Ordering::SeqCst);
                        })),
                        ..PackApplyCallbacks::default()
                    },
                    ..AddonsHooks::default()
                },
                ..Hooks::default()
            },
            cx,
        );
        assert!(romm_configured(cx));
        assert!(show_unlocks(GameId::new(Runner::Steam, "42"), vec![], cx));
        let shelves = bp_extension_shelves(cx);
        assert_eq!(shelves.len(), 1);
        assert_eq!(shelves[0].extension_id, "community.short");
        pack_apply_callbacks(cx).invalidate_sounds();
    });
    assert!(called.load(Ordering::SeqCst));
    assert!(invalidated.load(Ordering::SeqCst));
}
