//! Off-thread catalog fetch/verification helpers and process-local trial
//! runtime shared by `trial_bar` and `catalog`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result, bail};
use gpui_kit::{App, Global, WeakEntity, Window};
use irori_core::settings::{PackSlotsPrefs, UiPrefs};
use irori_extensions::{ConsentStore, list_installed_extensions};
use irori_packs::composition::IconOverlayStore;
use irori_packs::{
    AddonKind, AddonsTrustStore, CATALOG_BASE_URL, CatalogError, DiscoveredAssets,
    InstalledAddonRef, MAX_CATALOG_ENVELOPE_BYTES, MAX_METRICS_BYTES, MetricsSnapshot,
    PACK_MANIFEST_VERSION_V2, PackAssets, PackManifest, PackTarget, PacksService, RootPayload,
    ThemeSeed, TrialRollbackSnapshot, VerifiedCatalog, parse_metrics_bytes,
};
use irori_ui::hooks::PackApplyCallbacks;
use irori_ui::pack_theme::{
    LoadedDesktopPack, PreparedPack, set_prepared_pack, stage_prepared_pack,
};
use irori_ui::surface::clear_backdrop_cache_in;

use super::TrialBarView;
use crate::state::catalog_state::TrialBarState;

/// Remote endpoints and optional bootstrap trust root for refreshing the signed catalog.
#[derive(Debug, Clone)]
pub struct CatalogSourceConfig {
    pub base_url: String,
    pub bootstrap_root: Option<RootPayload>,
}

impl Default for CatalogSourceConfig {
    fn default() -> Self {
        Self {
            base_url: CATALOG_BASE_URL.to_owned(),
            bootstrap_root: None,
        }
    }
}

pub(crate) enum CatalogRefreshOutcome {
    Verified(
        Arc<VerifiedCatalog>,
        Option<MetricsSnapshot>,
        Vec<InstalledAddonRef>,
    ),
    CatalogError(CatalogError),
    FetchError(String),
}

/// Both sets are prepared on the worker. Nothing changes on disk until Keep.
#[derive(Clone)]
pub(super) struct TrialIconChoice {
    pub(super) pin: String,
    pub(super) source: Option<String>,
    pub(super) icons: IconOverlayStore,
    pub(super) use_trial: bool,
}

impl TrialIconChoice {
    pub(super) fn prepare(
        session: &irori_packs::TrialSession,
        packs: &PacksService,
        lang: &str,
        pinned: Option<&IconOverlayStore>,
    ) -> Option<Self> {
        use irori_packs::composition::PackSlotKind;
        let pin = PackSlotKind::Icon.explicit(&session.rollback.pack_slots)?;
        if pin == session.pack_id || session.discovered.icons.is_empty() {
            return None;
        }
        let icons = irori_ui::pack_theme::load_pack_icons(&session.trial_dir, &session.discovered);
        if icons.is_empty() {
            return None;
        }
        let source = pinned.filter(|p| !p.is_empty()).and_then(|_| {
            packs
                .inventory()
                .get(pin)
                .map(|entry| entry.manifest.localized_name(lang).to_owned())
        });
        Some(Self {
            pin: pin.to_owned(),
            source,
            icons,
            use_trial: false,
        })
    }

    pub(super) fn commit_icons(&self, prefs: &mut PackSlotsPrefs) {
        use irori_packs::composition::PackSlotKind;
        // A newer edit from a second window takes priority.
        if self.use_trial && PackSlotKind::Icon.explicit(prefs) == Some(self.pin.as_str()) {
            prefs.icon_pack = None;
        }
    }
}

/// Retain the exact signed snapshot even if another catalog refreshes.
#[derive(Clone)]
pub(super) struct TrialApproval {
    pub(super) catalog: Arc<VerifiedCatalog>,
    pub(super) root: Option<RootPayload>,
    pub(super) entry: irori_packs::CatalogPackEntry,
}

impl TrialApproval {
    pub(super) fn check(&self, state_dir: &Path) -> Result<AddonsTrustStore> {
        let trust = open_trust_store(state_dir, self.root.clone())?;
        trust.authorize_entry(&self.catalog, &self.entry, now_unix_secs())?;
        Ok(trust)
    }
}

impl CachedTrialPacks {
    pub(super) fn selected_icons(&self) -> Option<IconOverlayStore> {
        if let Some(choice) = &self.icon_choice
            && choice.use_trial
        {
            return Some(choice.icons.clone());
        }
        self.trial_icons.clone()
    }
}

