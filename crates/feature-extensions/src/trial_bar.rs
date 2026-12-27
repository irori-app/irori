//! Persistent floating `TrialBar` shown in the shell while a Quick Peek or
//! `TrialSession` is active (zero-I/O A/B compare, Keep, Discard).

#[path = "trial_bar_runtime.rs"]
mod runtime;

use std::sync::Arc;

use anyhow::{Result, bail};
use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyView, App, AppContext as _, Context, Empty, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Window, div, rems,
};
use irori_packs::{
    CatalogPackEntry, DiscoveredAssets, MAX_PACK_UNPACKED_BYTES, PreviewMode, RootPayload,
    TrialCompareView, TrialRollbackSnapshot, VerifiedCatalog,
};
use irori_ui::components::{CapsuleBtn, CapsuleBtnExt as _, Pill, PillTone, row_between, title_sm};
use irori_ui::hooks::PackApplyCallbacks;
use irori_ui::i18n::{LanguageStamp, t, t_args};
use irori_ui::pack_theme::{LoadedDesktopPack, set_active_pack};
use irori_ui::surface::{glass_panel, hairline_vertical, icon_halo};
use irori_ui::toast::{notify_error, notify_info, notify_success};

use crate::state::catalog_state::{TrialBarMode, TrialBarSnapshot, TrialBarState};
pub use runtime::CatalogSourceConfig;
use runtime::{
    CachedTrialPacks, TrialRuntime, apply_pack_and_theme, begin_teardown_phase, current_ui_prefs,
    fetch_bounded_bytes, install_teardown_hooks, load_rollback_packs, loaded_pack_from_trial,
    now_unix_secs, open_trust_store, sync_runtime_and_notify, synthetic_seed_pack,
    try_backend_handle,
};
pub(crate) use runtime::{
    CatalogRefreshOutcome, cached_verified_catalog, ensure_runtime, fetch_and_verify_catalog,
    set_cached_verified_catalog,
};

/// Return a snapshot of the active shell `TrialBar` state (for `Ctrl+K` and views).
pub fn current_trial_state(cx: &App) -> TrialBarState {
    cx.try_global::<TrialRuntime>()
        .map(|rt| rt.state.clone())
        .unwrap_or_default()
}

/// Drop cached community catalog metadata when no Quick Peek or `TrialSession`
/// is active or in flight.
pub fn clear_idle_catalog_cache(cx: &mut App) {
    runtime::clear_idle_catalog_cache(cx);
}

fn fail_runtime_action(title: SharedString, err: &anyhow::Error, w: &mut Window, cx: &mut App) {
    ensure_runtime(cx).state.fail_action(format!("{err:#}"));
    sync_runtime_and_notify(cx);
    notify_error(title, err, w, cx);
}

/// Stage 0 Quick Peek: apply the 4-color `ThemeSeed` from a verified catalog
/// entry in 1 frame without downloading `.zip`, rejecting critically revoked entries.
pub(crate) fn trigger_quick_peek(
    catalog: &VerifiedCatalog,
    pack_id: &str,
    pack_apply: &PackApplyCallbacks,
    window: &mut Window,
    cx: &mut App,
) -> Result<TrialBarState> {
    let ui_prefs = current_ui_prefs(cx);
    let snap = TrialRollbackSnapshot::from_ui_prefs(&ui_prefs);
    let packs = ensure_runtime(cx).packs.clone();
    install_teardown_hooks(&packs, pack_apply);
    let peek = packs.start_quick_peek(catalog, pack_id, snap)?;
    let loaded = synthetic_seed_pack(&peek.pack_id, &peek.pack_name, &peek.version, peek.seed);
    let mut next = TrialBarState::default();
    next.enter_seed_peek(peek.pack_id, peek.pack_name, peek.version);
    let rt = ensure_runtime(cx);
    rt.cached.rollback = Some(peek.rollback);
    rt.cached.trial = Some(loaded.clone());
    rt.cached.trial_icons = None;
    rt.state = next.clone();
    set_active_pack(Some(loaded), cx);
    irori_ui::theme::apply(&ui_prefs, Some(window), cx);
    sync_runtime_and_notify(cx);
    Ok(next)
}

