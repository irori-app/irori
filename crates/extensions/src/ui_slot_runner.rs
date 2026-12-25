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
use irori_core::process::CancellationToken;
use serde_json::Value;

use crate::ext_host::{
    CallCancelledError, DEFAULT_SLOT_ID, ExtHostManager, ExtensionManifest, WorkerKey,
};
use crate::ui_slot::{
    GamePageSlotPayload, UiActionOutcome, UiActionPayload, UiSlotKind, UiSlotNode,
    validate_action_outcome, validate_slot_tree,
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

fn manifest_declares_slot(manifest: &ExtensionManifest, slot: UiSlotKind) -> bool {
    manifest
        .permissions
        .ui_slots
        .iter()
        .any(|s| s == slot.as_str())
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
        let key = WorkerKey::default_slot(&ext_id);
        if let Some(manifest) = ext_host.registered_manifest(&key) {
            if manifest_declares_slot(&manifest, slot) {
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
            .any(|s| s == slot.as_str())
        {
            continue;
        }
        match store.verify_installed_before_spawn(&ext_id) {
            Ok((manifest, bundle, _grant)) => {
                if manifest_declares_slot(&manifest, slot) {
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

/// Resolve all enabled, consent-verified `game_page_section` extension slots
/// concurrently off the UI thread.
pub async fn fetch_game_page_sections(
    ext_host: Arc<ExtHostManager>,
    enabled_ids: Vec<String>,
    payload: GamePageSlotPayload,
    cancel: CancellationToken,
) -> Vec<RenderedSlotSection> {
    if cancel.is_cancelled() || !has_potential_ui_slot_extensions(&ext_host, &enabled_ids) {
        return Vec::new();
    }

    let discover_host = Arc::clone(&ext_host);
    let targets = match tokio::task::spawn_blocking(move || {
        discover_ui_slot_extensions(&discover_host, &enabled_ids, UiSlotKind::GamePageSection)
    })
    .await
    {
        Ok(list) => list,
        Err(err) => {
            tracing::warn!("UI slot extension discovery task failed: {err}");
            return Vec::new();
        }
    };

    if targets.is_empty() || cancel.is_cancelled() {
        return Vec::new();
    }

    let payload_val = match serde_json::to_value(&payload) {
        Ok(v) => v,
        Err(err) => {
            tracing::warn!("failed to serialize game_page_section payload: {err}");
            return Vec::new();
        }
    };

    let mut set = tokio::task::JoinSet::new();
    for (idx, target) in targets.into_iter().enumerate() {
        let host = Arc::clone(&ext_host);
        let payload_clone = payload_val.clone();
        let cancel_clone = cancel.clone();
        set.spawn(async move {
            let section = invoke_single_section(&host, &target, payload_clone, cancel_clone).await;
            (idx, section)
        });
    }

    let mut indexed: Vec<(usize, RenderedSlotSection)> = Vec::new();
    while let Some(res) = set.join_next().await {
        match res {
            Ok((idx, Some(section))) => indexed.push((idx, section)),
            Ok((_, None)) => {}
            Err(err) => tracing::warn!("game_page_section task panicked or aborted: {err}"),
        }
    }
    indexed.sort_by_key(|(idx, _)| *idx);
    indexed.into_iter().map(|(_, s)| s).collect()
}

async fn invoke_single_section(
    ext_host: &ExtHostManager,
    target: &DiscoveredSlotExtension,
    payload: Value,
    cancel: CancellationToken,
) -> Option<RenderedSlotSection> {
    let key = WorkerKey::default_slot(&target.ext_id);
    let raw = match ext_host
        .invoke_hook_for_slot(
            &key,
            "ui.slot",
            payload,
            Some(UiSlotKind::GamePageSection.as_str()),
            Some(GAME_PAGE_SLOT_TIMEOUT_MS),
            cancel,
        )
        .await
    {
        Ok(val) => val,
        Err(err) => {
            if CallCancelledError::is_in(&err) {
                tracing::debug!(
                    ext_id = target.ext_id,
                    "cancelled game_page_section ui.slot invocation"
                );
            } else {
                tracing::warn!(
                    ext_id = target.ext_id,
                    "game_page_section ui.slot failed: {err:#}"
                );
            }
            return None;
        }
    };

    if raw.is_null() {
        return None;
    }

    let node: UiSlotNode = match serde_json::from_value(raw) {
        Ok(n) => n,
        Err(err) => {
            tracing::warn!(
                ext_id = target.ext_id,
                "invalid game_page_section JSON node: {err}"
            );
            return None;
        }
    };
    if let Err(err) = validate_slot_tree(UiSlotKind::GamePageSection, &node) {
        tracing::warn!(
            ext_id = target.ext_id,
            "rejected unsafe game_page_section tree: {err:#}"
        );
        return None;
    }

    Some(RenderedSlotSection {
        ext_id: target.ext_id.clone(),
        ext_name: target.ext_name.clone(),
        node,
    })
}

/// Dispatch an interactive `ui.action` click to `ext_id` with bounded timeout
/// and strict outcome validation.
pub async fn invoke_game_page_action(
    ext_host: Arc<ExtHostManager>,
    ext_id: String,
    payload: UiActionPayload,
    cancel: CancellationToken,
) -> Result<UiActionOutcome> {
    if cancel.is_cancelled() {
        return Err(CallCancelledError.into());
    }
    if ext_host.is_suppressed() {
        bail!("extensions are suppressed in safe mode");
    }
    let key = WorkerKey::default_slot(&ext_id);
    let params = serde_json::to_value(&payload).context("serialize ui.action payload")?;
    let raw = match ext_host
        .invoke_hook_for_slot(
            &key,
            "ui.action",
            params,
            Some(payload.slot.as_str()),
            Some(UI_ACTION_TIMEOUT_MS),
            cancel,
        )
        .await
    {
        Ok(val) => val,
        Err(err) => {
            if !CallCancelledError::is_in(&err) {
                tracing::warn!(ext_id, "game_page_section ui.action failed: {err:#}");
            }
            return Err(err);
        }
    };
    if raw.is_null() {
        return Ok(UiActionOutcome::default());
    }
    let outcome: UiActionOutcome =
        serde_json::from_value(raw).context("parse ui.action outcome")?;
    validate_action_outcome(payload.slot, &outcome)?;
    Ok(outcome)
}

#[cfg(test)]
#[path = "ui_slot_runner_tests.rs"]
mod tests;
