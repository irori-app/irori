//! Signed community catalog browser, 1-click Quick Peek trigger,
//! `Stores & Accounts > Addons` hub, and advisory/critical revocation banners.

#[path = "catalog_render.rs"]
mod render_helpers;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName as I;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, AnyView, App, AppContext as _, Context, ElementId, Entity, FocusHandle,
    InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, rems,
};
use irori_packs::{AddonKind, CatalogEntryWithMetrics, RevocationSeverity, VerifiedCatalog};
use irori_ui::components::{
    CapsuleBtn, CapsuleBtnExt as _, CapsuleTab, CapsuleTabs, ModalShell, Pill, PillTone as Tone,
    card, card_grid_capped, card_grid_columns, clamped_modal_width, filter_toolbar_bar,
    icon_capsule, inline_empty_state, modal_title_with_icon, muted_sm, muted_xs, row_between,
    segmented_pill, segmented_track, status_banner, title_sm, with_grid_arrows,
};
use irori_ui::focus_zones::{grid_card_focus, sync_focus_handles};
use irori_ui::hooks::{CacheableTabHandle, PackApplyCallbacks};
use irori_ui::i18n::{LanguageStamp, format_int, language, t, t_args};
use irori_ui::surface::hairline;

use crate::state::catalog_state::{
    CatalogSort, CatalogState, CatalogStatus, CatalogTargetFilter, TrialBarState,
};
pub use crate::trial_bar::CatalogSourceConfig;
use crate::trial_bar::{
    CatalogRefreshOutcome, cached_verified_catalog, current_trial_state, ensure_runtime,
    fetch_and_verify_catalog, set_cached_verified_catalog,
};
use render_helpers::{
    ActionCtx, author_copy, build_entry_actions, filter_meta, render_badges_row,
    render_entry_header_strip, render_metrics_cluster, render_preview_body, revocation_copy,
    sort_label, status_banner_spec,
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum ManageAddonsTab {
    #[default]
    Installed,
    Catalog,
}

impl ManageAddonsTab {
    fn index(self) -> usize {
        match self {
            Self::Installed => 0,
            Self::Catalog => 1,
        }
    }

    fn from_index(ix: usize) -> Self {
        if ix == 1 {
            Self::Catalog
        } else {
            Self::Installed
        }
    }
}

/// Unified `Stores & Accounts > Addons` hub hosting installed packs/extensions
/// alongside the signed Community Catalog browser (lazily initialized on first
/// switch to the Catalog sub-tab).
struct ManageAddonsHubView {
    active_tab: ManageAddonsTab,
    pack_apply: PackApplyCallbacks,
    installed: Entity<crate::AddonsView>,
    catalog: Option<Entity<CatalogBrowserView>>,
    lang: LanguageStamp,
}

impl ManageAddonsHubView {
    fn new(pack_apply: PackApplyCallbacks, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let installed = cx.new(|cx| crate::AddonsView::new(window, cx));
        Self {
            active_tab: ManageAddonsTab::Installed,
            pack_apply,
            installed,
            catalog: None,
            lang: LanguageStamp::new(),
        }
    }

    fn select_tab(&mut self, next: ManageAddonsTab, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_tab == next {
            return;
        }
        self.active_tab = next;
        if next == ManageAddonsTab::Catalog && self.catalog.is_none() {
            let apply = self.pack_apply.clone();
            let view =
                cx.new(|_| CatalogBrowserView::new(CatalogState::default()).with_pack_apply(apply));
            view.update(cx, |cat, cx| cat.refresh_catalog(window, cx));
            self.catalog = Some(view);
        }
        cx.notify();
    }
}

impl Render for ManageAddonsHubView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.lang.changed() {
            cx.notify();
        }
        let ent = cx.entity().clone();
        let tabs = CapsuleTabs::new("addons-manage-subtabs")
            .selected_index(self.active_tab.index())
            .children([
                CapsuleTab::new(t("manage.addons.tab.installed"))
                    .icon(I::Package)
                    .debug_selector("addons-tab-installed"),
                CapsuleTab::new(t("manage.addons.tab.catalog"))
                    .icon(I::Globe)
                    .debug_selector("addons-tab-catalog"),
            ])
            .on_click(move |ix, window, cx| {
                let next = ManageAddonsTab::from_index(*ix);
                ent.update(cx, |this, cx| this.select_tab(next, window, cx));
            });

        let body: AnyElement = match self.active_tab {
            ManageAddonsTab::Installed => self.installed.clone().into_any_element(),
            ManageAddonsTab::Catalog => self
                .catalog
                .clone()
                .map(|c| {
                    div()
                        .id("addons-catalog-scroll")
                        .flex_1()
                        .min_w_0()
                        .min_h_0()
                        .overflow_y_scrollbar()
                        .px_5()
                        .pb_10()
                        .child(c)
                        .into_any_element()
                })
                .unwrap_or_else(|| self.installed.clone().into_any_element()),
        };

        v_flex()
            .id("addons-manage-hub")
            .debug_selector(|| "addons-manage-hub".into())
            .flex_1()
            .w_full()
            .min_w_0()
            .min_h_0()
            .h_full()
            .gap_3()
            .child(div().flex_shrink_0().px_5().pt_3().child(tabs))
            .child(body)
    }
}