/// Stage 1 `TrialSession`: download `.zip` off-thread via `irori_ui::run`,
/// verify Ed25519 + SHA-256 + revocation, arm `BootGuard::arm_trial`, and apply.
pub(crate) fn trigger_start_trial(
    catalog: Arc<VerifiedCatalog>,
    entry: CatalogPackEntry,
    trust_root: Option<RootPayload>,
    pack_apply: PackApplyCallbacks,
    window: &mut Window,
    cx: &mut App,
) {
    let snap = TrialRollbackSnapshot::from_ui_prefs(&current_ui_prefs(cx));
    let packs = ensure_runtime(cx).packs.clone();
    let effective_root = trust_root.or_else(|| ensure_runtime(cx).trust_root.clone());
    install_teardown_hooks(&packs, &pack_apply);
    ensure_runtime(cx).state.begin_starting_trial(
        entry.id.clone(),
        entry.name.clone(),
        entry.version.clone(),
    );
    sync_runtime_and_notify(cx);

    let (state_dir, packs_root, apply_bg) = (
        irori_core::Paths::get().state_dir(),
        packs.packs_root().to_path_buf(),
        pack_apply.clone(),
    );
    let task = irori_ui::run(cx, async move {
        let max_len = usize::try_from(MAX_PACK_UNPACKED_BYTES).unwrap_or(usize::MAX);
        let bytes = fetch_bounded_bytes(&entry.download_url, max_len, true).await?;
        let trust =
            open_trust_store(&state_dir, effective_root).map_err(|e| anyhow::anyhow!("{e}"))?;
        let session = packs.start_trial(&trust, &catalog, &entry, &bytes, now_unix_secs(), snap)?;
        apply_bg.arm_trial(&session.pack_id)?;
        let (orig_pack, orig_icons) = load_rollback_packs(&packs_root, &session.rollback);
        let trial_icons = (!session.discovered.icons.is_empty()).then(|| session.trial_dir.clone());
        Ok((session, orig_pack, orig_icons, trial_icons))
    });
    let win = window.window_handle();
    cx.spawn(async move |cx| {
        let outcome = task.await;
        if let Err(err) = cx.update_window(win, |_, w, cx| match outcome {
            Ok((session, orig_pack, orig_icons, trial_icons)) => {
                let loaded = loaded_pack_from_trial(&session);
                let rt = ensure_runtime(cx);
                rt.cached = CachedTrialPacks {
                    trial: Some(loaded.clone()),
                    original: orig_pack,
                    trial_icons: trial_icons.clone(),
                    original_icons: orig_icons,
                    rollback: Some(session.rollback),
                };
                rt.state.enter_active_trial(
                    session.pack_id,
                    session.manifest.name,
                    session.version,
                );
                let prefs = current_ui_prefs(cx);
                apply_pack_and_theme(Some(loaded), trial_icons, &prefs, &pack_apply, w, cx);
            }
            Err(e) => fail_runtime_action(t("manage.addons.catalog.error_trial_start"), &e, w, cx),
        }) {
            tracing::debug!("window closed before pack trial finished: {err:#}");
        }
    })
    .detach();
}

/// Zero-I/O A/B comparison toggle between the trial pack and original state.
pub fn trigger_toggle_compare(
    pack_apply: &PackApplyCallbacks,
    window: &mut Window,
    cx: &mut App,
) -> Result<TrialCompareView> {
    let (packs, can_compare) = {
        let rt = ensure_runtime(cx);
        (rt.packs.clone(), rt.state.can_compare())
    };
    if !can_compare {
        bail!("no active trial session to compare");
    }
    let next_view = packs.toggle_trial_compare()?;
    let mut prefs = current_ui_prefs(cx);
    let (target_pack, target_icons) = {
        let rt = ensure_runtime(cx);
        rt.state.compare_view = next_view;
        match next_view {
            TrialCompareView::Original => {
                if let Some(rollback) = &rt.cached.rollback {
                    rollback.apply_to_ui_prefs(&mut prefs);
                }
                (rt.cached.original.clone(), rt.cached.original_icons.clone())
            }
            TrialCompareView::Trial => (rt.cached.trial.clone(), rt.cached.trial_icons.clone()),
        }
    };
    set_active_pack(target_pack, cx);
    pack_apply.swap_icons(target_icons, cx);
    irori_ui::theme::apply(&prefs, Some(window), cx);
    sync_runtime_and_notify(cx);
    Ok(next_view)
}

