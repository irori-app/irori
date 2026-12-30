//! The desktop preview uses the live split solver with bounded local imagery.
//! No store calls, extension dispatch or library allocations for the canvas.
use super::*;
use crate::host::pack_theme::studio_art::region_title;
use scenes::{
    Deck, Dock, Legend, Picture, Region,
    geometry::{Choices, Plan},
};

fn unfiltered(doc: &Prepared, width: f32) -> Option<&scenes::templates::stage::Layout> {
    doc.cards.as_ref().and_then(|b| {
        b.layouts.iter().find(|l| {
            let s = &l.when;
            s.platform.is_none()
                && s.collection.is_none()
                && s.category.is_none()
                && s.min_width.is_none_or(|n| width >= f32::from(n))
        })
    })
}

pub(super) fn project<'a>(
    doc: &'a Prepared,
    mut viewport: Viewport,
    height: u16,
    facts: Facts,
    choices: &Choices,
    design: &Design,
) -> Option<(Plan<'a>, bool)> {
    let mut horizontal = false;
    let mut rail = if facts.usable_rem < 68. {
        4.25
    } else {
        scenes::Rail::NAVIGATION.default
    };
    if let Some(links) = design
        .scenes
        .get("desktop.navigation")
        .and_then(|s| s.composition.as_ref())
        .and_then(|c| c.root.first_of_kind(Kind::Links))
        && let Some((style, _)) = links.responsive(facts, None)
    {
        horizontal = matches!(style.dock, Some(Dock::Top | Dock::Bottom));
        if !horizontal && facts.usable_rem >= 68. {
            rail = scenes::Rail::NAVIGATION.width(style, facts.usable_rem);
        }
    }
    let unit = viewport.rem_px * viewport.zoom;
    if !horizontal {
        viewport.shell_px = rail * unit;
    }
    let space = (f32::from(height) / unit - 6. - if horizontal { 3.25 } else { 0. }).max(6.);
    let request = |h| doc.board(viewport, h, facts, choices, scenes::board::Sources::SAMPLE);
    if let Some(mut plan) = request(space) {
        if let Some(layout) = unfiltered(doc, viewport.usable_rem()) {
            plan.arrange(layout, viewport.usable_rem());
        }
        return Some((plan, false));
    }
    // Keep handles available on tall authoring drafts even if the real
    // collection would currently need the safe compact layout.
    let plan = doc.board_minimum(viewport, facts, choices, scenes::board::Sources::SAMPLE)?;
    Some((plan, true))
}

