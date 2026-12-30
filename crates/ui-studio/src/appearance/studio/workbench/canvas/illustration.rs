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
            img(art::source(preview::sample(index).image(wide)))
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
            let ink = if crate::host::style::contrast(accent, rgb(0x000000).into())
                >= crate::host::style::TEXT_CONTRAST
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

pub(super) fn widget(kind: scenes::Widget, ws: &Workspace, scale: f32) -> AnyElement {
    use scenes::Widget::*;
    let local = ws.local.game(0);
    let runner = local.map(|g| crate::host::i18n::runner_name(g.runner_ref()));
    let sample = match kind {
        Playtime => "12 h 35 min",
        Developer => local
            .and_then(|g| g.developer.as_deref())
            .unwrap_or("Studio Alpha"),
        Publisher => local
            .and_then(|g| g.publisher.as_deref())
            .unwrap_or("Publisher Beta"),
        AboutCard | Description => local
            .and_then(|g| g.description.as_deref())
            .unwrap_or("Clouds above a quiet valley."),
        PlayHistory => "12 h 35 min",
        Related => "Dawn · Tide · Summit",
        DetailsPanel => "GOG · 2026",
        Store => runner.as_deref().unwrap_or("GOG"),
        _ => "◆  6 / 12",
    };
    crate::host::pack_theme::studio_art::tile(
        kind,
        sample.chars().take(360).collect::<String>().into(),
        scale,
    )
}

pub(super) fn collection(
    p: &Placed<'_>,
    ws: &Workspace,
    scale: f32,
    strip: AnyElement,
) -> AnyElement {
    use scenes::Spotlight;
    let deck = v_flex()
        .w_full()
        .min_w_0()
        .child(label(p.kind))
        .child(strip);
    let mode = p.style.spotlight.unwrap_or_default();
    if mode == Spotlight::Off {
        return deck.into_any_element();
    }
    let top = mode == Spotlight::Top;
    let h = if top { 5.25 } else { 8. };
    let title = ws.local.title(0, preview::sample(ws.demo_index()).title);
    let image = ws
        .local
        .picture(0, top, h * scale)
        .unwrap_or_else(|| art(h * scale, ws.demo_index(), top));
    let info = div()
        .flex()
        .items_center()
        .gap_1()
        .when(!top, |d| d.flex_col())
        .child(image.w(rems(if top { 9. } else { 6. } * scale)))
        .child(
            v_flex()
                .min_w_0()
                .child(t("ui.studio.spotlight"))
                .child(div().truncate().child(title)),
        );
    div()
        .flex()
        .w_full()
        .min_w_0()
        .gap_1()
        .when(top, |e| e.flex_col())
        .when(mode == Spotlight::Right, |e| e.flex_row_reverse())
        .child(info)
        .child(deck.flex_1().min_w_0().overflow_hidden())
        .into_any_element()
}

pub(super) fn arrange(plan: &mut scenes::geometry::Plan<'_>, width: f32, height: f32) {
    use scenes::{Dock, Spotlight};
    if let Some(dock @ (Dock::Top | Dock::Bottom)) = plan
        .nodes
        .iter()
        .find(|n| n.kind == Kind::Links)
        .and_then(|n| n.style.dock)
    {
        plan.nodes.retain(|n| n.kind != Kind::Shortcuts);
        for p in &mut plan.nodes {
            p.rect.width = width;
            p.rect.height = if p.kind == Kind::Links { 3.5 } else { height };
            p.rect.y = if p.kind == Kind::Links && dock == Dock::Bottom {
                (height - 3.5).max(0.)
            } else {
                0.
            };
        }
        plan.height = height;
        return;
    }
    if plan
        .nodes
        .iter()
        .any(|n| n.kind == Kind::Links && n.style.dock == Some(Dock::End))
        && let Some(root) = plan.nodes.first_mut()
    {
        root.rect.x = (width - root.rect.width).max(0.);
    }
    let Some(i) = plan.nodes.iter().position(|n| n.kind == Kind::Cards) else {
        return;
    };
    let cards = &mut plan.nodes[i];
    if let Some(position) = cards.style.spotlight {
        let mode = position.fit(width, height);
        cards.style.spotlight = Some(mode);
        if mode == Spotlight::Top {
            let add = 6.75;
            cards.rect.height += add;
            plan.height += add;
            for n in plan.nodes.iter_mut().skip(i + 1) {
                n.rect.y += add;
            }
        }
    }
    let Some(dock) = plan.nodes[i].style.dock else {
        return;
    };
    let Some(j) = plan.nodes.iter().position(|n| n.kind == Kind::Filters) else {
        return;
    };
    if (i < j) == (dock == Dock::End) || plan.nodes[i].parent != plan.nodes[j].parent {
        return;
    }
    let a = i.min(j);
    let b = i.max(j);
    if b != a + 1 {
        return;
    }
    let start = plan.nodes[a].rect.y;
    let end = plan.nodes[b].rect.y + plan.nodes[b].rect.height;
    plan.nodes.swap(a, b);
    plan.nodes[a].rect.y = start;
    plan.nodes[b].rect.y = end - plan.nodes[b].rect.height;
}