/// Build the Extensions & Catalog tab embedded in `Stores & Accounts`.
pub fn extensions_manage_tab_handle(
    pack_apply: PackApplyCallbacks,
    window: &mut Window,
    cx: &mut App,
) -> CacheableTabHandle {
    let view: AnyView = cx
        .new(|cx| ManageAddonsHubView::new(pack_apply, window, cx))
        .into();
    CacheableTabHandle {
        view,
        clear_image_cache: Rc::new(|_, _| {}),
        render_hub_actions: Rc::new(|_, _| Vec::new()),
    }
}

/// GPUI view browsing signed community themes, packs, and extensions.
#[derive(Default)]
pub struct CatalogBrowserView {
    pub state: CatalogState,
    pack_apply: PackApplyCallbacks,
    source: CatalogSourceConfig,
    verified_catalog: Option<Arc<VerifiedCatalog>>,
    search_input: Option<Entity<InputState>>,
    search_open: bool,
    grid_width: Rc<Cell<Pixels>>,
    card_focus_handles: Vec<FocusHandle>,
    lang_stamp: LanguageStamp,
    _subscriptions: Vec<Subscription>,
}

impl CatalogBrowserView {
    pub fn new(state: CatalogState) -> Self {
        Self {
            state,
            ..Self::default()
        }
    }

    pub fn with_pack_apply(mut self, pack_apply: PackApplyCallbacks) -> Self {
        self.pack_apply = pack_apply;
        self
    }

    pub fn with_source(mut self, source: CatalogSourceConfig) -> Self {
        self.source = source;
        self
    }

    pub fn with_verified_catalog(mut self, catalog: Arc<VerifiedCatalog>) -> Self {
        self.verified_catalog = Some(catalog);
        self
    }

