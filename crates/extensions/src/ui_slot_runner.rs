//! Layer 3 declarative UI slot orchestration (`game_page_section` discovery,
//! lazy registration, bounded off-thread `ui.slot` / `ui.action` dispatch, and
//! strict tree/outcome validation).
//!
//! Zero-idle-overhead invariants:
//! - Short-circuits immediately with zero disk I/O and zero worker spawns when
//!   `--safe-mode` suppresses `ext_host` or when no extensions are enabled.
//! - Verifies installed bundles against [`crate::ConsentStore`] before lazy
//!   registration, skipping any extension that does not declare the requested
//!   slot in its approved grant.
//! - Isolates per-extension errors and cancellations so one broken extension
//!   never disrupts other slots or the Game Page.

use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use irori_core::cmd_spec::CancellationToken;
use serde_json::Value;

use crate::ext_host::{
    CallCancelledError, DEFAULT_SLOT_ID, ExtHostManager, ExtensionManifest, WorkerKey,
};
use crate::ui_slot::{
    GamePageSlotPayload, MAX_TEXT_CHARS, UiActionOutcome, UiActionPayload, UiSlotKind, UiSlotNode,
    validate_action_outcome_with_hosts, validate_slot_tree_with_hosts,
};

/// Bounded timeout for `game_page_section` `ui.slot` resolution so a cold
/// mediated `host.http.fetch` completes off-thread while cached `host.kv` reads
/// finish in milliseconds.
pub const GAME_PAGE_SLOT_TIMEOUT_MS: u64 = 3_000;

/// Bounded timeout for interactive `ui.action` invocations.
pub const UI_ACTION_TIMEOUT_MS: u64 = 2_000;

/// One validated `game_page_section` slot returned by an extension.
#[derive(Debug, Clone, PartialEq)]
pub struct RenderedSlotSection {
    pub ext_id: String,
    pub ext_name: String,
    pub node: UiSlotNode,
}

/// Headless per-page state for `game_page_section` slots, owning cancellation
/// lifecycle so dropping or reloading a page cancels in-flight invocations.
#[derive(Default)]
pub struct GamePageSlotState {
    sections: Vec<RenderedSlotSection>,
    cancel: Option<CancellationToken>,
    enabled_fingerprint: Vec<String>,
}

impl GamePageSlotState {
    pub fn sections(&self) -> &[RenderedSlotSection] {
        &self.sections
    }

    pub fn is_empty(&self) -> bool {
        self.sections.is_empty()
    }

    pub fn enabled_changed(&self, enabled: &[String]) -> bool {
        self.enabled_fingerprint != enabled
    }

    /// Cancel any in-flight invocation, record `enabled`, and return a fresh
    /// [`CancellationToken`] when `ext_host` has potential slot extensions.
    pub fn prepare_load(
        &mut self,
        ext_host: &ExtHostManager,
        enabled: &[String],
    ) -> Option<CancellationToken> {
        if let Some(prev) = self.cancel.take() {
            prev.cancel();
        }
        self.enabled_fingerprint = enabled.to_vec();
        if !has_potential_ui_slot_extensions(ext_host, enabled) {
            self.sections.clear();
            return None;
        }
        let token = CancellationToken::new();
        self.cancel = Some(token.clone());
        Some(token)
    }

    pub fn active_token(&self) -> CancellationToken {
        self.cancel.clone().unwrap_or_default()
    }

    pub fn set_sections(&mut self, sections: Vec<RenderedSlotSection>) {
        self.sections = sections;
    }

    /// Apply `sections` only if `token` has not been cancelled by a newer load
    /// or page drop, preventing stale async completions from wiping fresh cards.
    pub fn apply_loaded_sections(
        &mut self,
        token: &CancellationToken,
        sections: Vec<RenderedSlotSection>,
    ) -> bool {
        if token.is_cancelled() {
            return false;
        }
        self.sections = sections;
        true
    }

