//! Keep installed management usable without loading the community feed.
use super::*;
use irori_packs::{AddonKind, InstalledAddonRef};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum ManageAddonsTab {
    #[default]
    Installed,
    Catalog,
    Updates,
}

impl ManageAddonsTab {
    fn index(self) -> usize {
        match self {
            Self::Catalog => 1,
            Self::Installed => 0,
            Self::Updates => 2,
        }
    }

    fn from_index(ix: usize) -> Self {
        match ix {
            1 => Self::Catalog,
            2 => Self::Updates,
            _ => Self::Installed,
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
    subscriptions: Vec<Subscription>,
}

struct LastCheck(std::time::Instant);
impl gpui_kit::Global for LastCheck {}

fn check_due(cx: &mut App) -> bool {
    if cx
        .try_global::<LastCheck>()
        .is_some_and(|t| t.0.elapsed().as_secs() < 86_400)
    {
        return false;
    }
    cx.set_global(LastCheck(std::time::Instant::now()));
    true
}

impl ManageAddonsHubView {
    fn new(pack_apply: PackApplyCallbacks, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let parent = cx.entity().downgrade();
        let installed = cx.new(|cx| {
            let mut list = crate::AddonsView::new(window, cx);
            list.browse = Some(Rc::new(move |query, tab, w, cx| {
                let parent = parent.clone();
                w.defer(cx, move |w, cx| {
                    if let Some(hub) = parent.upgrade() {
                        hub.update(cx, |s, cx| {
                            s.select_tab(ManageAddonsTab::Catalog, w, cx);
                            if let Some(cat) = &s.catalog {
                                cat.update(cx, |view, cx| {
                                    view.state.target = if tab == crate::model::AddonsTab::All {
                                        CatalogTargetFilter::All
                                    } else {
                                        CatalogTargetFilter::Extension
                                    };
                                    view.search_open = !query.is_empty();
                                    view.state.query.clone_from(&query);
                                    if let Some(input) = &view.search_input {
                                        input.update(cx, |st, cx| st.set_value(query, w, cx));
                                    }
                                    view.scroll.as_ref().set_offset(Default::default());
                                    cx.notify();
                                });
                            }
                        });
                    }
                });
            }));
            list
        });
        // No timer or background service. Check only on entering Addons,
        // after inventory is ready, and only for catalog-managed profiles.
        let watch = cx.observe_in(&installed, window, |hub, list, w, cx| {
            let list = list.read(cx);
            if list.loading || list.snapshot.suppressed || hub.catalog.is_some() {
                return;
            }
            let remote = list.snapshot.extensions.iter().any(|e| {
                e.grant
                    .as_ref()
                    .is_some_and(|g| g.catalog_zip_sha256.is_some())
            });
            if remote
                && !crate::trial_bar::catalog_offline()
                && irori_ui::backend(cx).running_games().is_empty()
                && check_due(cx)
            {
                hub.load_catalog(w, cx);
                cx.notify();
            }
        });
        Self {
            active_tab: ManageAddonsTab::Installed,
            pack_apply,
            installed,
            catalog: None,
            lang: LanguageStamp::new(),
            subscriptions: vec![watch],
        }
    }

    fn load_catalog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let apply = self.pack_apply.clone();
        let view =
            cx.new(|_| CatalogBrowserView::new(CatalogState::default()).with_pack_apply(apply));
        view.update(cx, |cat, cx| {
            let sub = cx.observe(&self.installed, |cat, local, cx| {
                let Some(items) = inventory(local.read(cx)) else {
                    return;
                };
                if cat.state.sync_installed(&items) {
                    cx.notify();
                }
            });
            cat._subscriptions.push(sub);
            cat.installed = Some(self.installed.downgrade());
            cat.refresh_catalog(window, cx);
        });
        // Search and hover also notify the browser. The tab strip only
        // depends on the count, and never needs to re-scan the inventory.
        let mut previous = view.read(cx).state.update_count();
        let watch = cx.observe(&view, move |_, catalog, cx| {
            let count = catalog.read(cx).state.update_count();
            if count != previous {
                previous = count;
                cx.notify();
            }
        });
        self.subscriptions.push(watch);
        self.catalog = Some(view);
    }

    fn select_tab(&mut self, next: ManageAddonsTab, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_tab == next {
            return;
        }
        self.active_tab = next;
        if next != ManageAddonsTab::Installed && self.catalog.is_none() {
            self.load_catalog(window, cx);
        }
        if let Some(view) = &self.catalog
            && next != ManageAddonsTab::Installed
        {
            view.update(cx, |cat, cx| {
                cat.state.show_updates(next == ManageAddonsTab::Updates);
                cat.scroll.as_ref().set_offset(Default::default());
                cx.notify();
            });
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
        let count = self
            .catalog
            .as_ref()
            .map_or(0, |v| v.read(cx).state.update_count());
        let tabs = CapsuleTabs::new("addons-manage-subtabs")
            .selected_index(self.active_tab.index())
            .children([
                CapsuleTab::new(t("manage.addons.tab.installed"))
                    .icon(I::Package)
                    .debug_selector("addons-tab-installed"),
                CapsuleTab::new(t("addons.lab.catalog"))
                    .icon(I::Globe)
                    .debug_selector("addons-tab-catalog"),
                CapsuleTab::new(t("manage.addons.tab.updates"))
                    .icon(I::RefreshCw)
                    .opt_badge((count > 0).then(|| format_int(count as u64).into()))
                    .debug_selector("addons-tab-updates"),
            ])
            .on_click(move |ix, window, cx| {
                let next = ManageAddonsTab::from_index(*ix);
                ent.update(cx, |this, cx| this.select_tab(next, window, cx));
            });

        let body: AnyElement = match self.active_tab {
            ManageAddonsTab::Installed => self.installed.clone().into_any_element(),
            ManageAddonsTab::Catalog | ManageAddonsTab::Updates => self
                .catalog
                .clone()
                .map(|c| {
                    div()
                        .id("addons-catalog-scroll")
                        .flex_1()
                        .w_full()
                        .h_full()
                        .min_w_0()
                        .min_h_0()
                        .px_5()
                        .pb_4()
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
            .child(
                div().flex_shrink_0().px_5().pt_3().child(
                    h_flex().w_full().flex_wrap().gap_2().child(tabs).children(
                        irori_ui::hooks::studio::hooks(cx)
                            .and_then(|h| h.open_gallery)
                            .map(|open| {
                                CapsuleBtn::outline("addons-gallery", t("addons.lab.market"))
                                    .debug("addons-gallery")
                                    .off(
                                        irori_ui::models::viewer_mode(cx)
                                            || irori_ui::backend(cx).boot_guard.is_suppressed(),
                                    )
                                    .on_press(move |_, w, cx| open(w, cx))
                            }),
                    ),
                ),
            )
            .child(body)
    }
}

/// Build the Extensions & Catalog tab embedded in `Stores & Accounts`.
pub(crate) fn extensions_manage_tab_handle(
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

pub(super) fn inventory(view: &crate::AddonsView) -> Option<Vec<InstalledAddonRef>> {
    if view.loading {
        return None;
    }
    let snap = view.snapshot();
    let packs = snap.packs.iter().map(|p| InstalledAddonRef {
        id: p.manifest.id.clone(),
        version: p.manifest.version.clone(),
        kind: AddonKind::Pack,
    });
    let extensions = snap
        .extensions
        .iter()
        .filter(|e| !e.bundle_dir.as_os_str().is_empty())
        .map(|e| InstalledAddonRef {
            id: e.manifest.id.clone(),
            version: e.manifest.version.clone(),
            kind: AddonKind::Extension,
        });
    Some(packs.chain(extensions).collect())
}

#[cfg(test)]
#[path = "catalog_hub_tests.rs"]
mod hub_tests;
