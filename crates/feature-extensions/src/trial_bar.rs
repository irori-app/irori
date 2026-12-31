//! Persistent floating `TrialBar` shown in the shell while a Quick Peek or
//! `TrialSession` is active (zero-I/O A/B compare, Keep, Discard).

pub(crate) mod extension;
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
use irori_packs::composition::PackComposition;
use irori_packs::{
    CatalogPackEntry, MAX_PACK_UNPACKED_BYTES, PreviewMode, RootPayload, TrialCompareView,
    TrialRollbackSnapshot, VerifiedCatalog,
};
use irori_ui::components::{CapsuleBtn, CapsuleBtnExt as _, Pill, PillTone, row_between, title_sm};
use irori_ui::hooks::PackApplyCallbacks;
use irori_ui::i18n::{LanguageStamp, t, t_args};
use irori_ui::pack_theme::{load_desktop_assets, stage_active_pack};
use irori_ui::surface::{glass_panel, hairline_vertical, icon_halo};
use irori_ui::toast::{notify_error, notify_info, notify_success};

use crate::state::catalog_state::{TrialBarMode, TrialBarSnapshot, TrialBarState};
pub use extension::verify_rehearsal_catalog;
pub use runtime::CatalogSourceConfig;
use runtime::{
    CachedTrialPacks, TrialRuntime, apply_pack_and_theme, begin_teardown_phase, current_ui_prefs,
    fetch_bounded_bytes, sync_runtime_and_notify, synthetic_seed_pack, try_backend_handle,
};
pub(crate) use runtime::{
    CatalogRefreshOutcome, cached_verified_catalog, catalog_offline, ensure_runtime,
    fetch_and_verify_catalog, now_unix_secs, open_trust_store, set_cached_verified_catalog,
};

/// Look changes are temporary until a trial has finished or been discarded.
pub(crate) fn appearance_locked(cx: &App) -> bool {
    cx.try_global::<TrialRuntime>()
        .is_some_and(|rt| rt.state.is_visible() || rt.state.is_busy())
}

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
/// entry without downloading a ZIP. Only retiring an existing archive needs a worker.
pub(crate) fn trigger_quick_peek(
    catalog: &Arc<VerifiedCatalog>,
    pack_id: &str,
    pack_apply: &PackApplyCallbacks,
    window: &mut Window,
    cx: &mut App,
) -> Result<TrialBarState> {
    if ensure_runtime(cx).state.is_busy() {
        bail!("pack change in progress");
    }
    let ui_prefs = current_ui_prefs(cx);
    let snap = TrialRollbackSnapshot::from_ui_prefs(&ui_prefs);
    let packs = ensure_runtime(cx).packs.clone();
    if matches!(
        packs.preview_stamp(),
        irori_packs::composition::PreviewStamp::Trial(..)
    ) {
        // Validate before releasing any resources. An unavailable or revoked
        // palette must leave the current full trial usable.
        catalog.payload.quick_peek_seed(pack_id)?;
        if !ensure_runtime(cx).state.begin_discarding() {
            bail!("pack change in progress");
        }
        begin_teardown_phase(pack_apply, window, cx);
        let pending = current_trial_state(cx);
        let catalog = Arc::clone(catalog);
        let id = pack_id.to_owned();
        let worker = pack_apply.clone();
        let owner = pack_apply.clone();
        let win = window.window_handle();
        let task = irori_ui::run(cx, async move {
            let peek = packs.start_quick_peek(&catalog, &id, snap)?;
            worker.clear_trial();
            Ok(peek)
        });
        cx.spawn(async move |cx| {
            let outcome = task.await;
            if let Err(err) = cx.update_window(win, |_, w, cx| match outcome {
                Ok(peek) => {
                    owner.swap_icons(ensure_runtime(cx).cached.original_icons.clone(), cx);
                    apply_palette(peek, &owner, &current_ui_prefs(cx), w, cx);
                }
                Err(e) => {
                    // A busy writer may have rejected the handoff. Restore the
                    // visible side of the comparison so the user can retry.
                    apply_comparison(&owner, w, cx);
                    fail_runtime_action(t("manage.addons.catalog.error_quick_peek"), &e, w, cx);
                }
            }) {
                tracing::debug!("window closed before palette switch finished: {err:#}");
                cx.update(|cx| runtime::abandon_preview(owner, cx));
            }
        })
        .detach();
        return Ok(pending);
    }
    let peek = packs.start_quick_peek(catalog, pack_id, snap)?;
    Ok(apply_palette(peek, pack_apply, &ui_prefs, window, cx))
}