pub(super) fn draw(
    plan: &Plan<'_>,
    scale: f32,
    mut block: impl FnMut(&Placed<'_>) -> AnyElement,
    mut decorate: impl FnMut(&Placed<'_>, AnyElement) -> AnyElement,
) -> AnyElement {
    let Some(cards) = plan
        .nodes
        .iter()
        .find(|p| p.kind == Kind::Cards && p.style.deck.is_some())
    else {
        return scene::draw(plan, scale, block, decorate);
    };
    let w = plan
        .nodes
        .first()
        .map_or(cards.rect.width, |p| p.rect.width);
    let mut surface = div().relative().w_full().h(rems(plan.height * scale));
    for p in &plan.nodes {
        let pos = p.rect;
        let layer = div()
            .absolute()
            .left(rems(pos.x * scale))
            .top(rems(pos.y * scale))
            .w(rems(pos.width * scale))
            .h(rems(pos.height * scale))
            .overflow_hidden();
        let inset = p.style.inset.unwrap_or_default();
        let item = div().size_full().p(rems(inset * scale));
        let el = if p.kind.container() {
            item.into_any_element()
        } else {
            item.child(block(p)).into_any_element()
        };
        surface = surface.child(layer.child(decorate(p, el)));
    }
    let search = t("library.fields.search");
    let filters = label(Kind::Filters);
    let labels = if cards.style.search_first == Some(true) {
        [search, filters]
    } else {
        [filters, search]
    };
    let bar = h_flex()
        .w_full()
        .justify_between()
        .h(rems(2.6 * scale))
        .px(rems(scale))
        .children(labels.map(|s| div().text_size(rems(scale.max(0.55))).child(s)));
    v_flex()
        .w(rems(w * scale))
        .when(cards.style.dock == Some(Dock::End), |d| {
            d.flex_col_reverse()
        })
        .child(bar)
        .child(surface)
        .into_any_element()
}

pub(super) fn card_preview(
    p: &Placed<'_>,
    ws: &Workspace,
    paint: &Paint<'_>,
) -> Option<AnyElement> {
    let prepared = paint.prepared;
    if p.style.region.is_some_and(Region::shelf)
        && let Some(spec) = unfiltered(prepared, paint.board_width).and_then(|l| l.orbit.as_ref())
        && spec.node == p.id
        && let Some(pose) = spec.states.get(&spec.initial)
    {
        let scale = paint.units.rem;
        let inset = p.style.inset.unwrap_or_default() * 2.;
        let (w, h) = (p.rect.width - inset, p.rect.height - inset - 2.25);
        if w >= 16. && h >= 3.75 {
            let mut row = div()
                .relative()
                .w_full()
                .h(rems(h * scale))
                .overflow_hidden();
            for (i, step, [x, y, width, height, _, k]) in
                crate::orbit::positions(pose, None, 5, 0, w / h)
            {
                let (cw, ch) = ((width * w).clamp(2., w), (height * h).clamp(2., h));
                let art = ws
                    .local
                    .picture(i, true, ch * scale)
                    .unwrap_or_else(|| art(ch * scale, ws.demo_index() + i, true));
                row = row.child(
                    art.absolute()
                        .w(rems(cw * scale))
                        .left(rems((x * w - cw * 0.5).clamp(0., w - cw) * scale))
                        .top(rems((y * h - ch * 0.5).clamp(0., h - ch) * scale))
                        .opacity(if step == 0 { 1. } else { k.clamp(0.5, 1.) }),
                );
            }
            return Some(row.into_any_element());
        }
    }
    let template = scenes::templates::slot(p.kind, p.style)
        .and_then(|slot| prepared.cards.as_ref()?.resolve(slot));
    let native = prepared.template == irori_packs::surfaces::Template::Library
        && (p.style.deck.is_some() || p.style.region.is_some());
    (template.is_some() || native).then(|| sample(p, ws, paint.units.rem, paint.colors, template))
}
fn sample(
    p: &Placed<'_>,
    ws: &Workspace,
    scale: f32,
    colors: (gpui_kit::Rgba, gpui_kit::Rgba, gpui_kit::Hsla),
    template: Option<(&scenes::templates::Recipe, scenes::templates::Values)>,
) -> AnyElement {
    let accent = colors.2;
    let inset = p.style.inset.unwrap_or_default() * 2.;
    let (w, h) = (p.rect.width - inset, p.rect.height - inset);
    let r = p.style.region;
    let list = p.style.deck == Some(Deck::List);
    let picture = p.style.picture.unwrap_or_default();
    let wide = picture == Picture::Banner
        || (picture == Picture::Native && r.is_some() && r != Some(Region::Details));
    let ratio = if wide {
        9. / 16.
    } else if picture == Picture::Square {
        1.
    } else {
        1.5
    };
    let image = |i: usize, h: f32| {
        ws.local
            .picture(i, wide, h * scale)
            .unwrap_or_else(|| art(h * scale, ws.demo_index() + i, wide))
    };
    let name = |i: usize| {
        ws.local
            .title(i, preview::sample(ws.demo_index() + i).title)
    };
    let custom = |i, w, h| {
        crate::cards::preview(
            template?,
            (w, h),
            scale,
            colors,
            (name(i), ws.local.game(i)),
            &|cw, ch, shape| {
                let wide = shape == scenes::templates::Shape::Wide;
                ws.local
                    .picture(i, wide, ch)
                    .unwrap_or_else(|| art(ch, ws.demo_index() + i, wide))
                    .w(rems(cw))
                    .into_any_element()
            },
        )
    };
    if p.kind == Kind::Widget
        && !r.is_some_and(Region::shelf)
        && let Some(view) = custom(0, w, h)
    {
        return view;
    }
    let body = v_flex()
        .w_full()
        .h(rems(h * scale))
        .gap(rems(0.3 * scale))
        .overflow_hidden();
    if let Some(region) = r {
        if region == Region::Space {
            return body.into_any_element();
        }
        if !region.shelf() {
            let side = region == Region::Details && h > 13. && w < h * 1.15;
            let width = if side {
                (w - 1.5).max(1.).min(h * 0.52 / ratio)
            } else {
                (w * 0.44).min((h - 1.) / ratio)
            };
            return body
                .when(!side, |d| d.flex_row())
                .items_center()
                .gap(rems(scale))
                .p(rems(scale * 0.5))
                .child(image(0, width * ratio).w(rems(width * scale)))
                .child(
                    v_flex()
                        .min_w_0()
                        .child(div().text_color(accent).child(region_title(region)))
                        .child(div().truncate().child(name(0))),
                )
                .into_any_element();
        }
    }
    if list {
        return body
            .children((0..((h / 3.) as usize).clamp(1, 16)).map(|i| {
                if let Some(view) = custom(i, w, 2.6) {
                    return div().child(view);
                }
                h_flex()
                    .gap_2()
                    .child(image(i, 2.5).w(rems(1.8 * scale)))
                    .child(div().truncate().child(name(i)))
            }))
            .into_any_element();
    }
    let legend = p.style.legend.unwrap_or_default();
    let label_h = if matches!(legend, Legend::Hidden | Legend::Overlay) {
        0.
    } else {
        1.4
    };
    let width = if r.is_some() {
        ((h - 2. - label_h).max(1.) / ratio).min(22.)
    } else {
        if wide { 14. } else { 9. }
    };
    let n = ((w / (width + 0.5)).floor() as usize).clamp(1, 16);
    let card_w = if r.is_some() {
        width.min(w)
    } else {
        (w / n as f32 - 0.5).max(1.)
    };
    let rows = if r.is_some() {
        1
    } else {
        (h / (card_w * ratio + label_h + 0.5)).ceil().clamp(1., 5.) as usize
    };
    body.children(r.map(region_title))
        .children((0..rows).map(|row| {
            h_flex().gap(rems(0.5 * scale)).children((0..n).map(|col| {
                let i = row * n + col;
                if let Some(view) =
                    custom(i, card_w, if r.is_some() { h - 2. } else { card_w * ratio })
                {
                    return div().child(view);
                }
                let title = div().truncate().w_full().child(name(i));
                v_flex()
                    .relative()
                    .w(rems(card_w * scale))
                    .when(legend == Legend::Above, |d| d.flex_col_reverse())
                    .child(image(i, card_w * ratio))
                    .when(legend != Legend::Hidden, |d| {
                        d.child(title.when(legend == Legend::Overlay, |v| {
                            v.absolute().bottom_0().bg(accent.opacity(0.24))
                        }))
                    })
            }))
        }))
        .into_any_element()
}

pub(super) fn resolve<'a>(
    (prepared, choices): (&'a Prepared, &Choices),
    viewport: Viewport,
    height: u16,
    facts: Facts,
    design: &Design,
    mode: (bool, &App),
) -> Option<(Plan<'a>, bool)> {
    let (big, cx) = mode;
    let board = prepared.board_enabled();
    let layout = if board {
        project(prepared, viewport, height, facts, choices, design)
    } else {
        samples::resolve(prepared, viewport, facts, choices, &design.draft, cx)
            .map(|plan| (plan, false))
    };
    let (mut plan, compact) = layout?;
    if !board && !big {
        illustration::arrange(
            &mut plan,
            viewport.usable_rem(),
            f32::from(height) / (viewport.rem_px * viewport.zoom),
        );
    }
    Some((plan, compact))
}