#[derive(Default)]
pub(super) struct CachedTrialPacks {
    pub(super) trial: Option<PreparedPack>,
    pub(super) original: Option<PreparedPack>,
    pub(super) approval: Option<TrialApproval>,
    pub(super) icon_choice: Option<TrialIconChoice>,
    pub(super) trial_icons: Option<IconOverlayStore>,
    pub(super) original_icons: Option<IconOverlayStore>,
    pub(super) rollback: Option<TrialRollbackSnapshot>,
}

/// Process-local GPUI global coordinating Stage 0 Quick Peek and Stage 1
/// `TrialSession` state across the catalog, preview modal, and shell `TrialBar`.
pub(crate) struct TrialRuntime {
    pub(crate) packs: PacksService,
    pub(crate) state: TrialBarState,
    pub(crate) verified_catalog: Option<Arc<VerifiedCatalog>>,
    pub(crate) trust_root: Option<RootPayload>,
    pub(super) cached: CachedTrialPacks,
    pub(super) owner: Option<gpui_kit::Subscription>,
    pub(super) active_view: Option<WeakEntity<TrialBarView>>,
}

impl Global for TrialRuntime {}

impl TrialRuntime {
    fn new(packs: PacksService) -> Self {
        Self {
            packs,
            state: TrialBarState::default(),
            verified_catalog: None,
            trust_root: None,
            cached: CachedTrialPacks::default(),
            owner: None,
            active_view: None,
        }
    }
}

pub(crate) fn ensure_runtime(cx: &mut App) -> &mut TrialRuntime {
    if !cx.has_global::<TrialRuntime>() {
        let packs = try_backend_handle(cx)
            .map(|backend| backend.packs.clone())
            .unwrap_or_else(|| PacksService::for_paths(irori_core::Paths::get()));
        cx.set_global(TrialRuntime::new(packs));
    }
    cx.global_mut::<TrialRuntime>()
}

pub(crate) fn cached_verified_catalog(cx: &App) -> Option<Arc<VerifiedCatalog>> {
    cx.try_global::<TrialRuntime>()
        .and_then(|rt| rt.verified_catalog.clone())
}

pub(crate) fn set_cached_verified_catalog(
    catalog: Arc<VerifiedCatalog>,
    trust_root: Option<RootPayload>,
    cx: &mut App,
) {
    let rt = ensure_runtime(cx);
    rt.verified_catalog = Some(catalog);
    if trust_root.is_some() {
        rt.trust_root = trust_root;
    }
}

/// Drop cached community catalog metadata when no Quick Peek or TrialSession
/// is active or in flight (safe to call on route leave and tray hide).
pub(crate) fn clear_idle_catalog_cache(cx: &mut App) {
    if !cx.has_global::<TrialRuntime>() {
        return;
    }
    let rt = cx.global_mut::<TrialRuntime>();
    if rt.state.mode == crate::state::catalog_state::TrialBarMode::None && !rt.state.is_busy() {
        rt.verified_catalog = None;
        rt.trust_root = None;
    }
}

pub(crate) fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
        .unwrap_or(0)
}

/// Bounded HTTPS GET executed strictly off the GPUI UI thread via `irori_ui::run`.
pub(crate) async fn fetch_bounded_bytes(
    url: &str,
    max_bytes: usize,
    use_download_client: bool,
) -> Result<Vec<u8>> {
    if !url.starts_with("https://") {
        bail!("catalog URL must use https://");
    }
    let client = if use_download_client {
        irori_core::http::download_client()
    } else {
        irori_core::http::client()
    };
    let mut resp = client
        .get(url)
        .send()
        .await
        .with_context(|| format!("fetch {url}"))?
        .error_for_status()
        .with_context(|| format!("HTTP error fetching {url}"))?;
    if resp.content_length().is_some_and(|n| n > max_bytes as u64) {
        bail!("response exceeded {max_bytes} byte limit");
    }
    if resp.url().scheme() != "https" {
        bail!("catalog response must use HTTPS");
    }
    let mut body = Vec::new();
    while let Some(chunk) = resp.chunk().await.context("read catalog response")? {
        append_chunk(&mut body, &chunk, max_bytes)?;
    }
    Ok(body)
}

fn append_chunk(body: &mut Vec<u8>, chunk: &[u8], limit: usize) -> Result<()> {
    if chunk.len() > limit.saturating_sub(body.len()) {
        bail!("response exceeded {limit} byte limit");
    }
    body.extend_from_slice(chunk);
    Ok(())
}

