//! Non-interactive preview of the focused Home shelf rendered beside the
//! Quick Access drawer.

use std::sync::Arc;

use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    Styled as _, Window, div, rems,
};
use irori_core::GameInfo;
use irori_ui::components::{ArtImage, art_image_cover, physical_width, program_icon_img};

use crate::Colors;
use crate::animated_art::{BpTileArt, render_bp_tile_art};
use crate::layout::Metrics;
use crate::theme::CoverShape;
use crate::theme::cover_aspect::{auto_strip_tile_size, wide_art_is_cut};

/// Inputs for [`render_menu_context`].
pub struct MenuContextProps<'a> {
    pub title: &'a str,
    pub game: &'a GameInfo,
    pub games: &'a [Arc<GameInfo>],
    pub col: usize,
    pub meta: SharedString,
    pub shape: CoverShape,
    pub auto_dims: (f32, Option<f32>),
    pub base_tile: f32,
    pub left: f32,
    pub c: Colors,
    pub m: Metrics,
}

/// Render the non-interactive shelf preview beside Quick Access, preserving
/// each cover's aspect ratio and displaying wide art whole when fixed cells
/// would otherwise crop it.
pub fn render_menu_context(
    props: MenuContextProps<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let MenuContextProps {
        title,
        game,
        games,
        col,
        meta,
        shape,
        auto_dims: (auto_width, auto_ratio),
        base_tile,
        left,
        c,
        m,
    } = props;
    let c = c.console_panel(cx);
    // Reuse the shelf's console aspect for Original. For explicit formats,
    // keep the same art area without exceeding the available strip width.
    let (width, ratio) = match auto_ratio {
        Some(ratio) => (auto_width.min(m.width - left), ratio),
        None => auto_strip_tile_size(base_tile, shape.ratio(), m.width - left),
    };
    let height = width * ratio;
    let px_size = (
        physical_width(rems(width), window),
        physical_width(rems(height), window),
    );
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
            let whole = shape == CoverShape::Landscape
                && wide_art_is_cut(
                    g.wide_cover_art()
                        .and_then(|url| irori_ui::art::cached_aspect(url, cx)),
                    ratio,
                );
            let art = render_bp_tile_art(
                BpTileArt {
                    image,
                    art_url,
                    px_size,
                    active_anim: index == 0,
                    dim: false,
                    contain: false,
                    ambient_bg: None,
                    icon,
                    title: &g.title,
                    dims: (rems(width), ratio),
                    whole,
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
        .into_any_element()
}