/// Keep the active `TrialSession`: immediate teardown, atomic promote off-thread,
/// and `BootGuard::clear_trial`.
pub(crate) fn trigger_promote_trial(
    pack_apply: PackApplyCallbacks,
    window: &mut Window,
    cx: &mut App,
) {
    let (packs, pack_name) = {
        let rt = ensure_runtime(cx);
        if !rt.state.begin_promoting() {
            return;
        }
        (rt.packs.clone(), rt.state.pack_name.clone())
    };
    begin_teardown_phase(&packs, &pack_apply, window, cx);
    let apply_bg = pack_apply.clone();
    let task = irori_ui::run(cx, async move {
        let installed = packs.promote_trial()?;
        apply_bg.clear_trial();
        let discovered = DiscoveredAssets::discover_dir(&installed.dir).unwrap_or_default();
        let icon_dir = (!discovered.icons.is_empty()).then(|| installed.dir.clone());
        let loaded = LoadedDesktopPack {
            dir: installed.dir,
            manifest: installed.manifest.clone(),
            discovered,
            is_dev: false,
        };
        Ok((installed.manifest.id, loaded, icon_dir))
    });
    let win = window.window_handle();
    cx.spawn(async move |cx| {
        let outcome = task.await;
        if let Err(err) = cx.update_window(win, |_, w, cx| match outcome {
            Ok((pack_id, loaded, icon_dir)) => {
                if let Some(b) = try_backend_handle(cx) {
                    let id = pack_id.clone();
                    b.settings
                        .update_app(move |s| s.ui.pack_slots.primary_pack = Some(id));
                }
                let rt = ensure_runtime(cx);
                rt.cached = CachedTrialPacks::default();
                rt.state.finish_promoted();
                crate::view::notify_inventory_changed(cx);
                let mut prefs = current_ui_prefs(cx);
                prefs.pack_slots.primary_pack = Some(pack_id);
                apply_pack_and_theme(Some(loaded), icon_dir, &prefs, &pack_apply, w, cx);
                notify_success(
                    t_args("shell.addons.trial.kept_toast", &[("name", &pack_name)]),
                    w,
                    cx,
                );
            }
            Err(e) => fail_runtime_action(t("shell.addons.trial.error_keep"), &e, w, cx),
        }) {
            tracing::debug!("window closed before trial promote finished: {err:#}");
        }
    })
    .detach();
}

/// Discard Quick Peek or `TrialSession`: immediate zero-fade teardown, off-thread
/// directory removal, `BootGuard::clear_trial`, and chained rollback to pre-A state.
pub fn trigger_discard_trial(pack_apply: PackApplyCallbacks, window: &mut Window, cx: &mut App) {
    let packs = {
        let rt = ensure_runtime(cx);
        if !rt.state.begin_discarding() {
            return;
        }
        rt.packs.clone()
    };
    begin_teardown_phase(&packs, &pack_apply, window, cx);
    let (mut slots, packs_root, apply_bg) = (
        current_ui_prefs(cx).pack_slots,
        packs.packs_root().to_path_buf(),
        pack_apply.clone(),
    );
    let task = irori_ui::run(cx, async move {
        let rollback = packs.discard_trial(Some(&mut slots))?;
        apply_bg.clear_trial();
        let (desktop, icons) = rollback
            .as_ref()
            .map(|r| load_rollback_packs(&packs_root, r))
            .unwrap_or((None, None));
        Ok((rollback, desktop, icons))
    });
    let win = window.window_handle();
    cx.spawn(async move |cx| {
        let outcome = task.await;
        if let Err(err) = cx.update_window(win, |_, w, cx| match outcome {
            Ok((rollback, desktop, icons)) => {
                if let Some(ref snap) = rollback
                    && let Some(b) = try_backend_handle(cx)
                {
                    let snap = snap.clone();
                    b.settings
                        .update_app(move |s| snap.apply_to_ui_prefs(&mut s.ui));
                }
                let rt = ensure_runtime(cx);
                rt.cached = CachedTrialPacks::default();
                rt.state.finish_discarded();
                let mut prefs = current_ui_prefs(cx);
                if let Some(snap) = rollback {
                    snap.apply_to_ui_prefs(&mut prefs);
                }
                apply_pack_and_theme(desktop, icons, &prefs, &pack_apply, w, cx);
                notify_info(t("shell.addons.trial.discarded_toast"), w, cx);
            }
            Err(e) => fail_runtime_action(t("shell.addons.trial.error_discard"), &e, w, cx),
        }) {
            tracing::debug!("window closed before trial discard finished: {err:#}");
        }
    })
    .detach();
}

/// Floating shell bar active during Stage 0 Quick Peek or Stage 1 `TrialSession`.
pub struct TrialBarView {
    pub snapshot: TrialBarSnapshot,
    pub pack_apply: PackApplyCallbacks,
    state: TrialBarState,
    bound_to_runtime: bool,
    lang_stamp: LanguageStamp,
}

impl TrialBarView {
    pub fn new(snapshot: TrialBarSnapshot, pack_apply: PackApplyCallbacks) -> Self {
        Self::from_state(TrialBarState::from_snapshot(&snapshot), pack_apply)
    }

    pub fn from_state(state: TrialBarState, pack_apply: PackApplyCallbacks) -> Self {
        Self {
            snapshot: state.to_snapshot().unwrap_or_default(),
            pack_apply,
            state,
            bound_to_runtime: false,
            lang_stamp: LanguageStamp::new(),
        }
    }

    pub(super) fn sync_from_state(&mut self, next: &TrialBarState) {
        self.state = next.clone();
        self.snapshot = next.to_snapshot().unwrap_or_default();
    }

