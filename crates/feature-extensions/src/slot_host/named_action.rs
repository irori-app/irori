//! Interactive `ui.action` dispatch for named v2 `extension_slot` widgets.

use std::sync::Arc;

use gpui_kit::{App, Window};
use irori_core::GameId;
use irori_extensions::ui_slot_runner::invoke_slot_action;
use irori_extensions::{CallCancelledError, UiActionOutcome, UiSlotKind};
use irori_ui::components::ext_slot::{
    ExtSlotActionFn, apply_ext_slot_feedback, ext_slot_action_handler, restore_ext_slot_focus,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::state::AppState;
use irori_ui::{backend, run, toast};

use super::{build_slot_action_params, install_slot_host, is_ext_suppressed};

/// Build an interactive `ExtSlotActionFn` wired into `render_ext_slot_widget`
/// for a named extension slot (`UiSlotKind::Named`).
pub(super) fn named_slot_action_handler(
    ext_id: String,
    slot: UiSlotKind,
    scope_key: String,
    game: Option<(GameId, String)>,
) -> ExtSlotActionFn {
    ext_slot_action_handler(move |action_id, window, cx| {
        dispatch_named_slot_action(
            ext_id.clone(),
            slot.clone(),
            scope_key.clone(),
            game.clone(),
            action_id,
            window,
            cx,
        );
    })
}

/// Apply a validated `ui.action` outcome for a named slot: surface `copy_text`
/// and `notice`, replace the cached `UiSlotNode` in `SlotCache`, and notify.
pub(super) fn apply_named_slot_outcome(
    ext_id: &str,
    slot: &UiSlotKind,
    scope_key: &str,
    out: UiActionOutcome,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    apply_ext_slot_feedback(
        out.copy_text,
        out.notice,
        t("manage.addons.slot.copied"),
        window,
        cx,
    );
    let Some(node) = out.node else {
        return false;
    };
    let model = install_slot_host(cx);
    let mut replaced = false;
    model.update(cx, |m, cx| {
        if m.cache
            .replace_section_node(slot.clone(), scope_key, ext_id, node)
        {
            replaced = true;
            m.bump(cx);
            cx.refresh_windows();
        }
    });
    replaced
}

/// Execute `invoke_slot_action` off-thread for a `UiSlotKind::Named` control
/// (`Button` or `Tabs`), cancelling any superseded in-flight action for the
/// same `(slot, scope_key)`.
pub(super) fn dispatch_named_slot_action(
    ext_id: String,
    slot: UiSlotKind,
    scope_key: String,
    game: Option<(GameId, String)>,
    action_id: String,
    window: &mut Window,
    cx: &mut App,
) {
    if cx.try_global::<AppState>().is_none() || is_ext_suppressed(cx) {
        return;
    }
    let cancel_key = (slot.clone(), scope_key.clone());
    let model = install_slot_host(cx);
    let (seq, cancel) = model.update(cx, |m, _| {
        m.begin_named_action(slot.clone(), scope_key.clone())
    });

    let target_id = ext_id.clone();
    let host = Arc::clone(&backend(cx).ext_host);
    let game_ref = game.as_ref().map(|(id, title)| (id, title.as_str()));
    let params = build_slot_action_params(slot.clone(), &action_id, game_ref);
    let previous = window.focused(cx);
    let guard = cancel.clone();
    let slot_for_ipc = slot.clone();
    let task = run(cx, async move {
        invoke_slot_action(host, target_id, slot_for_ipc, params, cancel).await
    });
    window
        .spawn(cx, async move |cx| {
            let res = task.await;
            if let Err(e) = cx.update(|w, cx| {
                let model = install_slot_host(cx);
                model.update(cx, |m, _| m.finish_named_action(&cancel_key, seq));
                if guard.is_cancelled() {
                    return;
                }
                match res {
                    Ok(out) => {
                        apply_named_slot_outcome(&ext_id, &slot, &scope_key, out, w, cx);
                    }
                    Err(err) if !CallCancelledError::is_in(&err) => {
                        tracing::warn!(ext_id = %ext_id, error = %err, "named extension ui.action failed");
                        let title = t_args("manage.addons.slot.action_failed", &[("ext", &ext_id)]);
                        restore_ext_slot_focus(previous.as_ref(), w, cx);
                        toast::notify_error(title, &err, w, cx);
                    }
                    Err(_) => {}
                }
            }) {
                tracing::debug!("named slot action UI update dropped: {e:#}");
            }
        })
        .detach();
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, OnceLock};

    use gpui_kit::component::Root;
    use gpui_kit::{
        AppContext as _, Context, IntoElement, ParentElement as _, Render, Styled as _,
        TestAppContext, Window, div,
    };
    use irori_core::{GameId, GameInfo, Paths, Runner};
    use irori_extensions::{
        DEFAULT_SLOT_ID, ExtensionManifest, ExtensionPermissions, RenderedSlotSection,
        UiActionOutcome, UiSlotKind, UiSlotNode, UiSlotTab,
    };
    use irori_services::Backend;

    use super::*;
    use crate::slot_host::{
        SlotCacheKey, build_slot_action_params, current_library_revision, install_slot_host,
        named_slot,
    };

    fn ensure_paths() {
        static ROOT: OnceLock<tempfile::TempDir> = OnceLock::new();
        ROOT.get_or_init(|| {
            let tmp = tempfile::tempdir().expect("create temp test paths dir");
            let _ = Paths::init(Paths::under(tmp.path()));
            tmp
        });
    }

    #[test]
    fn build_slot_action_params_supports_named_slots_for_buttons_and_tabs() {
        let slot = UiSlotKind::Named {
            slot_id: "hero_stats".into(),
        };
        let id = GameId::new(Runner::Steam, "620");
        let params = build_slot_action_params(slot, "tab:details", Some((&id, "Portal 2")));
        assert_eq!(params["slot"], "slot:hero_stats");
        assert_eq!(params["action_id"], "tab:details");
        assert_eq!(params["runner"], "steam");
        assert_eq!(params["app_name"], "620");
        assert_eq!(params["title"], "Portal 2");
    }

    #[gpui_kit::test]
    fn named_slot_wires_interactive_actions_updates_cache_and_surfaces_feedback(
        cx: &mut TestAppContext,
    ) {
        struct NamedSlotHostView {
            provider: &'static str,
            primary_slot_id: &'static str,
            secondary_slot_id: &'static str,
            game: Arc<GameInfo>,
        }

        impl Render for NamedSlotHostView {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                div()
                    .size_full()
                    .child(named_slot(
                        self.provider,
                        self.primary_slot_id,
                        Some(Arc::clone(&self.game)),
                        Some("fallback"),
                        window,
                        cx,
                    ))
                    .child(named_slot(
                        self.provider,
                        self.secondary_slot_id,
                        Some(Arc::clone(&self.game)),
                        Some("fallback-2"),
                        window,
                        cx,
                    ))
            }
        }

        ensure_paths();
        cx.executor().allow_parking();
        let backend = Backend::start_for_tests(|_, _| Vec::new()).expect("backend for tests");
        let provider = "community.pulso";
        let slot_id = "hero_stats";
        let secondary_slot_id = "secondary_stats";
        let slot = UiSlotKind::Named {
            slot_id: slot_id.into(),
        };
        let secondary_slot = UiSlotKind::Named {
            slot_id: secondary_slot_id.into(),
        };
        backend
            .settings
            .update_app(|s| s.enabled_extensions = vec![provider.into()]);
        backend
            .ext_host
            .set_enabled_extensions(vec![provider.into()]);
        backend.ext_host.register_extension(
            DEFAULT_SLOT_ID,
            ExtensionManifest {
                events: Default::default(),
                commands: Vec::new(),
                manifest_version: 1,
                options: None,
                id: provider.into(),
                name: "Pulso".into(),
                version: "1.0.0".into(),
                api_version: "1".into(),
                entry: "index.js".into(),
                permissions: ExtensionPermissions {
                    ui_slots: vec!["slot:hero_stats".into(), "slot:secondary_stats".into()],
                    ..Default::default()
                },
            },
            "// pulso".into(),
        );

        let model = cx.update(|cx| {
            gpui_kit::init(cx);
            irori_ui::init(backend.clone(), cx);
            crate::init(cx);
            install_slot_host(cx)
        });

        let game = Arc::new(
            GameInfo {
                runner: Some(Runner::Steam),
                app_name: "620".into(),
                title: "Portal 2".into(),
                ..Default::default()
            }
            .finalize(),
        );
        let scope_key = format!("{provider}:{}", game.id().key());
        let initial_node = UiSlotNode::Tabs {
            active: "summary".into(),
            tabs: vec![
                UiSlotTab {
                    id: "summary".into(),
                    label: "Summary".into(),
                },
                UiSlotTab {
                    id: "history".into(),
                    label: "History".into(),
                },
            ],
            content: Box::new(UiSlotNode::Button {
                label: "Refresh".into(),
                action_id: "refresh".into(),
            }),
        };
        let secondary_node = UiSlotNode::Button {
            label: "Pin".into(),
            action_id: "pin".into(),
        };
        let rev = cx.read(current_library_revision);
        model.read_with(cx, |m, _| {
            m.cache.insert(
                SlotCacheKey::new(slot.clone(), scope_key.clone(), rev),
                vec![RenderedSlotSection {
                    ext_id: provider.into(),
                    ext_name: "Pulso".into(),
                    node: initial_node,
                }],
            );
            m.cache.insert(
                SlotCacheKey::new(secondary_slot.clone(), scope_key.clone(), rev),
                vec![RenderedSlotSection {
                    ext_id: provider.into(),
                    ext_name: "Pulso".into(),
                    node: secondary_node,
                }],
            );
        });

        let game_for_view = Arc::clone(&game);
        let (_, visual) = cx.add_window_view(|window, cx| {
            let view = cx.new(|_| NamedSlotHostView {
                provider,
                primary_slot_id: slot_id,
                secondary_slot_id,
                game: game_for_view,
            });
            Root::new(view, window, cx)
        });
        visual.run_until_parked();

        // Two named slots from the same provider render distinct GPUI ElementIds.
        let tab_bounds = visual
            .debug_bounds("ext-slot-community.pulso:hero_stats-tab-0-1")
            .expect("named_slot must render interactive Tabs controls from cached UiSlotNode");
        let btn_bounds = visual
            .debug_bounds("ext-slot-community.pulso:hero_stats-btn-1")
            .expect("named_slot must render interactive Button controls from cached UiSlotNode");
        let secondary_btn_bounds = visual
            .debug_bounds("ext-slot-community.pulso:secondary_stats-btn-0")
            .expect("second named_slot from same provider must not collide on ElementId");

        let before_seq = visual.read(|cx| model.read(cx).next_named_action_seq);
        visual.simulate_click(tab_bounds.center(), gpui_kit::Modifiers::none());
        assert_eq!(
            visual.read(|cx| model.read(cx).next_named_action_seq),
            before_seq + 1,
            "clicking Tabs in named_slot must dispatch an interactive action"
        );

        visual.simulate_click(secondary_btn_bounds.center(), gpui_kit::Modifiers::none());
        assert_eq!(
            visual.read(|cx| model.read(cx).next_named_action_seq),
            before_seq + 2,
            "clicking Button in second named_slot from same provider must dispatch independently"
        );

        visual.simulate_click(btn_bounds.center(), gpui_kit::Modifiers::none());
        assert_eq!(
            visual.read(|cx| model.read(cx).next_named_action_seq),
            before_seq + 3,
            "clicking Button in named_slot must dispatch an interactive action"
        );

        // Verify superseding cancellation and leak-free completion cleanup on SlotHostModel.
        visual.update(|_, cx| {
            model.update(cx, |m, _| {
                m.cancel_named_actions();
                let (seq1, tok1) = m.begin_named_action(slot.clone(), scope_key.clone());
                let (seq2, tok2) = m.begin_named_action(secondary_slot.clone(), scope_key.clone());
                assert!(
                    !tok1.is_cancelled(),
                    "action on secondary_slot must not cancel hero_stats"
                );
                let (seq3, tok3) = m.begin_named_action(slot.clone(), scope_key.clone());
                assert!(
                    tok1.is_cancelled(),
                    "new action on same (slot, scope_key) must cancel prior in-flight token"
                );
                assert!(!tok2.is_cancelled());
                assert!(!tok3.is_cancelled());
                // Stale completion for seq1 must not evict seq3.
                m.finish_named_action(&(slot.clone(), scope_key.clone()), seq1);
                assert!(
                    m.named_action_cancels
                        .contains_key(&(slot.clone(), scope_key.clone()))
                );
                // Current completions remove their own entries cleanly (no unbounded growth).
                m.finish_named_action(&(slot.clone(), scope_key.clone()), seq3);
                m.finish_named_action(&(secondary_slot.clone(), scope_key.clone()), seq2);
                assert!(m.named_action_cancels.is_empty());
            });
        });

        visual.update(|window, cx| {
            let before_gen = model.read(cx).generation;
            let updated_node = UiSlotNode::Tabs {
                active: "history".into(),
                tabs: vec![
                    UiSlotTab {
                        id: "summary".into(),
                        label: "Summary".into(),
                    },
                    UiSlotTab {
                        id: "history".into(),
                        label: "History".into(),
                    },
                ],
                content: Box::new(UiSlotNode::Text {
                    text: "Updated from ui.action".into(),
                    muted: false,
                }),
            };
            let replaced = apply_named_slot_outcome(
                provider,
                &slot,
                &scope_key,
                UiActionOutcome {
                    node: Some(updated_node.clone()),
                    copy_text: Some("portal2-stats".into()),
                    notice: Some("Stats copied".into()),
                },
                window,
                cx,
            );
            assert!(
                replaced,
                "apply_named_slot_outcome must replace cached node"
            );
            assert!(
                model.read(cx).generation > before_gen,
                "SlotHostModel generation must bump after node update"
            );
            assert_eq!(
                cx.read_from_clipboard().and_then(|c| c.text()),
                Some("portal2-stats".into()),
                "copy_text must be written to clipboard"
            );
            let cached = model
                .read(cx)
                .cache
                .get_arc(slot.clone(), &scope_key, rev)
                .expect("updated entry still cached");
            assert_eq!(cached[0].node, updated_node);
        });

        backend
            .settings
            .update_app(|s| s.enabled_extensions.clear());
        backend
            .ext_host
            .set_enabled_extensions(Vec::<String>::new());
    }
}
