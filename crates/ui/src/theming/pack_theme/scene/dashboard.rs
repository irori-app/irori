//! Desktop panel overrides resolve once per `(pack_rev, settings_rev, widgets)`
//! key using a strong `Arc<Panel>` cache and monotonic revision IDs (preventing
//! `Weak<Panel>` immediate expiration and `Arc::as_ptr` ABA reuse in keyed state).

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce, Window,
    div,
};
use irori_core::GameInfo;
use irori_packs::desktop::Inheritance as _;
use irori_settings_schema::settings::widgets::{Panel, Zone};

static NEXT_RESOLVED_REV: AtomicU64 = AtomicU64::new(1);

#[derive(Default)]
struct ResolvedDashboardCache {
    pack_rev: u64,
    settings_rev: u64,
    local_ptr: usize,
    theme_ptr: usize,
    resolved_rev: u64,
    panel: Option<Arc<Panel>>,
}

impl ResolvedDashboardCache {
    fn resolve(
        &mut self,
        pack_rev: u64,
        settings_rev: u64,
        local: Option<&Arc<Panel>>,
        theme: Option<&Arc<Panel>>,
    ) -> Option<(Arc<Panel>, u64)> {
        let local_ptr = local.map_or(0, |p| Arc::as_ptr(p) as usize);
        let theme_ptr = theme.map_or(0, |p| Arc::as_ptr(p) as usize);
        if self.pack_rev == pack_rev
            && self.settings_rev == settings_rev
            && self.local_ptr == local_ptr
            && self.theme_ptr == theme_ptr
            && self.resolved_rev != 0
        {
            return self
                .panel
                .as_ref()
                .map(|p| (Arc::clone(p), self.resolved_rev));
        }

        let base = if let Some(p) = local
            && p.base.is_none()
        {
            Some(Arc::clone(p))
        } else {
            match (local, theme) {
                (Some(l), Some(t)) => Panel::resolve(Some(l), Some(t)),
                (None, Some(t)) => Some(Arc::clone(t)),
                _ => None,
            }
        };

        let final_panel = base.map(|source| {
            if source
                .desk
                .stage
                .as_deref()
                .is_none_or(|s| s.links.is_empty())
            {
                source
            } else {
                let mut view = source.as_ref().clone();
                view.expand_links();
                Arc::new(view)
            }
        });

        let rev = NEXT_RESOLVED_REV.fetch_add(1, Ordering::Relaxed);
        self.pack_rev = pack_rev;
        self.settings_rev = settings_rev;
        self.local_ptr = local_ptr;
        self.theme_ptr = theme_ptr;
        self.resolved_rev = rev;
        self.panel = final_panel.clone();
        final_panel.map(|p| (p, rev))
    }

    fn clear(&mut self) {
        self.panel = None;
        self.resolved_rev = 0;
        self.local_ptr = 0;
        self.theme_ptr = 0;
    }
}

thread_local! {
    static DASHBOARD_CACHE: RefCell<ResolvedDashboardCache> =
        RefCell::new(ResolvedDashboardCache::default());
}

/// Clear the cached resolved desktop dashboard (call on pack swap or tray hide).
pub(crate) fn clear_dashboard_cache() {
    DASHBOARD_CACHE.with_borrow_mut(ResolvedDashboardCache::clear);
}

/// Return the resolved desktop dashboard panel together with its monotonic
/// revision identifier (safe for `w.use_keyed_state`, immune to pointer ABA).
pub(crate) fn dashboard_with_rev(cx: &App) -> Option<(Arc<Panel>, u64)> {
    let models = cx.try_global::<crate::Models>()?;
    if crate::backend(cx).boot_guard.is_suppressed() {
        clear_dashboard_cache();
        return None;
    }
    let settings_model = models.settings.read(cx);
    let settings_rev = settings_model.app_revision;
    let local = settings_model.app.ui.library_widgets.as_ref();
    let theme = super::desktop("desktop.library", cx)
        .filter(|(_, p)| p.layout)
        .and_then(|(s, _)| s.widgets.as_ref());
    let pack_rev = super::super::pack_revision(cx);
    DASHBOARD_CACHE.with_borrow_mut(|cache| cache.resolve(pack_rev, settings_rev, local, theme))
}

pub fn dashboard(cx: &App) -> Option<Arc<Panel>> {
    dashboard_with_rev(cx).map(|(panel, _)| panel)
}

pub fn dashboard_revision(cx: &App) -> u64 {
    dashboard_with_rev(cx).map_or(0, |(_, rev)| rev)
}

#[derive(IntoElement)]
struct Mount(
    Arc<Panel>,
    u64,
    String,
    Zone,
    Option<Arc<GameInfo>>,
    crate::hooks::addons::PanelFn,
);

impl RenderOnce for Mount {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self(panel, rev, id, zone, game, render) = self;
        let p = w.use_keyed_state(
            gpui_kit::SharedString::from(format!("node-widgets-{rev}-{zone:?}")),
            cx,
            move |_, _| {
                let mut view = Panel {
                    desk: panel.desk.clone(),
                    rows: panel.rows,
                    ..Default::default()
                };
                for t in panel
                    .tiles
                    .iter()
                    .filter(|t| t.mount() == id && t.layout.zone == zone)
                {
                    let mut t = t.clone();
                    if let Some(b) = t.parts.first_mut().and_then(|p| p.binding.as_mut()) {
                        b.mount.clear()
                    }
                    view.tiles.push(t)
                }
                (panel, Arc::new(view))
            },
        );
        let view = p.read(cx).1.clone();
        render((view, zone, game), w, cx)
    }
}

pub fn mounted(
    id: &str,
    game: Option<&Arc<GameInfo>>,
    game_page: bool,
    cx: &App,
) -> Option<AnyElement> {
    let (panel, rev) = dashboard_with_rev(cx)?;
    let z = if game_page { Zone::Game } else { Zone::Top };
    if !panel
        .tiles
        .iter()
        .any(|t| t.layout.zone == z && t.mount() == id)
    {
        return None;
    }
    let render = crate::hooks::addons::hook(cx, |h| h.widget_panel)?;
    Some(
        div()
            .id(format!("mounted-{id}"))
            .child(Mount(panel, rev, id.into(), z, game.cloned(), render))
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strong_arc_cache_reuses_identical_pointer_and_invalidates_on_revision_change() {
        let mut cache = ResolvedDashboardCache::default();
        let theme = Arc::new(Panel::default());
        let (first, rev1) = cache.resolve(1, 1, None, Some(&theme)).unwrap();
        let first_ptr = Arc::as_ptr(&first);
        // Drop `first` completely so a Weak-based cache would have expired here.
        drop(first);

        let (second, rev2) = cache.resolve(1, 1, None, Some(&theme)).unwrap();
        assert_eq!(Arc::as_ptr(&second), first_ptr);
        assert_eq!(rev1, rev2);

        // Advancing pack_rev or settings_rev must invalidate and assign a strictly newer monotonic rev.
        let (third, rev3) = cache.resolve(2, 1, None, Some(&theme)).unwrap();
        assert!(rev3 > rev2);
        drop(third);

        cache.clear();
        let (_, rev4) = cache.resolve(2, 1, None, Some(&theme)).unwrap();
        assert!(rev4 > rev3);
    }
}