    pub fn replace_section_node(&mut self, ext_id: &str, node: UiSlotNode) {
        if let Some(slot) = self.sections.iter_mut().find(|s| s.ext_id == ext_id) {
            slot.node = node;
        }
    }
}

impl Drop for GamePageSlotState {
    fn drop(&mut self) {
        if let Some(token) = self.cancel.take() {
            token.cancel();
        }
    }
}

/// Construct a [`GamePageSlotPayload`] for a library game and optional linked Steam AppID.
pub fn game_page_slot_payload(
    runner: &str,
    app_name: &str,
    title: &str,
    steam_app_id: Option<String>,
) -> GamePageSlotPayload {
    GamePageSlotPayload {
        slot: UiSlotKind::GamePageSection,
        runner: runner.to_owned(),
        app_name: app_name.to_owned(),
        title: title.to_owned(),
        steam_app_id,
        os: current_os_name().to_owned(),
    }
}

/// Discovered extension target authorized for a declarative UI slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredSlotExtension {
    pub ext_id: String,
    pub ext_name: String,
}

/// Canonical OS identifier passed in [`GamePageSlotPayload::os`].
pub const fn current_os_name() -> &'static str {
    if cfg!(target_os = "linux") {
        "linux"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "windows") {
        "windows"
    } else {
        std::env::consts::OS
    }
}

/// Lock-light, zero-I/O fast path check used by UI views before dispatching any
/// background task. Returns `false` when safe mode suppresses extensions or
/// when neither settings nor the supervisor track any enabled extension.
pub fn has_potential_ui_slot_extensions(ext_host: &ExtHostManager, enabled_ids: &[String]) -> bool {
    if ext_host.is_suppressed() {
        return false;
    }
    enabled_ids.iter().any(|id| !id.trim().is_empty()) || !ext_host.enabled_extensions().is_empty()
}

fn manifest_declares_slot(manifest: &ExtensionManifest, slot: &UiSlotKind) -> bool {
    let slot_name = slot.as_str();
    manifest.events.accepts("ui.slot")
        && manifest
            .permissions
            .ui_slots
            .iter()
            .any(|s| s == slot_name.as_ref())
}

/// Discover enabled, consent-verified extensions declaring `slot` and lazily
/// register any uninstalled-in-pool bundles without spawning workers.
pub fn discover_ui_slot_extensions(
    ext_host: &ExtHostManager,
    enabled_ids: &[String],
    slot: UiSlotKind,
) -> Vec<DiscoveredSlotExtension> {
    if ext_host.is_suppressed() {
        return Vec::new();
    }
    let candidate_ids = ext_host.enabled_extensions_with(enabled_ids);
    if candidate_ids.is_empty() {
        return Vec::new();
    }
    let consent = ext_host.consent_store();
    let mut targets = Vec::new();

    for ext_id in candidate_ids {
        if ext_host.is_auto_disabled(&ext_id) {
            continue;
        }
        let slot_name = slot.as_str();
        let key = WorkerKey::default_slot(&ext_id);
        if let Some(subscribed) = ext_host.registered_ui_slot(&key, slot_name.as_ref()) {
            if subscribed && let Some(manifest) = ext_host.registered_manifest(&key) {
                targets.push(DiscoveredSlotExtension {
                    ext_id,
                    ext_name: manifest.name,
                });
            }
            continue;
        }

        let Some(store) = consent.as_ref() else {
            continue;
        };
        let grant = match store.read_grant(&ext_id) {
            Ok(Some(g)) => g,
            Ok(None) => continue,
            Err(err) => {
                tracing::warn!(ext_id, "skipping extension with unreadable grant: {err:#}");
                continue;
            }
        };
        if !grant
            .granted_permissions
            .ui_slots
            .iter()
            .any(|s| s == slot_name.as_ref())
        {
            continue;
        }
        match store.verify_installed_before_spawn(&ext_id) {
            Ok((manifest, bundle, _grant)) => {
                if manifest_declares_slot(&manifest, &slot) {
                    let ext_name = manifest.name.clone();
                    ext_host.register_extension(DEFAULT_SLOT_ID, manifest, bundle);
                    targets.push(DiscoveredSlotExtension { ext_id, ext_name });
                }
            }
            Err(err) => {
                tracing::warn!(
                    ext_id,
                    "skipping extension that failed consent verification before UI slot load: {err:#}"
                );
            }
        }
    }

    targets
}