fn apply_palette(
    peek: irori_packs::QuickPeekState,
    pack_apply: &PackApplyCallbacks,
    prefs: &irori_settings_schema::settings::UiPrefs,
    window: &mut Window,
    cx: &mut App,
) -> TrialBarState {
    runtime::bind_preview_window(window, pack_apply.clone(), cx);
    let loaded = synthetic_seed_pack(&peek.pack_id, &peek.pack_name, &peek.version, peek.seed);
    let mut next = TrialBarState::default();
    next.enter_seed_peek(peek.pack_id, peek.pack_name, peek.version);
    let rt = ensure_runtime(cx);
    rt.cached = CachedTrialPacks {
        rollback: Some(peek.rollback),
        trial: Some(irori_ui::pack_theme::PreparedPack::palette(loaded.clone())),
        ..Default::default()
    };
    rt.state = next.clone();
    stage_active_pack(Some(loaded), cx);
    irori_ui::theme::apply(prefs, Some(window), cx);
    sync_runtime_and_notify(cx);
    next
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
    if ensure_runtime(cx).state.is_busy() {
        return;
    }
    let snap = TrialRollbackSnapshot::from_ui_prefs(&current_ui_prefs(cx));
    let packs = ensure_runtime(cx).packs.clone();
    let effective_root = trust_root.or_else(|| ensure_runtime(cx).trust_root.clone());
    ensure_runtime(cx).state.begin_starting_trial(
        entry.id.clone(),
        entry.name.clone(),
        entry.version.clone(),
    );
    sync_runtime_and_notify(cx);

    let state_dir = irori_core::Paths::get().state_dir();
    let apply_bg = pack_apply.clone();
    let owner = pack_apply.clone();
    let lang = irori_ui::i18n::language();
    let task = irori_ui::run(cx, async move {
        let max_len = usize::try_from(MAX_PACK_UNPACKED_BYTES).unwrap_or(usize::MAX);
        let approval = runtime::TrialApproval {
            catalog,
            root: effective_root,
            entry,
        };
        approval.check(&state_dir)?;
        packs.check_pack_requirements(&approval.entry)?;
        let bytes = fetch_bounded_bytes(&approval.entry.download_url, max_len, true).await?;
        let trust = open_trust_store(&state_dir, approval.root.clone())?;
        let session = packs.start_trial(
            &trust,
            &approval.catalog,
            &approval.entry,
            &bytes,
            now_unix_secs(),
            snap,
        )?;
        if let Err(e) = apply_bg.arm_trial(&session.pack_id) {
            packs.discard_trial(None)?;
            return Err(e);
        }
        let slots = &session.rollback.pack_slots;
        let original = load_desktop_assets(&PackComposition::saved(&packs, slots));
        let trial = load_desktop_assets(&PackComposition::active(&packs, slots));
        let choice = runtime::TrialIconChoice::prepare(&session, &packs, &lang, trial.1.as_ref());
        Ok((session, original, trial, choice, approval))
    });
    let win = window.window_handle();
    cx.spawn(async move |cx| {
        let outcome = task.await;
        if let Err(err) = cx.update_window(win, |_, w, cx| match outcome {
            Ok((
                session,
                (orig_pack, orig_icons),
                (loaded, trial_icons),
                icon_choice,
                approval,
            )) => {
                runtime::bind_preview_window(w, owner.clone(), cx);
                let rt = ensure_runtime(cx);
                rt.cached = CachedTrialPacks {
                    trial: loaded.clone(),
                    icon_choice,
                    approval: Some(approval),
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
                apply_pack_and_theme(loaded, trial_icons, &prefs, &pack_apply, w, cx);
            }
            Err(e) => fail_runtime_action(t("manage.addons.catalog.error_trial_start"), &e, w, cx),
        }) {
            tracing::debug!("window closed before pack trial finished: {err:#}");
            cx.update(|cx| runtime::abandon_preview(owner, cx));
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
    ensure_runtime(cx).state.compare_view = next_view;
    apply_comparison(pack_apply, window, cx);
    Ok(next_view)
}

fn apply_comparison(pack_apply: &PackApplyCallbacks, window: &mut Window, cx: &mut App) {
    let mut prefs = current_ui_prefs(cx);
    let (target_pack, target_icons) = {
        let rt = ensure_runtime(cx);
        match rt.state.compare_view {
            TrialCompareView::Original => {
                if let Some(rollback) = &rt.cached.rollback {
                    rollback.apply_to_ui_prefs(&mut prefs);
                }
                (rt.cached.original.clone(), rt.cached.original_icons.clone())
            }
            TrialCompareView::Trial => (rt.cached.trial.clone(), rt.cached.selected_icons()),
        }
    };
    apply_pack_and_theme(target_pack, target_icons, &prefs, pack_apply, window, cx);
}

/// Keep the active `TrialSession`: immediate teardown, atomic promote off-thread,
/// and `BootGuard::clear_trial`.
pub(crate) fn trigger_promote_trial(
    pack_apply: PackApplyCallbacks,
    window: &mut Window,
    cx: &mut App,
) {
    let (packs, pack_name, choice, approval) = {
        let rt = ensure_runtime(cx);
        if !rt.state.begin_promoting() {
            return;
        }
        (
            rt.packs.clone(),
            rt.state.pack_name.clone(),
            rt.cached.icon_choice.clone(),
            rt.cached.approval.clone(),
        )
    };
    begin_teardown_phase(&pack_apply, window, cx);
    let apply_bg = pack_apply.clone();
    let backend = try_backend_handle(cx);
    let task = irori_ui::run(cx, async move {
        let approval = approval.ok_or_else(|| anyhow::anyhow!("missing signed trial approval"))?;
        let backend = backend.ok_or_else(|| anyhow::anyhow!("no preference store for Keep"))?;
        approval.check(&irori_core::Paths::get().state_dir())?;
        packs.keep_trial(&approval.entry, backend.settings.as_ref(), |slots| {
            if let Some(choice) = &choice {
                choice.commit_icons(slots);
            }
        })?;
        let slots = backend.settings.app().ui.pack_slots.clone();
        apply_bg.clear_trial();
        let (loaded, icons) = load_desktop_assets(&PackComposition::saved(&packs, &slots));
        Ok((slots, loaded, icons))
    });
    let win = window.window_handle();
    cx.spawn(async move |cx| {
        let outcome = task.await;
        if let Err(err) = cx.update_window(win, |_, w, cx| match outcome {
            Ok((slots, loaded, icon_dir)) => {
                let rt = ensure_runtime(cx);
                rt.owner = None;
                rt.cached = CachedTrialPacks::default();
                rt.state.finish_promoted();
                crate::view::notify_inventory_changed(cx);
                let mut prefs = current_ui_prefs(cx);
                prefs.pack_slots = slots;
                apply_pack_and_theme(loaded, icon_dir, &prefs, &pack_apply, w, cx);
                notify_success(
                    t_args("shell.addons.trial.kept_toast", &[("name", &pack_name)]),
                    w,
                    cx,
                );
            }
            Err(e) => {
                fail_runtime_action(t("shell.addons.trial.error_keep"), &e, w, cx);
                // The candidate may no longer be trusted. Restore the saved
                // side instead of resuming playback from the staging directory.
                trigger_discard_trial(pack_apply.clone(), w, cx);
            }
        }) {
            tracing::debug!("window closed before trial promote finished: {err:#}");
            cx.update(|cx| runtime::abandon_preview(pack_apply, cx));
        }
    })
    .detach();
}

fn finish_discard(cx: &mut App) {
    let rt = ensure_runtime(cx);
    rt.owner = None;
    rt.cached = CachedTrialPacks::default();
    rt.state.finish_discarded();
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
    let prefs = current_ui_prefs(cx);
    // Palette-only peeks never arm the archive sentinel. With built-in
    // desktop and icons there are no files to release or assets to reload.
    if ensure_runtime(cx).state.mode == TrialBarMode::SeedPeek
        && prefs.pack_slots.effective_desktop_pack().is_none()
        && prefs.pack_slots.effective_icon_pack().is_none()
        && packs.stop_quick_peek().is_some()
    {
        finish_discard(cx);
        irori_ui::surface::clear_backdrop_cache_in(window, cx);
        apply_pack_and_theme(None, None, &prefs, &pack_apply, window, cx);
        notify_info(t("shell.addons.trial.discarded_toast"), window, cx);
        return;
    }
    begin_teardown_phase(&pack_apply, window, cx);
    let slots = prefs.pack_slots;
    let apply_bg = pack_apply.clone();
    let task = irori_ui::run(cx, async move {
        packs.discard_trial(None)?;
        apply_bg.clear_trial();
        Ok(load_desktop_assets(&PackComposition::saved(&packs, &slots)))
    });
    let win = window.window_handle();
    cx.spawn(async move |cx| {
        let outcome = task.await;
        if let Err(err) = cx.update_window(win, |_, w, cx| match outcome {
            Ok((desktop, icons)) => {
                finish_discard(cx);
                let prefs = current_ui_prefs(cx);
                apply_pack_and_theme(desktop, icons, &prefs, &pack_apply, w, cx);
                notify_info(t("shell.addons.trial.discarded_toast"), w, cx);
            }
            Err(e) => fail_runtime_action(t("shell.addons.trial.error_discard"), &e, w, cx),
        }) {
            tracing::debug!("window closed before trial discard finished: {err:#}");
            cx.update(|cx| runtime::abandon_preview(pack_apply, cx));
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

/// Swapping icons never reapplies typography or interrupts playback.
fn toggle_trial_icons(apply: &PackApplyCallbacks, cx: &mut App) {
    let rt = ensure_runtime(cx);
    if !rt.state.can_compare() || rt.state.is_showing_original() {
        return;
    }
    let Some(choice) = &mut rt.cached.icon_choice else {
        return;
    };
    choice.use_trial = !choice.use_trial;
    let icons = rt.cached.selected_icons();
    apply.swap_icons(icons, cx);
    cx.refresh_windows();
}

impl TrialBarView {
    fn icon_choice_row(&self, cx: &App) -> Option<gpui_kit::AnyElement> {
        if !self.bound_to_runtime
            || self.state.mode != TrialBarMode::ActiveTrial
            || self.state.is_showing_original()
        {
            return None;
        }
        let choice = cx
            .try_global::<TrialRuntime>()?
            .cached
            .icon_choice
            .as_ref()?;
        let source = if choice.use_trial {
            self.state.pack_name.clone()
        } else {
            choice.source.clone().unwrap_or_else(|| "Irori".into())
        };
        let status = t_args("shell.addons.trial.icon_source", &[("name", &source)]);
        let label = if choice.use_trial {
            t("shell.addons.trial.restore_icons")
        } else {
            t("shell.addons.trial.use_icons")
        };
        let apply = self.pack_apply.clone();
        let button = CapsuleBtn::outline("trial-bar-icons", label)
            .with_debug("trial-bar-icons")
            .off(self.state.is_busy())
            .on_press(move |_, _, cx| toggle_trial_icons(&apply, cx));
        Some(
            row_between()
                .min_w_0()
                .gap_2()
                .flex_wrap()
                .pt_1()
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .text_sm()
                        .text_color(cx.theme().foreground)
                        .child(status),
                )
                .child(button)
                .into_any_element(),
        )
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
            .flex()
            .flex_col()
            .child(row)
            .children(self.icon_choice_row(cx))
            .when(!is_peek, |bar| {
                bar.children(crate::slots_prefs::font_messages(cx))
            })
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
