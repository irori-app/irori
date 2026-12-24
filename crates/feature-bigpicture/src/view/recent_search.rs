//! Recent search history persistence and 1-click chip strip for Big Picture
//! Home and Library searches.

use std::rc::Rc;

use gpui_kit::{AnyElement, App, Context};
use irori_ui_bigpicture::osk_deck::render_recent_search_strip;

use super::{BigPictureView, Colors};

impl BigPictureView {
    /// Persist a non-empty Big Picture search query into `BigPicturePrefs::recent_searches`.
    pub(super) fn record_recent_search(&self, query: &str, cx: &App) {
        let trimmed = query.trim();
        if trimmed.chars().count() < 2 {
            return;
        }
        let owned = trimmed.to_owned();
        let b = irori_ui::backend(cx);
        irori_ui::state::run_infallible(cx, async move {
            b.settings.update_app(|s| {
                s.big_picture.record_recent_search(&owned);
            });
        })
        .detach();
    }

    pub(super) fn clear_recent_searches(&self, cx: &App) {
        let b = irori_ui::backend(cx);
        irori_ui::state::run_infallible(cx, async move {
            b.settings.update_app(|s| {
                s.big_picture.recent_searches.clear();
            });
        })
        .detach();
    }

    pub(super) fn apply_recent_search_term(
        &mut self,
        for_home: bool,
        term: String,
        window: &mut gpui_kit::Window,
        cx: &mut Context<Self>,
    ) {
        if for_home {
            self.home_search
                .input
                .update(cx, |s, cx| s.set_value(term, window, cx));
            self.sync_home_search(cx);
        } else {
            self.library
                .search
                .update(cx, |s, cx| s.set_value(term, window, cx));
            self.refresh(cx);
        }
        self.after_focus_change(cx);
    }

    /// Render 1-click recent search chips + `Clear` when a search field is empty.
    pub(super) fn render_recent_search_chips(
        &self,
        for_home: bool,
        focused_ix: Option<usize>,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let recents = irori_ui::models(cx)
            .settings
            .read(cx)
            .app
            .big_picture
            .recent_searches
            .clone();
        let weak_sel = cx.weak_entity();
        let weak_clr = cx.weak_entity();
        render_recent_search_strip(
            &recents,
            if for_home { "home" } else { "lib" },
            focused_ix,
            c,
            Rc::new(move |term, window, cx| {
                if let Err(err) = weak_sel.update(cx, |this, cx| {
                    this.apply_recent_search_term(for_home, term, window, cx);
                }) {
                    tracing::debug!(?err, "recent search click after view drop");
                }
            }),
            Rc::new(move |_, cx| {
                if let Err(err) = weak_clr.update(cx, |this, cx| {
                    this.clear_recent_searches(cx);
                    cx.notify();
                }) {
                    tracing::debug!(?err, "recent search clear after view drop");
                }
            }),
        )
    }
}