    fn ensure_search_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.search_input.is_some() {
            return;
        }
        let init = self.state.query.clone();
        let input = cx.new(|cx| {
            let ph = t("manage.addons.catalog.search_placeholder");
            let mut st = InputState::new(window, cx).placeholder(ph);
            if !init.is_empty() {
                st.set_value(init, window, cx);
            }
            st
        });
        let sub = cx.subscribe_in(&input, window, |this, inp, ev, _, cx| {
            if !matches!(ev, InputEvent::Change) {
                return;
            }
            let next = inp.read(cx).value().to_string();
            if this.state.query != next {
                this.state.query = next;
                if this.state.query.is_empty() {
                    this.search_open = false;
                }
                cx.notify();
            }
        });
        self._subscriptions.push(sub);
        self.search_input = Some(input);
    }

    /// Refresh signed `catalog.json` + unsigned `metrics.json` off the UI thread.
    pub fn refresh_catalog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if irori_core::net::working_offline() || !cx.has_global::<irori_ui::state::AppState>() {
            self.state.set_offline();
            cx.notify();
            return;
        }
        self.state.status = CatalogStatus::Loading;
        cx.notify();
        let base = self.source.base_url.trim_end_matches('/').to_owned();
        let root = self.source.bootstrap_root.clone();
        let trust_root = root.clone();
        let state_dir = irori_core::Paths::get().state_dir();
        let packs = ensure_runtime(cx).packs.clone();
        let consent = Some(crate::ops::consent_store(&irori_ui::backend(cx)));
        let task = irori_ui::run(cx, async move {
            Ok(fetch_and_verify_catalog(&base, &state_dir, root, &packs, consent).await)
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let upd = this.update(cx, |s, cx| {
                match res {
                    Ok(CatalogRefreshOutcome::Verified(v, m, inst)) => {
                        s.state.apply_verified_catalog(&v, m.as_ref(), &inst);
                        s.verified_catalog = Some(Arc::clone(&v));
                        set_cached_verified_catalog(v, trust_root, cx);
                    }
                    Ok(CatalogRefreshOutcome::CatalogError(e)) => s.state.record_catalog_error(&e),
                    Ok(CatalogRefreshOutcome::FetchError(d)) => s.state.record_fetch_error(d),
                    Err(e) => s.state.record_fetch_error(format!("{e:#}")),
                }
                cx.notify();
            });
            if let Err(err) = upd {
                tracing::debug!("catalog view dropped before refresh: {err:#}");
            }
        })
        .detach();
    }

    fn render_toolbar(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let ent = cx.entity().clone();
        let has_any = !self.state.entries.is_empty();
        let tab_items = CatalogTargetFilter::ALL.into_iter().map(|f| {
            let n = self.state.count_for_filter(f);
            let b = (n > 0 && has_any).then(|| format_int(n as u64).into());
            let (lbl, icon) = filter_meta(f);
            let tab = CapsuleTab::new(lbl).icon(icon).opt_badge(b);
            tab.debug_selector(f.selector())
        });
        let tabs = CapsuleTabs::new("addons-catalog-targets")
            .selected_index(self.state.target.index())
            .children(tab_items)
            .on_click(move |ix, _, cx| {
                let next = CatalogTargetFilter::from_index(*ix);
                ent.update(cx, |s, cx| {
                    if s.state.target != next {
                        s.state.target = next;
                        cx.notify();
                    }
                });
            });
        let ref_ent = cx.entity().clone();
        let tip = t("manage.addons.catalog.refresh");
        let refresh = CapsuleBtn::icon_only("addons-catalog-refresh", I::RefreshCw, tip)
            .with_debug("addons-catalog-refresh")
            .busy(self.state.status.is_loading())
            .on_press(move |_, w, cx| ref_ent.update(cx, |s, cx| s.refresh_catalog(w, cx)));
        let (search, sort) = (self.render_search(window, cx), self.render_sort(cx));
        let right = h_flex()
            .flex_shrink_0()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .child(search)
            .child(sort)
            .child(refresh);
        let bar = filter_toolbar_bar(cx).justify_between();
        bar.child(tabs).child(right).into_any_element()
    }

    fn render_search(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let ent = cx.entity().clone();
        if !self.search_open && self.state.query.is_empty() {
            let tip = t("manage.addons.catalog.search_tooltip");
            let btn = CapsuleBtn::icon_only("addons-catalog-search-toggle", I::Search, tip)
                .with_debug("addons-catalog-search-toggle")
                .on_press(move |_, w, cx| {
                    ent.update(cx, |s, cx| {
                        s.search_open = true;
                        if let Some(i) = s.search_input.clone() {
                            i.update(cx, |st, cx| st.focus(w, cx));
                        }
                        cx.notify();
                    });
                });
            return btn.into_any_element();
        }
        let Some(inp) = self.search_input.as_ref() else {
            return div().into_any_element();
        };
        let field = icon_capsule(inp, I::Search, true, true, window, cx);
        div()
            .debug_selector(|| "addons-catalog-search-box".into())
            .w(rems(13.5))
            .min_w(rems(9.))
            .child(field)
            .into_any_element()
    }

    fn render_sort(&self, cx: &mut Context<Self>) -> AnyElement {
        let (primary, cur, ent) = (cx.theme().primary, self.state.sort, cx.entity().clone());
        let pills = CatalogSort::ALL.into_iter().map(|sort| {
            let (sel, ent) = (sort.selector(), ent.clone());
            segmented_pill(ElementId::Name(sel.into()), cur == sort, primary, cx)
                .debug_selector(move || sel.to_owned())
                .on_click(move |_, _, cx| {
                    ent.update(cx, |s, cx| {
                        if s.state.sort != sort {
                            s.state.sort = sort;
                            cx.notify();
                        }
                    });
                })
                .child(sort_label(sort))
        });
        segmented_track(cx)
            .debug_selector(|| "addons-catalog-sort".into())
            .children(pills)
            .into_any_element()
    }

    fn render_banners(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = Vec::new();
        for c in self.state.critical_revocations() {
            let id = ElementId::Name(format!("rev-critical-{}", c.addon.id).into());
            let msg = revocation_copy(true, &c.addon.id, &c.addon.version, &c.entry.reason);
            out.push(status_banner(
                id,
                I::ShieldAlert,
                Tone::Danger,
                msg,
                None,
                cx,
            ));
        }
        for a in self.state.advisory_revocations() {
            let (aid, ent) = (a.addon.id.clone(), cx.entity().clone());
            let tip = t("manage.addons.catalog.dismiss_banner");
            let dis = CapsuleBtn::icon_only("addons-catalog-dismiss-advisory", I::X, tip)
                .xs()
                .on_press(move |_, _, cx| {
                    ent.update(cx, |s, cx| {
                        s.state.dismiss_advisory(&aid);
                        cx.notify();
                    })
                });
            let id = ElementId::Name(format!("rev-advisory-{}", a.addon.id).into());
            let msg = revocation_copy(false, &a.addon.id, &a.addon.version, &a.entry.reason);
            out.push(status_banner(
                id,
                I::TriangleAlert,
                Tone::Warning,
                msg,
                Some(dis.into_any_element()),
                cx,
            ));
        }
        if let Some((id, icon, tone, msg)) = status_banner_spec(&self.state.status) {
            let ent = cx.entity().clone();
            let lbl = t("manage.addons.catalog.retry");
            let retry = CapsuleBtn::outline("catalog-status-retry", lbl)
                .xs()
                .with_icon(I::RefreshCw)
                .on_press(move |_, w, cx| ent.update(cx, |s, cx| s.refresh_catalog(w, cx)));
            let eid = ElementId::Name(id.into());
            out.push(status_banner(
                eid,
                icon,
                tone,
                msg,
                Some(retry.into_any_element()),
                cx,
            ));
        }
        out
    }

    fn render_card(
        &self,
        item: &CatalogEntryWithMetrics,
        focus: &FocusHandle,
        trial: &TrialBarState,
        locale: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (e, fg) = (&item.entry, cx.theme().foreground);
        let title = irori_packs::resolve_localized(&e.name, &e.l10n, locale, |l| l.name.as_deref());
        let desc = irori_packs::resolve_localized(&e.description, &e.l10n, locale, |l| {
            l.description.as_deref()
        });
        let rev = self.state.entry_revocation(e);
        let cat = self
            .verified_catalog
            .clone()
            .or_else(|| cached_verified_catalog(cx));
        let ctx = ActionCtx {
            is_critical: rev.is_some_and(|r| r.severity == RevocationSeverity::Critical),
            trial: trial.clone(),
            catalog: cat,
            trust_root: self.source.bootstrap_root.clone(),
            pack_apply: self.pack_apply.clone(),
            view: Some(cx.entity().clone()),
            in_dialog: false,
        };
        let actions = build_entry_actions(e, ctx);
        let a = e.author.trim();
        let author = (!a.is_empty()).then(|| muted_xs(author_copy(a), cx).min_w_0().truncate());
        let d_el = (!desc.trim().is_empty())
            .then(|| muted_xs(desc.to_owned(), cx).w_full().min_w_0().truncate());
        let ver = Pill::neutral(SharedString::from(e.version.clone())).mono();
        let t_el = title_sm(title.to_owned()).flex_1().min_w_0().text_color(fg);
        let trow = row_between().min_w_0().gap_2().child(t_el).child(ver);
        let head = v_flex()
            .w_full()
            .min_w_0()
            .gap_0p5()
            .child(trow)
            .children(author);
        let badges = render_badges_row(
            e,
            rev.is_some_and(|r| r.severity == RevocationSeverity::Advisory),
        );
        let strip = render_entry_header_strip(e, cx);
        let top = v_flex()
            .w_full()
            .min_w_0()
            .gap_2()
            .child(strip)
            .child(head)
            .children(d_el)
            .child(badges);
        let act = h_flex()
            .flex_shrink_0()
            .items_center()
            .gap_1p5()
            .children(actions);
        let metrics = render_metrics_cluster(item, cx);
        let frow = row_between().flex_wrap().gap_2().child(metrics).child(act);
        let foot = v_flex().w_full().gap_2().child(hairline(cx)).child(frow);
        let (cid, id) = (
            e.id.clone(),
            ElementId::Name(format!("catalog-card-{}", e.id).into()),
        );
        let el = card(cx)
            .id(id)
            .debug_selector(move || format!("catalog-card-{cid}"));
        let body = el
            .p_3p5()
            .gap_2p5()
            .justify_between()
            .child(top)
            .child(foot);
        grid_card_focus(body, focus).into_any_element()
    }
}