/// Resolve all enabled, consent-verified extension slots of `slot` concurrently
/// off the UI thread, enforcing consent verification, per-slot timeout,
/// cancellation, and strict [`crate::ui_slot::validate_slot_tree`] validation.
pub async fn load_slots_for_kind(
    ext_host: Arc<ExtHostManager>,
    enabled_ids: Vec<String>,
    slot: UiSlotKind,
    payload: Value,
    cancel: CancellationToken,
) -> Vec<RenderedSlotSection> {
    if cancel.is_cancelled() || !has_potential_ui_slot_extensions(&ext_host, &enabled_ids) {
        return Vec::new();
    }

    let discover_host = Arc::clone(&ext_host);
    let slot_for_discover = slot.clone();
    let targets = match tokio::task::spawn_blocking(move || {
        discover_ui_slot_extensions(&discover_host, &enabled_ids, slot_for_discover)
    })
    .await
    {
        Ok(list) => list,
        Err(err) => {
            tracing::warn!(
                slot = %slot.as_str(),
                "UI slot extension discovery task failed: {err}"
            );
            return Vec::new();
        }
    };

    if targets.is_empty() || cancel.is_cancelled() {
        return Vec::new();
    }

    let mut set = tokio::task::JoinSet::new();
    for (idx, target) in targets.into_iter().enumerate() {
        let host = Arc::clone(&ext_host);
        let payload_clone = payload.clone();
        let cancel_clone = cancel.clone();
        let slot_clone = slot.clone();
        set.spawn(async move {
            let section =
                invoke_single_slot(&host, &target, &slot_clone, payload_clone, cancel_clone).await;
            (idx, section)
        });
    }

    let mut indexed: Vec<(usize, RenderedSlotSection)> = Vec::new();
    while let Some(res) = set.join_next().await {
        match res {
            Ok((idx, Some(section))) => indexed.push((idx, section)),
            Ok((_, None)) => {}
            Err(err) => tracing::warn!(
                slot = %slot.as_str(),
                "UI slot task panicked or aborted: {err}"
            ),
        }
    }
    indexed.sort_by_key(|(idx, _)| *idx);
    indexed.into_iter().map(|(_, s)| s).collect()
}

/// Resolve all enabled, consent-verified `game_page_section` extension slots
/// concurrently off the UI thread.
pub async fn fetch_game_page_sections(
    ext_host: Arc<ExtHostManager>,
    enabled_ids: Vec<String>,
    payload: GamePageSlotPayload,
    cancel: CancellationToken,
) -> Vec<RenderedSlotSection> {
    let payload_val = match serde_json::to_value(&payload) {
        Ok(v) => v,
        Err(err) => {
            tracing::warn!("failed to serialize game_page_section payload: {err}");
            return Vec::new();
        }
    };
    load_slots_for_kind(
        ext_host,
        enabled_ids,
        UiSlotKind::GamePageSection,
        payload_val,
        cancel,
    )
    .await
}

/// Resolve all enabled, consent-verified `game_card_badge` extension slots for
/// a library game concurrently off the UI thread.
pub async fn load_badge_slots(
    ext_host: Arc<ExtHostManager>,
    enabled_ids: Vec<String>,
    runner: &str,
    app_name: &str,
    title: &str,
    cancel: CancellationToken,
) -> Vec<RenderedSlotSection> {
    let payload = serde_json::json!({
        "slot": UiSlotKind::GameCardBadge,
        "runner": runner,
        "app_name": app_name,
        "title": title,
        "os": current_os_name(),
    });
    load_slots_for_kind(
        ext_host,
        enabled_ids,
        UiSlotKind::GameCardBadge,
        payload,
        cancel,
    )
    .await
}

