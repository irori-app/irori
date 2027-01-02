#![forbid(unsafe_code)]
//! Unified Addons settings feature (`irori-extensions-ui`) combining
//! declarative Theme/Layout Packs and sandboxed Functional Extensions /
//! Custom Store Adapters.
//!
//! Public seam:
//! - [`init`] registers the scoped `game.`, `settings.`, `manage.`, `shell.`, and
//!   `bigpicture.` translation catalogs.
//! - [`addons_view`] builds an embedded `AnyView` for `SettingsView`.
//! - [`hooks`] builds the [`irori_ui::hooks::AddonsHooks`] bundle installed by
//!   `crates/irori`.
//! - [`open_addon_modal`] handles validated `irori://addon/<id>` deep links.
//! - [`open_ext_dev_modal`] handles `--ext-dev <dir>` ephemeral session consent.

pub mod addon_modal;
mod author_options;
pub mod catalog;
pub mod consent_modal;
mod dev_extension;
mod dev_watch;
pub use dev_watch::watch_pack_edits;
pub mod diagnostics;
pub mod ext_collections;
mod i18n;
mod local_import;
pub mod model;
pub mod ops;
mod scene_controls;
pub mod slot_host;
pub mod slots_prefs;
pub mod state;
pub mod trial_bar;
pub mod view;

mod help;

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::{AnyView, App, Window};
use irori_ui::hooks::{AddonsHooks, PackApplyCallbacks};

pub use addon_modal::{open_addon_modal, open_ext_dev_modal};
pub use i18n::CATALOGS;
use slot_host::quick_dialogs::ui_bridge;
pub use slot_host::quick_dialogs::{ExtAppCallbacks, attach_ui_bridge};
pub use view::AddonsView;

/// Register the co-located Addons translations and shared core catalogs.
pub fn init(cx: &mut App) {
    i18n::register();
    irori_ui::theme_registry::register::<model::AddonsTab>(cx);
}

/// Deliver an `irori://ext/<id>/...` OAuth callback URL to a pending `host.auth.oauth` call.
pub fn deliver_oauth_callback(ext_id: &str, raw_url: &str) -> bool {
    ui_bridge().deliver_oauth_callback(ext_id, raw_url)
}

