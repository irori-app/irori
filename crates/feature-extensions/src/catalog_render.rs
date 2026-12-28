//! Rendering helpers, 4-color `ThemeSeed` swatches, revocation copy, and
//! extension consent routing for `catalog`.

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName as I;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, Div, ElementId, Entity, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    rems,
};
use irori_packs::{
    AddonKind, CatalogEntryWithMetrics, CatalogPackEntry, RevocationEntry, RootPayload, ThemeSeed,
    VerifiedCatalog,
};
use irori_ui::components::{
    CapsuleBtn, CapsuleBtnExt as _, CapsuleBtnVariant as BtnVar, ModalShell, Pill,
    PillTone as Tone, clamped_modal_width, modal_title_with_icon, muted_sm, status_banner,
};
use irori_ui::hooks::PackApplyCallbacks;
use irori_ui::i18n::{format_int, t, t_args};
use irori_ui::surface::{hairline_color, icon_halo};
use irori_ui::toast::{notify_error, notify_success};
use irori_ui::tooltip::plain as plain_tooltip;

use super::CatalogBrowserView;
use crate::consent_modal::{ConsentMode, open_consent_modal};
use crate::state::catalog_state::{
    CatalogBadgeKind, CatalogSort, CatalogState, CatalogStatus, CatalogTargetFilter, TrialBarMode,
    TrialBarState, compact_count, entry_target_badges,
};
use crate::trial_bar::{
    cached_verified_catalog, current_trial_state, trigger_quick_peek, trigger_start_trial,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CatalogDataKey {
    ptr: usize,
    len: usize,
    rev: u64,
    seq: Option<u64>,
    verified_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CatalogVisibleKey {
    data: CatalogDataKey,
    target: CatalogTargetFilter,
    sort: CatalogSort,
    query: String,
    locale: String,
}

#[derive(Default)]
pub(super) struct CatalogDerivedCache {
    counts_key: Option<CatalogDataKey>,
    pub(super) counts: [usize; CatalogTargetFilter::ALL.len()],
    visible_key: Option<CatalogVisibleKey>,
    pub(super) visible: Vec<usize>,
}

impl CatalogDerivedCache {
    pub(super) fn sync(&mut self, state: &CatalogState, locale: &str) {
        let data = CatalogDataKey {
            ptr: state.entries.as_ptr() as usize,
            len: state.entries.len(),
            rev: state.data_revision,
            seq: state.catalog_seq,
            verified_at: state.last_verified_at,
        };
        if self.counts_key != Some(data) {
            self.counts = state.count_all_filters();
            self.counts_key = Some(data);
        }
        let stale = self.visible_key.as_ref().is_none_or(|k| {
            k.data != data
                || k.target != state.target
                || k.sort != state.sort
                || k.query != state.query
                || k.locale != locale
        });
        if stale {
            self.visible = state.visible_indices_for_locale(locale);
            self.visible_key = Some(CatalogVisibleKey {
                data,
                target: state.target,
                sort: state.sort,
                query: state.query.clone(),
                locale: locale.to_owned(),
            });
        }
    }
}

pub(super) struct ActionCtx {
    pub(super) is_critical: bool,
    pub(super) trial: TrialBarState,
    pub(super) catalog: Option<Arc<VerifiedCatalog>>,
    pub(super) trust_root: Option<RootPayload>,
    pub(super) pack_apply: PackApplyCallbacks,
    pub(super) view: Option<Entity<CatalogBrowserView>>,
    pub(super) in_dialog: bool,
    pub(super) current: bool,
    pub(super) updating: bool,
}

pub(super) fn dispatch_action(
    close: bool,
    w: &mut Window,
    cx: &mut App,
    f: impl FnOnce(&mut Window, &mut App) + 'static,
) {
    if close {
        w.close_dialog(cx);
        w.defer(cx, f);
    } else {
        f(w, cx);
    }
}

fn entry_btn(id: String, var: BtnVar, icon: I, lbl: SharedString, xs: bool) -> CapsuleBtn {
    let mut b = CapsuleBtn::new(ElementId::Name(id.clone().into()), var)
        .with_icon(icon)
        .debug(id);
    if xs {
        b = b.xs();
    }
    b.label = Some(lbl);
    b
}

fn run_quick_peek(
    cat: &Option<Arc<VerifiedCatalog>>,
    id: &str,
    apply: &PackApplyCallbacks,
    view: &Option<Entity<CatalogBrowserView>>,
    w: &mut Window,
    cx: &mut App,
) {
    let Some(v) = cat.as_ref() else { return };
    match trigger_quick_peek(v, id, apply, w, cx) {
        Ok(next) => {
            if let Some(vw) = view {
                vw.update(cx, |s, cx| {
                    s.state.sync_trial_bar(next);
                    cx.notify();
                });
            }
        }
        Err(e) => notify_error(t("manage.addons.catalog.error_quick_peek"), &e, w, cx),
    }
}

/// Route catalog extension installs directly to the existing consent/addon modal
/// in `crates/feature-extensions` (zero duplicate consent modal).
pub(super) fn route_extension_install(ext_id: String, window: &mut Window, cx: &mut App) {
    if !cx.has_global::<irori_ui::state::AppState>() {
        tracing::warn!(ext_id, "cannot open extension modal without AppState");
        return;
    }
    let check_backend = irori_ui::backend(cx);
    let check_id = ext_id.clone();
    let task = irori_ui::run(cx, async move {
        let consent = crate::ops::consent_store(&check_backend);
        let is_enabled = check_backend
            .settings
            .app()
            .enabled_extensions
            .iter()
            .any(|id| id == &check_id);
        let report = check_backend
            .spawn_blocking(move || consent.pending_upgrade_report(&check_id))
            .await
            .map_err(|e| anyhow::anyhow!("pending upgrade check task failed: {e}"))??;
        Ok((report, is_enabled))
    });
    window
        .spawn(cx, async move |cx| {
            let res = task.await;
            let upd = cx.update(|window, cx| match res {
                Ok((Some(report), is_enabled)) => {
                    open_pending_upgrade_consent(ext_id, report, is_enabled, window, cx);
                }
                Ok((None, _)) => {
                    crate::addon_modal::open_addon_modal(ext_id, window, cx);
                }
                Err(e) => {
                    tracing::warn!("pending upgrade inspection failed for `{ext_id}`: {e:#}");
                    crate::addon_modal::open_addon_modal(ext_id, window, cx);
                }
            });
            if let Err(err) = upd {
                tracing::debug!("window closed before extension modal opened: {err:#}");
            }
        })
        .detach();
}

fn open_pending_upgrade_consent(
    ext_id: String,
    report: irori_extensions::ExtensionConsentReport,
    is_enabled: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let is_store = report.permissions.store_adapter;
    let approve_id = ext_id.clone();
    let discard_id = ext_id;
    let on_approve = Rc::new(move |w: &mut Window, cx: &mut App| {
        let b = irori_ui::backend(cx);
        let port = irori_ui::store_ports::extensions_port(cx);
        let id = approve_id.clone();
        let task = irori_ui::run(
            cx,
            crate::ops::resolve_pending_upgrade(id, true, is_store, is_enabled, b, port),
        );
        w.spawn(cx, async move |cx| {
            let outcome = task.await;
            let upd = cx.update(|w, cx| match outcome {
                Ok(()) => notify_success(t("settings.addons.toast.upgrade_applied"), w, cx),
                Err(e) => notify_error(t("settings.addons.toast.install_failed"), &e, w, cx),
            });
            if let Err(err) = upd {
                tracing::debug!("window closed during pending upgrade approval: {err:#}");
            }
        })
        .detach();
    });
    let on_cancel = Rc::new(move |w: &mut Window, cx: &mut App| {
        let b = irori_ui::backend(cx);
        let port = irori_ui::store_ports::extensions_port(cx);
        let id = discard_id.clone();
        let task = irori_ui::run(
            cx,
            crate::ops::resolve_pending_upgrade(id, false, is_store, is_enabled, b, port),
        );
        w.spawn(cx, async move |_cx| {
            if let Err(e) = task.await {
                tracing::warn!("discard pending upgrade failed: {e:#}");
            }
        })
        .detach();
    });
    open_consent_modal(
        report,
        ConsentMode::Upgrade,
        on_approve,
        Some(on_cancel),
        window,
        cx,
    );
}

pub(super) fn build_entry_actions(entry: &CatalogPackEntry, ctx: ActionCtx) -> Vec<AnyElement> {
    if ctx.is_critical {
        let lbl = t("manage.addons.catalog.revoked_blocked");
        let pill = Pill::tonal(lbl, Tone::Danger).icon(I::ShieldAlert);
        return (!ctx.in_dialog)
            .then(|| pill.into_any_element())
            .into_iter()
            .collect();
    }
    let dlg = ctx.in_dialog;
    let pfx = if dlg { "addon-preview" } else { "catalog" };
    if entry.kind == AddonKind::Extension {
        let listing = entry.clone();
        let catalog = ctx.catalog.clone();
        let root = ctx.trust_root.clone();
        let current = ctx.current;
        let updating = ctx.updating;
        let lbl = if current {
            t("settings.addons.action.permissions")
        } else if updating && dlg {
            t("settings.addons.action.review_upgrade")
        } else if updating {
            t("manage.updates.update")
        } else if dlg {
            t("manage.addons.catalog.preview_review_extension")
        } else {
            t("manage.addons.catalog.install_extension")
        };
        let bid = format!("{pfx}-install-{}", entry.id);
        let btn = entry_btn(bid, BtnVar::Primary, I::Puzzle, lbl, !dlg)
            .off(!current && catalog.is_none())
            .on_press(move |_, w, cx| {
                let listing = listing.clone();
                let catalog = catalog.clone();
                let root = root.clone();
                dispatch_action(dlg, w, cx, move |w, cx| match catalog {
                    _ if current => route_extension_install(listing.id, w, cx),
                    Some(verified) if dlg => {
                        crate::trial_bar::extension::request(verified, listing, root, w, cx)
                    }
                    Some(verified) => {
                        open_listing(listing.id, Some(verified), root, updating, w, cx)
                    }
                    None => route_extension_install(listing.id, w, cx),
                });
            });
        return vec![btn.into_any_element()];
    }
    let peeking = ctx.trial.mode == TrialBarMode::SeedPeek && ctx.trial.pack_id == entry.id;
    let trying = ctx.trial.mode == TrialBarMode::ActiveTrial && ctx.trial.pack_id == entry.id;
    let busy = ctx.trial.is_busy();
    let mut actions = Vec::new();
    if entry.seed.is_some() {
        let (id, cat) = (entry.id.clone(), ctx.catalog.clone());
        let (apply, view) = (ctx.pack_apply.clone(), ctx.view.clone());
        let lbl = if peeking {
            t("manage.addons.catalog.peeking")
        } else {
            t("manage.addons.catalog.quick_peek")
        };
        let bid = format!("{pfx}-peek-{}", entry.id);
        let mut btn = entry_btn(bid, BtnVar::Outline, I::Eye, lbl, !dlg)
            .off(busy || cat.is_none())
            .on_press(move |_, w, cx| run_quick_peek(&cat, &id, &apply, &view, w, cx));
        btn.toggled = Some(peeking);
        actions.push(btn.into_any_element());
    }
    let entry_try = entry.clone();
    let lbl = if trying {
        t("manage.addons.catalog.trying")
    } else {
        t("manage.addons.catalog.try_pack")
    };
    let bid = format!("{pfx}-try-{}", entry.id);
    let try_btn = entry_btn(bid, BtnVar::Primary, I::Sparkles, lbl, !dlg)
        .busy(busy && ctx.trial.pack_id == entry.id)
        .off(busy || trying || ctx.catalog.is_none())
        .on_press(move |_, w, cx| {
            let Some(v) = ctx.catalog.clone() else { return };
            let (item, root) = (entry_try.clone(), ctx.trust_root.clone());
            let apply = ctx.pack_apply.clone();
            dispatch_action(dlg, w, cx, move |w, cx| {
                trigger_start_trial(v, item, root, apply, w, cx)
            });
        });
    actions.push(try_btn.into_any_element());
    actions
}

pub(super) fn render_preview_body(
    entry: &CatalogPackEntry,
    critical: Option<&RevocationEntry>,
    cx: &App,
) -> AnyElement {
    let a = entry.author.trim();
    let author = (!a.is_empty()).then(|| Pill::neutral(author_copy(a)));
    let ver = Pill::neutral(SharedString::from(entry.version.clone())).mono();
    let meta = h_flex().flex_wrap().items_center().gap_1p5();
    let meta = meta
        .child(ver)
        .children(author)
        .child(render_badges_row(entry, false));
    let rev = critical.map(|r| {
        let msg = revocation_copy(true, &entry.id, &entry.version, &r.reason);
        let id = ElementId::Name("addon-preview-revoked".into());
        status_banner(id, I::ShieldAlert, Tone::Danger, msg, None, cx)
    });
    let desc =
        (!entry.description.trim().is_empty()).then(|| muted_sm(entry.description.clone(), cx));
    let strip = render_entry_header_strip(entry, cx);
    let body = v_flex().w_full().gap_3().child(strip).children(rev);
    body.child(meta).children(desc).into_any_element()
}

pub(super) fn render_badges_row(entry: &CatalogPackEntry, advisory: bool) -> Div {
    let adv = advisory.then(|| {
        Pill::tonal(t("manage.addons.catalog.badge_advisory"), Tone::Warning).icon(I::TriangleAlert)
    });
    let pills = entry_target_badges(entry)
        .into_iter()
        .map(render_target_badge);
    let row = h_flex().flex_wrap().items_center().gap_1();
    row.children(pills).children(adv)
}

pub(super) fn author_copy(author: &str) -> SharedString {
    t_args("manage.addons.catalog.by_author", &[("author", author)])
}

pub(super) fn revocation_copy(
    critical: bool,
    id: &str,
    version: &str,
    reason: &str,
) -> SharedString {
    let args = [("id", id), ("version", version), ("reason", reason)];
    if critical {
        t_args("manage.addons.catalog.revocation_critical", &args)
    } else {
        t_args("manage.addons.catalog.revocation_advisory", &args)
    }
}

pub(super) fn status_banner_spec(
    s: &CatalogStatus,
) -> Option<(&'static str, I, Tone, SharedString)> {
    use CatalogStatus as S;
    let (id, ic, tn) = match s {
        S::Offline { .. } => ("catalog-status-offline", I::WifiOff, Tone::Info),
        S::ClockSkew { .. } => ("catalog-status-clock-skew", I::Clock, Tone::Warning),
        S::ExpiredSnapshot { .. } => ("catalog-status-expired", I::TriangleAlert, Tone::Warning),
        S::MissingTrustRoot => ("catalog-status-missing-root", I::ShieldAlert, Tone::Warning),
        S::VerificationError(_) => (
            "catalog-status-verification-error",
            I::ShieldAlert,
            Tone::Danger,
        ),
        S::FetchError(_) => ("catalog-status-fetch-error", I::CircleAlert, Tone::Warning),
        S::Idle | S::Loading | S::Ready => return None,
    };
    let msg = match s {
        S::Offline { .. } => t("manage.addons.catalog.status_offline"),
        S::ClockSkew { skew_secs } => {
            let mins = (((*skew_secs).max(60) + 59) / 60).to_string();
            t_args(
                "manage.addons.catalog.status_clock_skew",
                &[("minutes", &mins)],
            )
        }
        S::ExpiredSnapshot { .. } => t("manage.addons.catalog.status_expired"),
        S::MissingTrustRoot => t("manage.addons.catalog.status_missing_root"),
        S::VerificationError(_) => t("manage.addons.catalog.status_verification_error"),
        S::FetchError(_) => t("manage.addons.catalog.status_fetch_error"),
        S::Idle | S::Loading | S::Ready => return None,
    };
    Some((id, ic, tn, msg))
}

pub(super) fn render_entry_header_strip(entry: &CatalogPackEntry, cx: &App) -> AnyElement {
    if let Some(seed) = entry.seed.as_ref() {
        return render_seed_swatch_strip(seed, cx).into_any_element();
    }
    let theme = cx.theme();
    let (icon, accent) = match entry.kind {
        AddonKind::Extension => (I::Puzzle, theme.info),
        AddonKind::Pack => (I::Package, theme.primary),
    };
    let halo = icon_halo(icon, accent, rems(1.35), cx);
    let strip = h_flex().w_full().h(rems(2.0)).px_2p5().items_center();
    let strip = strip
        .rounded(theme.radius)
        .bg(accent.opacity(0.08))
        .border_1();
    strip
        .border_color(hairline_color(cx))
        .child(halo)
        .into_any_element()
}

/// Render the 4-color `ThemeSeed` swatch strip (`background`, `surface`,
/// `foreground`, `accent`) inside a hairline rounded bar.
pub(crate) fn render_seed_swatch_strip(seed: &ThemeSeed, cx: &App) -> Div {
    let t = cx.theme();
    let c = |raw: &str, fb: Hsla| gpui_kit::component::try_parse_color(raw).unwrap_or(fb);
    let cols = [
        c(&seed.background, t.background),
        c(&seed.surface, t.secondary),
        c(&seed.foreground, t.foreground),
        c(&seed.accent, t.primary),
    ];
    let bar = h_flex()
        .w_full()
        .h(rems(0.95))
        .rounded(t.radius)
        .overflow_hidden();
    let bar = bar.border_1().border_color(hairline_color(cx));
    bar.children(cols.into_iter().map(|col| div().flex_1().h_full().bg(col)))
}

fn metric_chip(id: String, icon: I, count: u64, tip: SharedString) -> Option<AnyElement> {
    let text = SharedString::from(compact_count(count)?);
    let el = h_flex()
        .id(ElementId::Name(id.into()))
        .items_center()
        .gap_1();
    let el = el.tooltip(move |w, cx| plain_tooltip(tip.clone(), w, cx));
    let ic = Icon::new(icon).xsmall().flex_shrink_0();
    Some(el.child(ic).child(text).into_any_element())
}

pub(super) fn render_metrics_cluster(item: &CatalogEntryWithMetrics, cx: &App) -> AnyElement {
    let (dl_c, up_c) = (
        format_int(item.metrics.downloads),
        format_int(item.metrics.upvotes),
    );
    let dl_tip = t_args(
        "manage.addons.catalog.downloads_tooltip",
        &[("count", &dl_c)],
    );
    let up_tip = t_args("manage.addons.catalog.upvotes_tooltip", &[("count", &up_c)]);
    let (dl_id, up_id) = (
        format!("catalog-dl-{}", item.entry.id),
        format!("catalog-up-{}", item.entry.id),
    );
    let dl = metric_chip(dl_id, I::Download, item.metrics.downloads, dl_tip);
    let up = metric_chip(up_id, I::ThumbsUp, item.metrics.upvotes, up_tip);
    let sz = irori_ui::format::size(item.entry.size_bytes).map(|s| Pill::neutral(s.into()).mono());
    let row = h_flex().items_center().gap_2().text_xs();
    row.text_color(cx.theme().muted_foreground)
        .children(dl)
        .children(up)
        .children(sz)
        .into_any_element()
}

fn render_target_badge(kind: CatalogBadgeKind) -> Pill {
    use CatalogBadgeKind as B;
    let (lbl, icon) = match kind {
        B::Desktop => (t("manage.addons.catalog.badge_desktop"), I::Monitor),
        B::BigPicture => (t("manage.addons.catalog.badge_bigpicture"), I::Gamepad2),
        B::Icons => (t("manage.addons.catalog.badge_icons"), I::Sparkles),
        B::Glyphs => (
            t("manage.addons.catalog.badge_glyphs"),
            I::SlidersHorizontal,
        ),
        B::Sounds => (t("manage.addons.catalog.badge_sounds"), I::Volume2),
        B::Extension => {
            return Pill::tonal(t("manage.addons.catalog.badge_extension"), Tone::Info)
                .icon(I::Puzzle);
        }
    };
    Pill::neutral(lbl).icon(icon)
}

pub(super) fn filter_meta(f: CatalogTargetFilter) -> (SharedString, I) {
    use CatalogTargetFilter as F;
    match f {
        F::All => (t("manage.addons.catalog.filter_all"), I::Layers),
        F::Desktop => (t("manage.addons.catalog.filter_desktop"), I::Monitor),
        F::BigPicture => (t("manage.addons.catalog.filter_bigpicture"), I::Gamepad2),
        F::Icons => (t("manage.addons.catalog.filter_icons"), I::Sparkles),
        F::Glyphs => (
            t("manage.addons.catalog.filter_glyphs"),
            I::SlidersHorizontal,
        ),
        F::Sounds => (t("manage.addons.catalog.filter_sounds"), I::Volume2),
        F::Extension => (t("manage.addons.catalog.filter_extension"), I::Puzzle),
    }
}

pub(super) fn sort_label(s: CatalogSort) -> SharedString {
    use CatalogSort as S;
    match s {
        S::Featured => t("manage.addons.catalog.sort_featured"),
        S::Downloads => t("manage.addons.catalog.sort_downloads"),
        S::Upvotes => t("manage.addons.catalog.sort_upvotes"),
        S::Name => t("manage.addons.catalog.sort_name"),
    }
}

/// Open preview/consent UI for `irori://addon/<id>` from the cached verified
/// catalog without silently installing.
pub fn open_addon_preview(addon_id: String, window: &mut Window, cx: &mut App) {
    open_listing(
        addon_id,
        cached_verified_catalog(cx),
        None,
        false,
        window,
        cx,
    );
}

fn open_listing(
    addon_id: String,
    catalog: Option<Arc<VerifiedCatalog>>,
    root: Option<RootPayload>,
    updating: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let width = clamped_modal_width(34.0, window);
    let pack_apply = irori_ui::hooks::pack_apply_callbacks(cx);
    window.open_dialog(cx, move |dialog, _, cx| {
        let entry = catalog
            .as_ref()
            .and_then(|c| c.payload.find_pack(&addon_id))
            .cloned();
        let crit = catalog.as_ref().zip(entry.as_ref()).and_then(|(c, e)| {
            irori_packs::find_critical_revocation(&e.id, &e.version, &c.payload.revoked).cloned()
        });
        let title = entry
            .as_ref()
            .map(|e| SharedString::from(e.name.clone()))
            .unwrap_or_else(|| t("manage.addons.catalog.preview_title"));
        let is_ext = entry
            .as_ref()
            .is_some_and(|e| e.kind == AddonKind::Extension);
        let icon = if is_ext { I::Puzzle } else { I::Palette };
        let tone = if crit.is_some() {
            Tone::Danger
        } else {
            Tone::Primary
        };
        let clbl = t("manage.addons.catalog.preview_close");
        let close = CapsuleBtn::ghost("addon-preview-close", clbl)
            .on_press(|_, w, cx| w.close_dialog(cx))
            .into_any_element();
        let (body, footer) = match entry {
            Some(e) => {
                let ctx = ActionCtx {
                    is_critical: crit.is_some(),
                    trial: current_trial_state(cx),
                    catalog: catalog.clone(),
                    trust_root: root.clone(),
                    pack_apply: pack_apply.clone(),
                    view: None,
                    in_dialog: true,
                    current: false,
                    updating,
                };
                let mut actions = vec![close];
                actions.extend(build_entry_actions(&e, ctx));
                (render_preview_body(&e, crit.as_ref(), cx), actions)
            }
            None => {
                let msg = t_args(
                    "manage.addons.catalog.preview_not_loaded",
                    &[("id", &addon_id)],
                );
                (muted_sm(msg, cx).into_any_element(), vec![close])
            }
        };
        let hdr = modal_title_with_icon(icon, tone, title, cx);
        let shell = ModalShell::new(body).footer_actions(footer);
        dialog.title(hdr).w(width).child(shell)
    });
}