#[cfg(test)]
#[test]
fn chunked_response_stops_before_exceeding_the_budget() {
    let mut body = vec![];
    append_chunk(&mut body, b"ab", 3).unwrap();
    append_chunk(&mut body, b"c", 3).unwrap();
    assert!(append_chunk(&mut body, b"more", 3).is_err());
    assert_eq!(body, b"abc");
}

/// Fetch and verify `catalog.json` + optional unsigned `metrics.json` off-thread.
pub(crate) async fn fetch_and_verify_catalog(
    base_url: &str,
    state_dir: &Path,
    bootstrap_root: Option<RootPayload>,
    packs: &PacksService,
    consent: Option<Arc<ConsentStore>>,
) -> CatalogRefreshOutcome {
    // An unprovisioned installation can immediately use local imports.
    // Never obtain initial signing authority from the network.
    if let Err(err) = open_trust_store(state_dir, bootstrap_root.clone()) {
        return CatalogRefreshOutcome::CatalogError(err);
    }
    let url = format!("{base_url}/v1/catalog.json");
    let bytes = match fetch_bounded_bytes(&url, MAX_CATALOG_ENVELOPE_BYTES, false).await {
        Ok(b) => b,
        Err(e) => return CatalogRefreshOutcome::FetchError(format!("{e:#}")),
    };
    let mut trust = match open_trust_store(state_dir, bootstrap_root.clone()) {
        Ok(s) => s,
        Err(e) => return CatalogRefreshOutcome::CatalogError(e),
    };
    let mut result = trust.verify_and_record_catalog_bytes(&bytes, now_unix_secs());
    if matches!(
        result,
        Err(CatalogError::UnknownKeyId(_) | CatalogError::KeyNotActive { .. })
    ) {
        // Retry once, only after a threshold-signed rotation from the
        // currently trusted keys. Reload the watermark after the await.
        let url = format!("{base_url}/v1/root.json");
        let rotation =
            match fetch_bounded_bytes(&url, irori_packs::MAX_ROOT_ENVELOPE_BYTES, false).await {
                Ok(bytes) => bytes,
                Err(e) => return CatalogRefreshOutcome::FetchError(format!("{e:#}")),
            };
        result = open_trust_store(state_dir, bootstrap_root).and_then(|mut latest| {
            let now = now_unix_secs();
            latest.apply_root_rotation_bytes(&rotation, now)?;
            latest.verify_and_record_catalog_bytes(&bytes, now)
        });
    }
    let verified = match result {
        Ok(v) => Arc::new(v),
        Err(e) => return CatalogRefreshOutcome::CatalogError(e),
    };
    let m_url = format!("{base_url}/v1/metrics.json");
    let metrics = fetch_bounded_bytes(&m_url, MAX_METRICS_BYTES, false)
        .await
        .ok()
        .and_then(|b| parse_metrics_bytes(&b).ok());
    let mut installed: Vec<InstalledAddonRef> = packs
        .inventory()
        .entries()
        .iter()
        .map(|p| InstalledAddonRef {
            id: p.manifest.id.clone(),
            version: p.manifest.version.clone(),
            kind: AddonKind::Pack,
        })
        .collect();
    if let Some(consent_store) = consent {
        for ext in list_installed_extensions(&consent_store, &[], &[], false) {
            installed.push(InstalledAddonRef {
                id: ext.manifest.id,
                version: ext.manifest.version,
                kind: AddonKind::Extension,
            });
        }
    }
    CatalogRefreshOutcome::Verified(verified, metrics, installed)
}

/// Build an in-memory [`LoadedDesktopPack`] for 1-frame Stage 0 Quick Peek.
pub(super) fn synthetic_seed_pack(
    pack_id: &str,
    pack_name: &str,
    version: &str,
    seed: ThemeSeed,
) -> LoadedDesktopPack {
    let manifest = PackManifest {
        schema: None,
        manifest_version: PACK_MANIFEST_VERSION_V2,
        id: pack_id.to_owned(),
        name: pack_name.to_owned(),
        description: String::new(),
        version: version.to_owned(),
        author: String::new(),
        license: String::new(),
        targets: vec![PackTarget::Desktop, PackTarget::Bigpicture],
        seed: Some(seed),
        controls: None,
        desktop: None,
        bigpicture: None,
        assets: PackAssets::default(),
        l10n: BTreeMap::new(),
        extra: BTreeMap::new(),
    };
    LoadedDesktopPack {
        dir: PathBuf::new(),
        manifest,
        discovered: DiscoveredAssets::default(),
        is_dev: true,
    }
}

