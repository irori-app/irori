//! Live GPUI bridge for unified declarative extension surfaces, wiring
//! bounded `LruImageCache` art, `irori-rich-text` Markdown, live game cards,
//! and stateful modal presentation (`dialog`/`wizard`/`sheet`/`overlay`).

#[path = "surface_bridge_map.rs"]
mod map;

pub use map::{surface_node_to_ui, surface_to_ui_spec};

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, SharedString,
    Styled as _, Window, div,
};
use irori_core::{GameId, Runner};
use irori_extensions::ui_slot::surface::{DialogWidth, ExtSurface, SurfaceFrame};
use irori_ui::components::ext_slot::surface::{
    ExtGameResolverFn, ExtImageResolverFn, ExtRichRendererFn, ExtSurfaceActionFn, ExtSurfaceEvent,
    ExtSurfaceRenderCtx, render_ext_surface,
};
use irori_ui::components::{ModalShellSpec, art_img, art_img_path, open_modal_shell};
use irori_ui::models;

/// Build an [`ExtSurfaceRenderCtx`] wired to Irori's bounded `LruImageCache`
/// art pipeline, `irori-rich-text` Markdown renderer, and live library index.
///
/// `resolved_assets` maps validated `ext-asset:<rel>` URIs to pre-verified
/// filesystem paths prepared off the UI thread (zero `std::fs` on UI thread).
pub fn build_surface_render_ctx(
    resolved_assets: HashMap<String, PathBuf>,
    toggled_disclosures: BTreeSet<String>,
    active_tabs: BTreeMap<String, String>,
    on_event: Option<ExtSurfaceActionFn>,
) -> ExtSurfaceRenderCtx {
    let assets = Rc::new(resolved_assets);
    let resolve_image: ExtImageResolverFn = Rc::new(move |src: &str, cx: &mut App| {
        if let Some(key) = src.strip_prefix("game-art:") {
            return resolve_game_art(key, false, cx);
        }
        if let Some(key) = src.strip_prefix("game-hero:") {
            return resolve_game_art(key, true, cx);
        }
        if let Some(path) = assets.get(src) {
            return art_img_path(path, 360, true, cx);
        }
        if src.starts_with("https://") {
            return art_img(src, 360, true, cx);
        }
        None
    });
    let resolve_game: ExtGameResolverFn = Rc::new(|key: &str, cx: &mut App| {
        let (store, app_name) = key.split_once(':')?;
        let id = GameId::new(Runner::from_id(store)?, app_name);
        let lib = models(cx).library.read(cx);
        let game = lib.snapshot.get(&id)?.clone();
        if game.store_hidden || lib.user.hidden.contains(key) {
            return None;
        }
        let img = game.cover_art().and_then(|u| art_img(u, 220, false, cx));
        Some((SharedString::from(game.title.clone()), img))
    });
    let render_rich: ExtRichRendererFn = Rc::new(|id: &str, markdown: &str, _cx: &mut App| {
        irori_ui_dialogs::rich_text::rich_text_keyed(id.to_owned(), markdown)
    });
    ExtSurfaceRenderCtx {
        resolve_image: Some(resolve_image),
        render_rich: Some(render_rich),
        resolve_game: Some(resolve_game),
        on_event,
        toggled_disclosures,
        active_tabs,
    }
}

fn resolve_game_art(key: &str, hero: bool, cx: &mut App) -> Option<gpui_kit::Img> {
    let (store, app_name) = key.split_once(':')?;
    let id = GameId::new(Runner::from_id(store)?, app_name);
    let lib = models(cx).library.read(cx);
    let game = lib.snapshot.get(&id)?.clone();
    if game.store_hidden || lib.user.hidden.contains(key) {
        return None;
    }
    let url = if hero {
        game.hero_art()
    } else {
        game.cover_art()
    }?;
    art_img(url, if hero { 640 } else { 240 }, false, cx)
}