    pub fn state(&self) -> &TrialBarState {
        &self.state
    }
}

impl Render for TrialBarView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.lang_stamp.changed() {
            cx.notify();
        }
        if self.bound_to_runtime {
            let live = current_trial_state(cx);
            if live != self.state {
                self.sync_from_state(&live);
            }
        }
        if !self.state.is_visible() {
            return Empty.into_any_element();
        }
        let theme = cx.theme();
        let is_peek = self.state.mode == TrialBarMode::SeedPeek;
        let orig = self.state.is_showing_original();
        let busy = self.state.is_busy();
        let (icon, accent, badge, tone) = match (is_peek, orig) {
            (true, _) => (
                IconName::Eye,
                theme.info,
                t("shell.addons.trial.badge_quick_peek"),
                PillTone::Info,
            ),
            (false, true) => (
                IconName::ArrowLeftRight,
                theme.warning,
                t("shell.addons.trial.badge_original"),
                PillTone::Warning,
            ),
            (false, false) => (
                IconName::Sparkles,
                theme.primary,
                t("shell.addons.trial.badge_trial"),
                PillTone::Primary,
            ),
        };
        let name = if self.state.pack_name.trim().is_empty() {
            &self.state.pack_id
        } else {
            &self.state.pack_name
        };
        let (a_cmp, a_keep, a_disc) = (
            self.pack_apply.clone(),
            self.pack_apply.clone(),
            self.pack_apply.clone(),
        );
        let cmp_lbl = if orig {
            t("shell.addons.trial.compare_trial")
        } else {
            t("shell.addons.trial.compare_original")
        };
        let mut compare = CapsuleBtn::outline("trial-bar-compare", cmp_lbl)
            .with_icon(IconName::ArrowLeftRight)
            .with_debug("trial-bar-compare")
            .off(busy)
            .on_press(move |_, w, cx| {
                if let Err(e) = trigger_toggle_compare(&a_cmp, w, cx) {
                    notify_error(t("shell.addons.trial.error_compare"), &e, w, cx);
                }
            });
        compare.toggled = Some(orig);
        let keep = CapsuleBtn::primary("trial-bar-keep", t("shell.addons.trial.keep"))
            .with_icon(IconName::Check)
            .with_debug("trial-bar-keep")
            .busy(self.state.is_promoting())
            .off(busy)
            .on_press(move |_, w, cx| trigger_promote_trial(a_keep.clone(), w, cx));
        let discard = CapsuleBtn::ghost("trial-bar-discard", t("shell.addons.trial.discard"))
            .with_icon(IconName::Undo2)
            .with_debug("trial-bar-discard")
            .busy(self.state.is_discarding())
            .off(busy)
            .on_press(move |_, w, cx| trigger_discard_trial(a_disc.clone(), w, cx));

        let left = h_flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap_2()
            .child(icon_halo(icon, accent, rems(1.65), cx))
            .child(
                title_sm(name.clone())
                    .min_w_0()
                    .text_color(theme.foreground),
            )
            .child(Pill::tonal(badge, tone));
        let right = h_flex()
            .flex_shrink_0()
            .items_center()
            .gap_1p5()
            .when(!is_peek, |r| r.child(compare).child(keep))
            .child(discard);
        let sep = div()
            .h(rems(1.25))
            .flex_shrink_0()
            .child(hairline_vertical(cx));
        let row = row_between()
            .min_w_0()
            .flex_wrap()
            .gap_2p5()
            .child(left)
            .child(sep)
            .child(right);
        glass_panel(theme.radius_lg, cx)
            .id("addons-trial-bar")
            .debug_selector(|| "addons-trial-bar".into())
            .max_w_full()
            .px_3()
            .py_2()
            .child(row)
            .into_any_element()
    }
}

/// Build the persistent `TrialBar` view when a Quick Peek or `TrialSession` is
/// active; returns `None` when idle (`PreviewMode::None` / `DevWatch`) so the
/// shell incurs zero idle overhead.
pub fn trial_bar_view(
    pack_apply: PackApplyCallbacks,
    _window: &mut Window,
    cx: &mut App,
) -> Option<AnyView> {
    let rt = cx.try_global::<TrialRuntime>()?;
    if !rt.state.is_visible() || matches!(rt.packs.preview_mode(), PreviewMode::DevWatch(_)) {
        return None;
    }
    let live_state = rt.state.clone();
    let entity = cx.new(|_| {
        let mut view = TrialBarView::from_state(live_state, pack_apply);
        view.bound_to_runtime = true;
        view
    });
    ensure_runtime(cx).active_view = Some(entity.downgrade());
    Some(entity.into())
}

#[cfg(test)]
#[path = "trial_bar_tests.rs"]
mod tests;
