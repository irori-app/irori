//! Desktop panel overrides resolve once per pair of immutable documents.
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce, Window,
    div,
};
use irori_core::GameInfo;
use irori_packs::desktop::Inheritance as _;
use irori_settings_schema::settings::widgets::{Panel, Zone};
use std::{
    cell::RefCell,
    sync::{Arc, Weak},
};
type Cache = (Weak<Panel>, Weak<Panel>, Weak<Panel>);
thread_local! {static LAST:RefCell<Cache>=RefCell::new(Cache::default());}
pub fn dashboard(cx: &App) -> Option<Arc<Panel>> {
    let source = dashboard_document(cx)?;
    if source
        .desk
        .stage
        .as_deref()
        .is_none_or(|s| s.links.is_empty())
    {
        return Some(source);
    }
    // Link only resolved panels. Never save expanded parts into a user's project.
    thread_local! {static EXPANDED:RefCell<(Weak<Panel>,Weak<Panel>)>=RefCell::new(Default::default());}
    Some(EXPANDED.with_borrow_mut(|cache| {
        let key = Arc::downgrade(&source);
        if cache.0.ptr_eq(&key)
            && let Some(view) = cache.1.upgrade()
        {
            return view;
        }
        let mut view = source.as_ref().clone();
        view.expand_links();
        let result = Arc::new(view);
        *cache = (key, Arc::downgrade(&result));
        result
    }))
}

fn dashboard_document(cx: &App) -> Option<Arc<Panel>> {
    let settings = &cx.try_global::<crate::Models>()?.settings.read(cx).app.ui;
    if crate::backend(cx).boot_guard.is_suppressed() {
        return None;
    }
    let local = settings.library_widgets.as_ref();
    if let Some(p) = local
        && p.base.is_none()
    {
        return Some(p.clone());
    }
    let theme = super::desktop("desktop.library", cx)
        .filter(|(_, p)| p.layout)?
        .0
        .widgets
        .as_ref()?;
    let Some(local) = local else {
        return Some(theme.clone());
    };
    LAST.with_borrow_mut(|cache| {
        let a = Arc::downgrade(local);
        let b = Arc::downgrade(theme);
        if cache.0.ptr_eq(&a)
            && cache.1.ptr_eq(&b)
            && let Some(p) = cache.2.upgrade()
        {
            return Some(p);
        }
        let result = Panel::resolve(Some(local), Some(theme))?;
        *cache = (a, b, Arc::downgrade(&result));
        Some(result)
    })
}
#[derive(IntoElement)]
struct Mount(
    Arc<Panel>,
    String,
    Zone,
    Option<Arc<GameInfo>>,
    crate::hooks::addons::PanelFn,
);
impl RenderOnce for Mount {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self(panel, id, zone, game, render) = self;
        let p = w.use_keyed_state(
            ("node-widgets", Arc::as_ptr(&panel) as usize),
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
    let panel = dashboard(cx)?;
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
            .child(Mount(panel, id.into(), z, game.cloned(), render))
            .into_any_element(),
    )
}