/// Wire live extension host callbacks (`settings_resolver`, file pickers,
/// `save_as`, browser open, OAuth callback, optional permissions prompt,
/// emulators provider, and shell app callbacks) onto `ext_host`.
pub fn bind_host_capabilities(
    ext_host: &Arc<irori_extensions::ExtHostManager>,
    emulators_provider: Option<irori_extensions::EmulatorsProvider>,
    mut app_callbacks: ExtAppCallbacks,
) {
    let bridge = ui_bridge();
    let Some(caps) = ext_host.host_capabilities() else {
        bridge.set_callbacks(app_callbacks);
        return;
    };
    if app_callbacks.on_selected.is_none() {
        let caps_sel = Arc::clone(&caps);
        app_callbacks.on_selected = Some(Arc::new(move |keys: &[String]| {
            caps_sel.set_selected_games(keys.to_vec());
        }));
    }
    bridge.set_callbacks(app_callbacks);
    let b_rpc = Arc::clone(&bridge);
    caps.set_ui_rpc_hook(Arc::new(move |ext_id, method, params, has_gesture| {
        let b = Arc::clone(&b_rpc);
        Box::pin(async move { b.dispatch_ui_rpc(ext_id, method, params, has_gesture).await })
    }));
    caps.set_launch_confirm_hook(Arc::new(|_id, action, label| {
        confirm_extension_launch(action, label)
    }));
    let host = Arc::clone(ext_host);
    let caps_ref = Arc::clone(&caps);
    caps.set_settings_resolver(Arc::new(move |ext_id| {
        let key = irori_extensions::WorkerKey::default_slot(ext_id);
        let mut map = host
            .registered_manifest(&key)
            .and_then(|m| {
                m.options
                    .as_deref()
                    .and_then(|s| host.load_options(&m).ok().map(|sel| sel.values(s)))
            })
            .unwrap_or_default();
        if let Ok(Some(raw)) = caps_ref
            .kv()
            .get(&key, author_options::ext_schema::EXT_SETTINGS_KV_KEY)
            && let Ok(extra) =
                serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&raw)
        {
            for (k, v) in extra {
                map.insert(k, v);
            }
        }
        map
    }));
    let b_pick = Arc::clone(&bridge);
    caps.files().set_picker_hook(Arc::new(move |_ext, perm| {
        let perm = Some(perm.clone());
        b_pick
            .request_sync(|reply| slot_host::quick_dialogs::UiBridgeReq::PickPath {
                perm,
                save_as: None,
                reply,
            })
            .flatten()
    }));
    let b_save = Arc::clone(&bridge);
    caps.files().set_save_as_hook(Arc::new(move |_ext, name| {
        let save_as = Some(name.to_owned());
        b_save
            .request_sync(|reply| slot_host::quick_dialogs::UiBridgeReq::PickPath {
                perm: None,
                save_as,
                reply,
            })
            .flatten()
    }));
    let b_url = Arc::clone(&bridge);
    caps.set_browser_hook(Arc::new(move |url| {
        if !b_url.send(slot_host::quick_dialogs::UiBridgeReq::OpenUrl(
            url.to_owned(),
        )) {
            anyhow::bail!("active window unavailable to open browser");
        }
        Ok(())
    }));
    let b_oauth = Arc::clone(&bridge);
    caps.set_oauth_hook(Arc::new(move |ext_id, auth_url, _redirect| {
        let bridge = Arc::clone(&b_oauth);
        Box::pin(async move {
            let rx = bridge.register_oauth(&ext_id);
            bridge.send(slot_host::quick_dialogs::UiBridgeReq::OpenUrl(auth_url));
            tokio::time::timeout(std::time::Duration::from_secs(300), rx)
                .await
                .map_err(|_| anyhow::anyhow!("OAuth callback timed out"))?
                .map_err(|_| anyhow::anyhow!("OAuth callback cancelled"))
        })
    }));
    let b_opt = Arc::clone(&bridge);
    caps.set_optional_permission_prompt(Arc::new(move |ext_id, perm| {
        let bridge = Arc::clone(&b_opt);
        let (title, body) = (
            format!("{ext_id} · Permission request"),
            format!("Allow `{ext_id}` to use optional permission `{perm}`?"),
        );
        Box::pin(async move {
            let (tx, rx) = tokio::sync::oneshot::channel();
            if !bridge.send(slot_host::quick_dialogs::UiBridgeReq::Confirm {
                title,
                body,
                danger: false,
                reply: tx,
            }) {
                return false;
            }
            rx.await.unwrap_or(false)
        })
    }));
    if let Some(ep) = emulators_provider {
        caps.set_emulators_provider(ep);
    }
}

/// Request user confirmation for a gesture-gated extension launch/install/uninstall action.
fn confirm_extension_launch(action: &'static str, game_label: String) -> bool {
    ui_bridge()
        .request_sync(|reply| slot_host::quick_dialogs::UiBridgeReq::Confirm {
            title: format!("Confirm extension {action}"),
            body: format!("An extension requested to {action} `{game_label}`."),
            danger: matches!(action, "stop" | "uninstall"),
            reply,
        })
        .unwrap_or(false)
}