/// Resolve all enabled, consent-verified `sidebar_page` extension slots
/// concurrently off the UI thread.
pub async fn load_sidebar_page_slots(
    ext_host: Arc<ExtHostManager>,
    enabled_ids: Vec<String>,
    cancel: CancellationToken,
) -> Vec<RenderedSlotSection> {
    let payload = serde_json::json!({
        "slot": UiSlotKind::SidebarPage,
        "os": current_os_name(),
    });
    load_slots_for_kind(
        ext_host,
        enabled_ids,
        UiSlotKind::SidebarPage,
        payload,
        cancel,
    )
    .await
}

/// Resolve all enabled, consent-verified `bigpicture_shelf` extension slots
/// concurrently off the UI thread.
pub async fn load_bigpicture_shelf_slots(
    ext_host: Arc<ExtHostManager>,
    enabled_ids: Vec<String>,
    cancel: CancellationToken,
) -> Vec<RenderedSlotSection> {
    let payload = serde_json::json!({
        "slot": UiSlotKind::BigpictureShelf,
        "os": current_os_name(),
    });
    load_slots_for_kind(
        ext_host,
        enabled_ids,
        UiSlotKind::BigpictureShelf,
        payload,
        cancel,
    )
    .await
}

fn sanitize_single_line_title(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .chars()
        .filter_map(|c| match c {
            '\n' | '\r' | '\t' => Some(' '),
            c if c.is_control() => None,
            c => Some(c),
        })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(trimmed.chars().take(MAX_TEXT_CHARS).collect())
}

async fn invoke_single_slot(
    ext_host: &ExtHostManager,
    target: &DiscoveredSlotExtension,
    slot: &UiSlotKind,
    payload: Value,
    cancel: CancellationToken,
) -> Option<RenderedSlotSection> {
    let slot_name = slot.as_str();
    let key = WorkerKey::default_slot(&target.ext_id);
    let raw = match ext_host
        .invoke_hook_for_slot(
            &key,
            "ui.slot",
            payload,
            Some(slot_name.as_ref()),
            Some(GAME_PAGE_SLOT_TIMEOUT_MS),
            cancel,
        )
        .await
    {
        Ok(val) => val,
        Err(err) => {
            if crate::ext_host::HostFailure::is_in(&err) {
                return None;
            }
            if CallCancelledError::is_in(&err) {
                tracing::debug!(
                    ext_id = target.ext_id,
                    slot = %slot_name,
                    "cancelled ui.slot invocation"
                );
            } else {
                tracing::warn!(
                    ext_id = target.ext_id,
                    slot = %slot_name,
                    "ui.slot invocation failed: {err:#}"
                );
            }
            return None;
        }
    };

    if raw.is_null() {
        return None;
    }

    let (title_override, node_value) = match raw {
        Value::Object(mut map) if map.contains_key("root") => {
            let title = map
                .remove("title")
                .and_then(|v| v.as_str().and_then(sanitize_single_line_title));
            let root = map.remove("root")?;
            (title, root)
        }
        other => (None, other),
    };

    let node: UiSlotNode = match serde_json::from_value(node_value) {
        Ok(n) => n,
        Err(err) => {
            tracing::warn!(
                ext_id = target.ext_id,
                slot = %slot_name,
                "invalid ui.slot JSON node: {err}"
            );
            return None;
        }
    };
    let allowed_hosts = ext_host
        .registered_manifest(&key)
        .map(|m| m.permissions.hosts)
        .unwrap_or_default();
    if let Err(err) = validate_slot_tree_with_hosts(slot, &node, &allowed_hosts) {
        tracing::warn!(
            ext_id = target.ext_id,
            slot = %slot_name,
            "rejected unsafe ui.slot tree: {err:#}"
        );
        return None;
    }

    Some(RenderedSlotSection {
        ext_id: target.ext_id.clone(),
        ext_name: title_override.unwrap_or_else(|| target.ext_name.clone()),
        node,
    })
}

