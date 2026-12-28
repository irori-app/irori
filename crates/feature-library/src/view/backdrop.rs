//! Resolve a single background per frame. Static wallpaper suppresses both
//! the regular and focus-layout game artwork, including crossfade history.
use super::*;
use irori_ui::components::ArtBackdrop;

pub(super) struct Layers {
    pub(super) background: Option<AnyElement>,
    pub(super) focus: Option<ArtBackdrop>,
}

impl LibraryView {
    pub(super) fn backdrop_layers(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Layers {
        let paper = irori_ui::pack_theme::media::wallpaper(&self.ui_prefs, cx);
        let static_layer = paper.as_ref().and_then(|p| {
            let t = cx.theme();
            p.layer(
                t.background,
                &[t.foreground, t.muted_foreground],
                self.ui_prefs.library_background_strength.min(100) as f32 / 100.,
                window,
                cx,
            )
        });
        let focus_url = static_layer
            .is_none()
            .then(|| self.focus_backdrop_url(cx))
            .flatten();
        let backdrop_url = (static_layer.is_none() && self.layout != LibraryLayout::Focus)
            .then(|| self.backdrop_url(cx))
            .flatten();
        let active_backdrop = focus_url.as_deref().or(backdrop_url.as_deref());
        let prev_backdrop = self.backdrop_history.sync(active_backdrop, cx, |this, cx| {
            this.backdrop_history.clear_previous();
            cx.notify();
        });
        let apply_art = |mut art: irori_ui::components::ArtBackdrop| {
            if let Some(irori_ui::pack_theme::media::Wallpaper::Art { blur, dim }) = &paper {
                if let Some(blur) = blur {
                    art = art.blur(irori_ui::pack_theme::media::blur_level(*blur));
                }
                if let Some(dim) = dim {
                    art = art.dim(dim.clamp(0., 0.95));
                }
            }
            art
        };
        let focus_backdrop = self
            .render_focus_backdrop(focus_url, prev_backdrop.clone())
            .map(apply_art);
        self.frame.muted_ink = backdrop_url.as_deref().map(|url| {
            irori_ui::components::BackdropInk::of_library(&self.ui_prefs, Some(url), cx).muted
        });
        let backdrop = backdrop_url.map(|url| {
            let mut bd = apply_art(irori_ui::components::library_backdrop(
                &self.ui_prefs,
                Some(url),
            ))
            .previous(prev_backdrop)
            .image_cache(&self.images);
            if self.layout == LibraryLayout::List && paper.is_none() {
                let list_dim =
                    (self.ui_prefs.library_background_dim.min(100) as f32 / 100.).max(0.18);
                bd = bd.dim(list_dim);
            }
            bd
        });
        if backdrop.is_none() && focus_backdrop.is_none() {
            irori_ui::surface::set_backdrop_path(None, cx);
        }
        Layers {
            background: static_layer.or_else(|| backdrop.map(IntoElement::into_any_element)),
            focus: focus_backdrop,
        }
    }
}