/// Stateful GPUI view hosting a live validated [`SurfaceFrame`].
pub struct ExtSurfaceView {
    pub frame: SurfaceFrame,
    resolved_assets: HashMap<String, PathBuf>,
    toggled_disclosures: BTreeSet<String>,
    active_tabs: BTreeMap<String, String>,
    on_event: Option<ExtSurfaceActionFn>,
}

impl ExtSurfaceView {
    pub fn new(
        frame: SurfaceFrame,
        resolved_assets: HashMap<String, PathBuf>,
        on_event: Option<ExtSurfaceActionFn>,
    ) -> Self {
        Self {
            frame,
            resolved_assets,
            toggled_disclosures: BTreeSet::new(),
            active_tabs: BTreeMap::new(),
            on_event,
        }
    }

    pub fn update_frame(&mut self, next: SurfaceFrame, cx: &mut Context<Self>) {
        self.frame = next;
        cx.notify();
    }
}

impl Render for ExtSurfaceView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let weak = cx.entity().downgrade();
        let outer = self.on_event.clone();
        let on_event: ExtSurfaceActionFn = Rc::new(move |ev, w, cx| {
            match &ev {
                ExtSurfaceEvent::DisclosureToggled { node_id } => {
                    if let Some(ent) = weak.upgrade() {
                        let nid = node_id.clone();
                        ent.update(cx, |this, cx| {
                            if !this.toggled_disclosures.remove(&nid) {
                                this.toggled_disclosures.insert(nid);
                            }
                            cx.notify();
                        });
                    }
                }
                ExtSurfaceEvent::TabSelected { node_id, tab_id } => {
                    if let Some(ent) = weak.upgrade() {
                        let (nid, tid) = (node_id.clone(), tab_id.clone());
                        ent.update(cx, |this, cx| {
                            this.active_tabs.insert(nid, tid);
                            cx.notify();
                        });
                    }
                }
                ExtSurfaceEvent::DismissOverlay(_) => w.close_dialog(cx),
                _ => {}
            }
            if let Some(cb) = &outer {
                cb(ev, w, cx);
            }
        });
        let spec = surface_to_ui_spec(&self.frame.surface);
        let rctx = build_surface_render_ctx(
            self.resolved_assets.clone(),
            self.toggled_disclosures.clone(),
            self.active_tabs.clone(),
            Some(on_event),
        );
        div().w_full().child(render_ext_surface(&spec, &rctx, cx))
    }
}

/// Mount a validated `dialog`, `wizard`, `sheet`, or `overlay` surface inside
/// Irori's standard scrollable [`open_modal_shell`].
pub fn open_surface_modal(
    frame: SurfaceFrame,
    resolved_assets: HashMap<String, PathBuf>,
    on_event: Option<ExtSurfaceActionFn>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<ExtSurfaceView> {
    let (title, width_rems) = match &frame.surface {
        ExtSurface::Dialog { title, width, .. } => (
            title.clone(),
            match width {
                DialogWidth::Narrow => 30.0,
                DialogWidth::Normal => 42.0,
                DialogWidth::Wide => 56.0,
            },
        ),
        ExtSurface::Wizard { title, .. } => (title.clone(), 48.0),
        ExtSurface::Sheet { title, .. } => (title.clone(), 44.0),
        ExtSurface::Page { title, .. } => (title.clone(), 58.0),
        ExtSurface::Widget { .. } | ExtSurface::Overlay { .. } => (String::new(), 38.0),
    };
    let view = cx.new(|_| ExtSurfaceView::new(frame, resolved_assets, on_event));
    let body = view.clone();
    open_modal_shell(
        ModalShellSpec {
            title: title.into(),
            width_rems,
            scroll: Some(("ext-surface-modal-scroll".into(), 36.0)),
            ..Default::default()
        },
        Rc::new(move |_, _| body.clone().into_any_element()),
        None,
        window,
        cx,
    );
    view
}