/// Dispatch an interactive `ui.action` click to `ext_id` for `slot` with
/// bounded timeout and strict outcome validation.
pub async fn invoke_slot_action(
    ext_host: Arc<ExtHostManager>,
    ext_id: String,
    slot: UiSlotKind,
    params: Value,
    cancel: CancellationToken,
) -> Result<UiActionOutcome> {
    if cancel.is_cancelled() {
        return Err(CallCancelledError.into());
    }
    if ext_host.is_suppressed() {
        bail!("extensions are suppressed in safe mode");
    }
    let slot_name = slot.as_str();
    if !slot.is_interactive()
        || params.get("slot").and_then(Value::as_str) != Some(slot_name.as_ref())
    {
        bail!("ui.action requires its original interactive slot");
    }
    let id = params
        .get("action_id")
        .and_then(Value::as_str)
        .context("missing ui.action action_id")?;
    crate::ui_slot::validate_action_id(id)?;
    let key = WorkerKey::default_slot(&ext_id);
    if !ext_host.can_handle_action(&key, slot_name.as_ref()) {
        bail!("extension cannot handle actions in this slot");
    }
    let revision = ext_host.extension_revision();
    let raw = match ext_host
        .invoke_hook_with_gesture(
            &key,
            "ui.action",
            params,
            Some(slot_name.as_ref()),
            Some(UI_ACTION_TIMEOUT_MS),
            cancel,
        )
        .await
    {
        Ok(val) => val,
        Err(err) => {
            if !CallCancelledError::is_in(&err) {
                tracing::warn!(ext_id, slot = %slot_name, "ui.action failed: {err:#}");
            }
            return Err(err);
        }
    };
    if revision != ext_host.extension_revision()
        || !ext_host.can_handle_action(&key, slot_name.as_ref())
    {
        return Err(CallCancelledError.into());
    }
    if raw.is_null() {
        return Ok(UiActionOutcome::default());
    }
    let outcome: UiActionOutcome =
        serde_json::from_value(raw).context("parse ui.action outcome")?;
    let allowed_hosts = ext_host
        .registered_manifest(&key)
        .map(|m| m.permissions.hosts)
        .unwrap_or_default();
    validate_action_outcome_with_hosts(&slot, &outcome, &allowed_hosts)?;
    Ok(outcome)
}

/// Dispatch an interactive `ui.action` click to `ext_id` with bounded timeout
/// and strict outcome validation.
pub async fn invoke_game_page_action(
    ext_host: Arc<ExtHostManager>,
    ext_id: String,
    payload: UiActionPayload,
    cancel: CancellationToken,
) -> Result<UiActionOutcome> {
    let slot = payload.slot.clone();
    let params = serde_json::to_value(&payload).context("serialize ui.action payload")?;
    invoke_slot_action(ext_host, ext_id, slot, params, cancel).await
}

/// Dispatch a mediated `HostCapabilities` op on behalf of an extension's
/// declarative `SurfaceEffect` using the exact same reverse-RPC gate.
pub async fn invoke_host_op(
    ext_host: &ExtHostManager,
    ext_id: &str,
    method: &str,
    params: Value,
) -> Result<Value> {
    let key = WorkerKey::default_slot(ext_id);
    let manifest = ext_host
        .registered_manifest(&key)
        .context("extension not registered")?;
    let caps = ext_host
        .host_capabilities()
        .context("host capabilities unavailable")?;
    let handler = caps.as_reverse_rpc_handler();
    let ctx = crate::ext_host::ReverseRpcContext { key, manifest };
    let req = irori_helper_ipc::content_length_rpc::RpcRequest::new(0, method, params);
    handler(ctx, req)
        .await
        .map_err(|e| anyhow::anyhow!("{}: {}", e.code, e.message))
}

#[cfg(test)]
#[path = "ui_slot_runner_tests.rs"]
mod tests;