impl Render for CatalogBrowserView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.ensure_search_input(window, cx);
        if self.lang_stamp.changed()
            && let Some(inp) = self.search_input.clone()
        {
            let ph = t("manage.addons.catalog.search_placeholder");
            inp.update(cx, |st, cx| st.set_placeholder(ph, window, cx));
        }
        let live_trial = current_trial_state(cx);
        if live_trial != self.state.trial_bar {
            self.state.sync_trial_bar(live_trial.clone());
        }
        let locale = language();
        let visible: Vec<_> = self
            .state
            .visible_entries_for_locale(&locale)
            .into_iter()
            .cloned()
            .collect();
        sync_focus_handles(&mut self.card_focus_handles, visible.len(), false, cx);
        let (toolbar, banners) = (self.render_toolbar(window, cx), self.render_banners(cx));
        let body: AnyElement = if self.state.status.is_loading() && visible.is_empty() {
            let msg = t("manage.addons.catalog.loading");
            inline_empty_state(I::RefreshCw, msg, None, cx).into_any_element()
        } else if visible.is_empty() {
            let msg = if self.state.entries.is_empty() {
                t("manage.addons.catalog.empty_catalog")
            } else {
                t("manage.addons.catalog.empty_filtered")
            };
            inline_empty_state(I::Package, msg, None, cx).into_any_element()
        } else {
            let handles = self.card_focus_handles.clone();
            let cards: Vec<_> = visible
                .iter()
                .zip(handles.iter())
                .map(|(it, f)| self.render_card(it, f, &live_trial, &locale, cx))
                .collect();
            let cols = card_grid_columns(&self.grid_width, 18.5, 5, window);
            let grid = card_grid_capped(&self.grid_width, 18.5, 5, cards, window);
            with_grid_arrows(grid, handles, cols, true).into_any_element()
        };
        v_flex()
            .id("addons-catalog-browser")
            .debug_selector(|| "addons-catalog-browser".into())
            .w_full()
            .min_w_0()
            .gap_3()
            .child(toolbar)
            .children(banners)
            .child(body)
    }
}

/// Open preview/consent UI for `irori://addon/<id>` from the cached verified
/// catalog without silently installing.
pub fn open_addon_preview(addon_id: String, window: &mut Window, cx: &mut App) {
    let width = clamped_modal_width(34.0, window);
    let catalog = cached_verified_catalog(cx);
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
                    trust_root: None,
                    pack_apply: pack_apply.clone(),
                    view: None,
                    in_dialog: true,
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

#[cfg(test)]
#[path = "catalog_tests.rs"]
mod tests;