pub(super) fn begin_teardown_phase(
    pack_apply: &PackApplyCallbacks,
    window: &mut Window,
    cx: &mut App,
) {
    set_prepared_pack(None, cx);
    clear_backdrop_cache_in(window, cx);
    pack_apply.swap_icons(None, cx);
    pack_apply.invalidate_sounds();
    sync_runtime_and_notify(cx);
}

/// Open or bootstrap `<state>/addons_trust.json` without direct `std::fs` calls.
pub(crate) fn open_trust_store(
    state_dir: &Path,
    bootstrap_root: Option<RootPayload>,
) -> std::result::Result<AddonsTrustStore, CatalogError> {
    if let Some(root) = bootstrap_root {
        return AddonsTrustStore::from_state_dir(state_dir, root);
    }
    AddonsTrustStore::from_release(state_dir)
}

pub(super) fn sync_runtime_and_notify(cx: &mut App) {
    crate::slot_host::refresh_potential_slots(cx);
    let (state, weak) = {
        let rt = ensure_runtime(cx);
        (rt.state.clone(), rt.active_view.clone())
    };
    if let Some(view) = weak.and_then(|w| w.upgrade()) {
        view.update(cx, |this, cx| {
            this.sync_from_state(&state);
            cx.notify();
        });
    }
    cx.refresh_windows();
}

pub(super) fn apply_pack_and_theme(
    pack: Option<PreparedPack>,
    icons: Option<IconOverlayStore>,
    prefs: &UiPrefs,
    pack_apply: &PackApplyCallbacks,
    window: &mut Window,
    cx: &mut App,
) {
    stage_prepared_pack(pack, cx);
    pack_apply.swap_icons(icons, cx);
    pack_apply.invalidate_sounds();
    irori_ui::theme::apply(prefs, Some(window), cx);
    sync_runtime_and_notify(cx);
}

pub(super) fn try_backend_handle(cx: &App) -> Option<irori_services::Backend> {
    cx.has_global::<irori_ui::state::AppState>()
        .then(|| irori_ui::backend(cx))
}

pub(super) fn current_ui_prefs(cx: &App) -> UiPrefs {
    try_backend_handle(cx)
        .map(|b| b.settings.app().ui.clone())
        .unwrap_or_default()
}

/// The application can stay alive in the tray after the owning window closes.
/// A pending action performs the same cleanup when update_window fails.
pub(super) fn bind_preview_window(window: &Window, callbacks: PackApplyCallbacks, cx: &mut App) {
    let id = window.window_handle().window_id();
    let listener = cx.on_window_closed(move |cx, closed| {
        if id == closed && !ensure_runtime(cx).state.is_busy() {
            abandon_preview(callbacks.clone(), cx);
        }
    });
    ensure_runtime(cx).owner = Some(listener);
}

pub(super) fn abandon_preview(callbacks: PackApplyCallbacks, cx: &mut App) {
    let rt = ensure_runtime(cx);
    rt.owner = None;
    rt.cached = CachedTrialPacks::default();
    rt.state = TrialBarState::default();
    let packs = rt.packs.clone();
    let Some(backend) = try_backend_handle(cx) else {
        return;
    };
    // Keep the service exclusively owned until deletion has completed. A new
    // window must never race a discard against its own freshly started trial.
    ensure_runtime(cx).state.action = crate::state::catalog_state::TrialBarAction::Discarding;
    let slots = backend.settings.app().ui.pack_slots.clone();
    let selected = slots.clone();
    let bg = callbacks.clone();
    let task = irori_ui::run(cx, async move {
        if let Err(e) = packs.discard_trial(None) {
            tracing::warn!("discarding closed preview failed: {e:#}");
        } else {
            bg.clear_trial();
        }
        Ok(irori_ui::pack_theme::load_desktop_assets(
            &irori_packs::composition::PackComposition::saved(&packs, &selected),
        ))
    });
    cx.spawn(async move |cx| {
        let result = task.await;
        cx.update(|cx| {
            ensure_runtime(cx).state.finish_discarded();
            if backend.settings.app().ui.pack_slots == slots {
                match result {
                    Ok((desktop, icons)) => {
                        callbacks.swap_icons(icons, cx);
                        callbacks.invalidate_sounds();
                        set_prepared_pack(desktop, cx);
                    }
                    Err(e) => tracing::warn!("restoring saved packs after close failed: {e:#}"),
                }
            }
            sync_runtime_and_notify(cx);
        });
    })
    .detach();
}