/// Build the [`AddonsHooks`] bundle wired into [`irori_ui::hooks::Hooks`] by
/// `crates/irori`.
pub fn hooks(pack_apply: PackApplyCallbacks) -> AddonsHooks {
    let apply_for_settings = pack_apply.clone();
    let apply_for_manage = pack_apply.clone();
    let apply_for_trial = pack_apply.clone();
    let apply_for_bp = pack_apply.clone();

    AddonsHooks {
        packs_settings_panel: Some(Arc::new(move |window, cx| {
            init(cx);
            slots_prefs::packs_settings_panel_view(apply_for_settings.clone(), window, cx)
        })),
        extensions_manage_tab: Some(Arc::new(move |window, cx| {
            init(cx);
            catalog::extensions_manage_tab_handle(apply_for_manage.clone(), window, cx)
        })),
        trial_bar_view: Some(Arc::new(move |window, cx| {
            init(cx);
            trial_bar::trial_bar_view(apply_for_trial.clone(), window, cx)
        })),
        card: Some(irori_ui_widgets::cards::live),
        named_card: Some(irori_ui_widgets::cards::named),
        region_strip: Some(irori_ui_widgets::widgets::library::strip),
        region_feature: Some(irori_ui_widgets::widgets::library::feature),
        game_image: Some(irori_ui_widgets::widgets::images::render),
        library_shelf: Some(irori_ui_widgets::widgets::library_shelf),
        widget_panel: Some(irori_ui_widgets::widgets::render),
        named_slot: Some(slot_host::named_slot),
        studio_mixer: Some(slots_prefs::studio_mix),
        headlines: None,
        orbit: Some(irori_ui_widgets::orbit::render),
        named_badge: Some(slot_host::named_badge),
        game_card_badges: Some(Arc::new(slot_host::game_card_badges)),
        sidebar_pages: Some(Arc::new(slot_host::sidebar_pages)),
        bp_extension_shelves: Some(Arc::new(slot_host::bp_extension_shelves)),
        customize_pack: Some(author_options::pack),
        bp_packs_panel: Some(Arc::new(move |window, cx| {
            init(cx);
            slots_prefs::bp_packs_panel_view(apply_for_bp.clone(), window, cx)
        })),
        ensure_ext_collections: Some(Arc::new(ext_collections::ensure)),
        ext_collections_with_rev: Some(Arc::new(ext_collections::current_with_rev)),
        library_add_menu: Some(Arc::new(slot_host::desk_policy::append_library_add_menu)),
        library_sync: Some(Arc::new(slot_host::desk_policy::sync_library_live_state)),
        trigger_moment: Some(Arc::new(slot_host::desk_policy::trigger_moments)),
        ext_game_menu: Some(Arc::new(slot_host::desk_policy::append_ext_game_menu)),
        pack_apply,
    }
}

/// Build the embedded unified Addons view for [`irori_ui::hooks::Hooks`].
pub fn addons_view(window: &mut Window, cx: &mut App) -> AnyView {
    init(cx);
    catalog::extensions_manage_tab_handle(
        irori_ui::hooks::addons::pack_apply_callbacks(cx),
        window,
        cx,
    )
    .view
}

/// Open the `irori://addon/<id>` preview/manage modal with i18n initialized.
pub fn open_addon_deep_link(addon_id: String, window: &mut Window, cx: &mut App) {
    init(cx);
    addon_modal::open_details(addon_id, window, cx);
}

/// Open the `--ext-dev <dir>` ephemeral session consent modal with i18n initialized.
pub fn open_dev_extension(dir: PathBuf, window: &mut Window, cx: &mut App) {
    init(cx);
    open_ext_dev_modal(dir, window, cx);
}

/// Dispatch CLI `irori://addon/<id>` and `--ext-dev <dir>` intents cleanly.
pub fn handle_cli_addons(
    addon: Option<String>,
    ext_dev: Option<PathBuf>,
    window: &mut Window,
    cx: &mut App,
) {
    if let Some(id) = addon {
        open_addon_deep_link(id, window, cx);
    } else if let Some(dir) = ext_dev {
        open_dev_extension(dir, window, cx);
    }
}

/// Drop discardable 1.7.0 extension caches (idle community catalog snapshot and
/// declarative UI slot cache) without interrupting active Quick Peek or Trial sessions.
pub fn clear_volatile_caches(cx: &mut App) {
    trial_bar::clear_idle_catalog_cache(cx);
    slot_host::clear_slot_cache(cx);
}

#[cfg(test)]
mod tests;
