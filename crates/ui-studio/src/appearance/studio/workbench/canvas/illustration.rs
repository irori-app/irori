//! Artwork and native controls inside the non-interactive sample blocks.
use super::*;
use gpui_kit::{ObjectFit, StyledImage as _, img, rgb};
pub(in super::super) fn art(height: f32, index: usize, wide: bool) -> gpui_kit::Div {
    div()
        .relative()
        .w_full()
        .h(rems(height))
        .rounded_md()
        .overflow_hidden()
        .child(
            img(preview::sample(index).image(wide))
                .object_fit(ObjectFit::Cover)
                .size_full()
                .rounded_md(),
        )
}

pub(super) fn block(
    p: &Placed<'_>,
    scale: f32,
    panel: gpui_kit::Rgba,
    ws: &Workspace,
) -> gpui_kit::Div {
    // The title has its own block. Keep the image clear under the resize handles.
    // Cropping a cover should never replace it with a different source.
    let wide = if ws.surface.is_some_and(|s| s.id == "desktop.game") {
        p.kind != Kind::Cover
    } else {
        p.rect.width >= p.rect.height
    };
    let art = art(p.rect.height * scale, ws.demo_index(), wide);
    art.when(p.kind == Kind::Banner, |art| {
        // Match the native hero's tint, keeping layer geometry unchanged.
        use gpui_kit::{linear_color_stop, linear_gradient};
        let base: gpui_kit::Hsla = panel.into();
        art.child(div().absolute().inset_0().bg(linear_gradient(
            90.,
            linear_color_stop(base.opacity(0.95), 0.12),
            linear_color_stop(base.opacity(0.), 0.72),
        )))
        .child(div().absolute().inset_0().bg(linear_gradient(
            180.,
            linear_color_stop(base.opacity(0.), 0.50),
            linear_color_stop(base, 1.),
        )))
    })
}
pub(super) fn content(
    p: &Placed<'_>,
    title: SharedString,
    scale: f32,
    accent: gpui_kit::Hsla,
) -> gpui_kit::Div {
    use gpui_kit::component::{Icon, Sizable as _};
    let label = div().min_w_0().truncate().child(title);
    let line = h_flex().w_full().min_w_0().h(rems(p.rect.height * scale));
    match p.kind {
        Kind::Title => line
            .px(rems(0.7 * scale))
            .text_size(rems((2.15 * scale).max(0.8125)))
            .line_height(rems((2.42 * scale).max(0.8125)))
            .font_semibold()
            .child(label),
        Kind::Actions => {
            let ink = if irori_ui::style::contrast(accent, rgb(0x000000).into())
                >= irori_ui::style::TEXT_CONTRAST
            {
                rgb(0x000000)
            } else {
                rgb(0xffffff)
            };
            line.px(rems(0.7 * scale)).child(
                h_flex()
                    .h_full()
                    .min_w_0()
                    .max_w_full()
                    .w(rems((12. * scale).max(4.)))
                    .gap_1()
                    .justify_center()
                    .rounded_md()
                    .bg(accent)
                    .text_color(ink)
                    .text_size(rems((1.1 * scale).max(0.65)))
                    .font_semibold()
                    .when(p.rect.width * scale > 4., |el| {
                        el.child(Icon::new(I::Play).xsmall())
                    })
                    .child(label),
            )
        }
        _ => div().p(rems(0.35 * scale)).child(label),
    }
}
