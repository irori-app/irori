//! A non-interactive view of the focused Home shelf beside Quick Access.
//! Reuse the current collection and bounded image cache, including search results.
use super::{BigPictureView, Colors, Overlay, Tab};
use crate::layout::Metrics;
use crate::theme::cover_aspect::auto_strip_tile_size;
use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _,
    Window, div, rems,
};
use irori_ui::components::{ArtImage, art_image_cover, physical_width, program_icon_img};
use irori_ui_bigpicture::animated_art::{BpTileArt, render_bp_tile_art};
use irori_ui_bigpicture::row_helpers::BP_DRAWER_WIDTH;

impl BigPictureView {
    pub(super) fn menu_context(
        &self,
        c: Colors,
        m: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.tab != Tab::Home
            || !matches!(self.overlay, Some(Overlay::Menu { .. }))
            || m.width < BP_DRAWER_WIDTH + 19.0
            || m.height < 26.0
        {
            return None;
        }
        let (row, col) = self.home_focused()?;
        let games = self.home_games(row);
        let game = games.get(col)?;
        let title = self.home_search_row_title()?;
        let c = c.console_panel(cx);
        let left = (BP_DRAWER_WIDTH + 2.5).max(m.width * 0.435);
        let shape = self.look.theme().covers.shape;
        let base = (m.height * 0.186).min(10.);
        // Reuse the shelf's console aspect for Original. For explicit formats,
        // keep the same art area without exceeding the available strip width.
        let (auto_width, auto_ratio) = self.row_cover_dims(row, base, shape, m, cx);
        let (width, ratio) = match auto_ratio {
            Some(ratio) => (auto_width.min(m.width - left), ratio),
            None => auto_strip_tile_size(base, shape.ratio(), m.width - left),
        };
        let height = width * ratio;
        let px_size = (
            physical_width(rems(width), window),
            physical_width(rems(height), window),
        );
        let meta = Self::meta_line(game, Self::game_state(game, cx), true, cx);
        let visible = ((m.width - left) / (width + 1.)).ceil() as usize;
        let tiles = games
            .iter()
            .cycle()
            .skip(col)
            .take(visible.min(games.len()).min(10))
            .enumerate()
            .map(|(index, g)| {
                let art_url = shape.art(g);
                let image = art_url.map_or(ArtImage::Missing, |url| {
                    art_image_cover(url, px_size.0, px_size.1, false, cx)
                });
                let icon = matches!(image, ArtImage::Missing)
                    .then(|| program_icon_img(g, rems(width), ratio, window, cx))
                    .flatten();
                let art = render_bp_tile_art(
                    BpTileArt {
                        image,
                        art_url,
                        px_size,
                        active_anim: index == 0,
                        dim: false,
                        icon,
                        title: &g.title,
                        dims: (rems(width), ratio),
                        whole: shape == crate::theme::CoverShape::Landscape
                            && super::tile::wide_art_is_cut(g, ratio, cx),
                    },
                    c,
                    cx,
                );
                div()
                    .debug_selector(|| format!("bp-menu-cover-{index}"))
                    .relative()
                    .flex_shrink_0()
                    .w(rems(width))
                    .h(rems(height))
                    .overflow_hidden()
                    .rounded(c.radius_lg)
                    .bg(c.muted)
                    .border_2()
                    .border_color(if index == 0 { c.primary } else { c.border })
                    .child(art)
            });
        Some(
            v_flex()
                .size_full()
                .justify_end()
                .overflow_hidden()
                .pl(rems(left))
                .pb(rems(2.4))
                .child(
                    div()
                        .truncate()
                        .text_sm()
                        .font_bold()
                        .text_color(c.primary)
                        .child(title.to_uppercase()),
                )
                .child(
                    div()
                        .w_full()
                        .pr_6()
                        .truncate()
                        .font_extrabold()
                        .text_size(rems(if m.compact { 2.1 } else { 3.55 }))
                        .child(game.title.clone()),
                )
                .child(
                    div()
                        .truncate()
                        .pr_5()
                        .text_base()
                        .font_semibold()
                        .child(meta),
                )
                .child(
                    h_flex()
                        .mt(rems(if m.compact { 1. } else { 2. }))
                        .gap_4()
                        .children(tiles),
                )
                .into_any_element(),
        )
    }
}
