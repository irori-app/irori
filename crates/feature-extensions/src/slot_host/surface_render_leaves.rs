//! Leaf, data, and chart (`bar`, `line`, `donut`, `sparkline`) renderers for
//! unified declarative extension surfaces.

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Hsla, Img, InteractiveElement as _, IntoElement as _, ObjectFit,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, div, px, relative, rems,
};
use irori_extensions::ui_slot::surface::{
    ChartKind, ChartSeries, DiffItem, ExternalGridItem, KvPair, ListItem, SurfaceNode,
    SurfaceNodeKind as K, SurfaceSize, SurfaceTone, TableColumn, TableRow,
};
use irori_ui::components::action_button::{CapsuleBtnVariant, cap_btn_xs};
use irori_ui::components::ext_slot::normalized_progress;
use irori_ui::components::layout::{heading_xs, muted_xs, row_between};
use irori_ui::components::{Pill, PillTone};
use irori_ui::surface::hairline_color;

use super::{
    ExtSurfaceEvent, RenderCtx, controls, hrow, on_emit, resolve_game_card, resolve_image,
    slot_eid, surface_icon_name, tone_pill, txt_sm, vcol,
};

fn shell(cx: &App) -> gpui_kit::Div {
    vcol(0.0)
        .rounded(rems(0.5))
        .border_1()
        .border_color(hairline_color(cx))
}

fn media_box(h: gpui_kit::Rems, icon: IconName, label: String, cx: &App) -> AnyElement {
    let t = cx.theme();
    hrow(0.4)
        .h(h)
        .rounded(rems(0.5))
        .bg(t.muted.opacity(0.32))
        .border_1()
        .border_color(hairline_color(cx))
        .items_center()
        .justify_center()
        .child(
            Icon::new(icon)
                .small()
                .flex_shrink_0()
                .text_color(t.muted_foreground),
        )
        .child(muted_xs(label, cx))
        .into_any_element()
}

fn art_frame(h: gpui_kit::Rems, img: Img) -> gpui_kit::Div {
    div()
        .w_full()
        .h(h)
        .rounded(rems(0.35))
        .overflow_hidden()
        .child(img.size_full().object_fit(ObjectFit::Cover))
}

fn grid_tile(id: String, w_rem: f32, border: Hsla, bg: Hsla) -> gpui_kit::Stateful<gpui_kit::Div> {
    v_flex()
        .id(slot_eid(id))
        .w(rems(w_rem))
        .gap(rems(0.25))
        .p(rems(0.32))
        .rounded(rems(0.55))
        .border_1()
        .border_color(border)
        .bg(bg)
}

fn act_ev(act: &str) -> ExtSurfaceEvent {
    ExtSurfaceEvent::Action {
        action: act.to_owned(),
        confirm: None,
    }
}

pub(super) fn render_leaf(node: &SurfaceNode, rctx: &RenderCtx, cx: &mut App) -> AnyElement {
    match &node.kind {
        K::Divider => div()
            .w_full()
            .h(px(1.0))
            .bg(hairline_color(cx))
            .into_any_element(),
        K::Spacer { size } => div()
            .h(rems(match size {
                SurfaceSize::Sm => 0.35,
                SurfaceSize::Md => 0.75,
                SurfaceSize::Lg => 1.25,
            }))
            .into_any_element(),
        K::Text {
            text,
            tone,
            size,
            bold,
        } => {
            let t = cx.theme();
            let color = if *tone == SurfaceTone::Muted {
                t.muted_foreground
            } else {
                tone_pill(*tone).accent(cx).unwrap_or(t.foreground)
            };
            let el = match size {
                SurfaceSize::Sm => div().text_xs(),
                SurfaceSize::Md => div().text_sm(),
                SurfaceSize::Lg => div().text_base(),
            }
            .min_w_0()
            .text_color(color)
            .child(text.clone());
            (if *bold { el.font_semibold() } else { el }).into_any_element()
        }
        K::Rich { markdown } => {
            irori_ui_dialogs::rich_text::rich_text_keyed(node.id.clone(), markdown)
        }
        K::Image { src, alt, size } => {
            let h = rems(match size {
                SurfaceSize::Sm => 5.0,
                SurfaceSize::Md => 9.5,
                SurfaceSize::Lg => 14.0,
            });
            if let Some(img) = resolve_image(src, rctx, cx) {
                return art_frame(h, img).rounded(rems(0.5)).into_any_element();
            }
            media_box(
                h,
                IconName::Image,
                alt.clone().unwrap_or_else(|| src.clone()),
                cx,
            )
        }
        K::Video { src, size, .. } => {
            let h = rems(match size {
                SurfaceSize::Sm => 6.0,
                SurfaceSize::Md => 10.5,
                SurfaceSize::Lg => 15.0,
            });
            media_box(h, IconName::Play, src.clone(), cx)
        }
        K::Icon { name, tone, .. } => Icon::new(surface_icon_name(name))
            .small()
            .text_color(tone_pill(*tone).accent(cx).unwrap_or(cx.theme().foreground))
            .into_any_element(),
        K::Badge {
            text, tone, icon, ..
        } => {
            let mut p = Pill::tonal(text.clone().into(), tone_pill(*tone));
            if let Some(ic) = icon {
                p = p.icon(surface_icon_name(ic));
            }
            p.into_any_element()
        }
        K::Stat {
            label,
            value,
            detail,
            tone,
        } => {
            let t = cx.theme();
            v_flex()
                .min_w_0()
                .p(rems(0.55))
                .rounded(rems(0.5))
                .bg(t.muted.opacity(0.32))
                .gap(rems(0.15))
                .child(muted_xs(label.clone(), cx))
                .child(
                    div()
                        .text_base()
                        .font_semibold()
                        .text_color(tone_pill(*tone).accent(cx).unwrap_or(t.foreground))
                        .child(value.clone()),
                )
                .when_some(detail.clone(), |c, d| c.child(muted_xs(d, cx)))
                .into_any_element()
        }
        K::Banner { .. } | K::Empty { .. } | K::Progress { .. } => render_status(node, rctx, cx),
        _ => render_data(node, rctx, cx),
    }
}

fn render_status(node: &SurfaceNode, rctx: &RenderCtx, cx: &mut App) -> AnyElement {
    let t = cx.theme();
    match &node.kind {
        K::Banner {
            title,
            text,
            tone,
            icon,
        } => {
            let accent = tone_pill(*tone).accent(cx).unwrap_or(t.primary);
            hrow(0.5)
                .p(rems(0.6))
                .rounded(rems(0.55))
                .items_start()
                .bg(accent.opacity(0.12))
                .border_1()
                .border_color(accent.opacity(0.35))
                .child(
                    Icon::new(icon.as_deref().map_or(IconName::Info, surface_icon_name))
                        .small()
                        .flex_shrink_0()
                        .text_color(accent),
                )
                .child(
                    vcol(0.15)
                        .flex_1()
                        .when_some(title.clone(), |c, ttl| {
                            c.child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(t.foreground)
                                    .child(ttl),
                            )
                        })
                        .child(
                            div()
                                .min_w_0()
                                .text_sm()
                                .text_color(t.foreground)
                                .child(text.clone()),
                        ),
                )
                .into_any_element()
        }
        K::Empty {
            title,
            detail,
            icon,
            action_label,
            action,
        } => {
            let mut col = vcol(0.35)
                .py(rems(1.2))
                .px(rems(0.75))
                .items_center()
                .child(
                    Icon::new(icon.as_deref().map_or(IconName::Puzzle, surface_icon_name))
                        .small()
                        .text_color(t.muted_foreground),
                )
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .text_color(t.foreground)
                        .child(title.clone()),
                )
                .when_some(detail.clone(), |c, d| c.child(muted_xs(d, cx)));
            if let (Some(lbl), Some(act)) = (action_label, action) {
                col = col.child(cap_btn_xs(
                    slot_eid(format!("empty-{}", node.id)),
                    CapsuleBtnVariant::Outline,
                    None,
                    lbl.clone().into(),
                    on_emit(rctx, act_ev(act)),
                ));
            }
            col.into_any_element()
        }
        K::Progress {
            label,
            value,
            indeterminate,
        } => {
            let frac = if *indeterminate {
                0.35
            } else {
                normalized_progress(value.unwrap_or(0.0) as f32)
            };
            vcol(0.25)
                .when_some(label.clone(), |c, l| c.child(muted_xs(l, cx)))
                .child(
                    div()
                        .w_full()
                        .h(rems(0.4))
                        .rounded_full()
                        .bg(t.muted.opacity(0.45))
                        .overflow_hidden()
                        .child(
                            div()
                                .h_full()
                                .w(relative(frac))
                                .rounded_full()
                                .bg(t.primary),
                        ),
                )
                .into_any_element()
        }
        _ => div().into_any_element(),
    }
}

fn render_data(node: &SurfaceNode, rctx: &RenderCtx, cx: &mut App) -> AnyElement {
    let t = cx.theme();
    match &node.kind {
        K::Kv { items } => vcol(0.3)
            .children(items.iter().map(|p: &KvPair| {
                row_between()
                    .gap(rems(0.5))
                    .child(muted_xs(p.label.clone(), cx))
                    .child(
                        div()
                            .min_w_0()
                            .text_sm()
                            .text_color(tone_pill(p.tone).accent(cx).unwrap_or(t.foreground))
                            .child(p.value.clone()),
                    )
            }))
            .into_any_element(),
        K::Diff { items } => shell(cx)
            .children(items.iter().enumerate().map(|(i, d): (usize, &DiffItem)| {
                row_between()
                    .px(rems(0.55))
                    .py(rems(0.35))
                    .gap(rems(0.5))
                    .when(i > 0, |r| r.border_t_1().border_color(hairline_color(cx)))
                    .child(
                        div()
                            .min_w_0()
                            .text_xs()
                            .font_medium()
                            .text_color(t.foreground)
                            .child(d.label.clone()),
                    )
                    .child(
                        h_flex()
                            .gap(rems(0.35))
                            .items_center()
                            .child(Pill::tonal(d.before.clone().into(), PillTone::Danger))
                            .child(muted_xs("->", cx))
                            .child(Pill::tonal(d.after.clone().into(), PillTone::Success)),
                    )
            }))
            .into_any_element(),
        K::List { items } => render_list(items, rctx, cx),
        K::Table { columns, rows } => render_table(columns, rows, rctx, cx),
        K::GameGrid {
            game_keys,
            on_select,
        } => render_game_grid(game_keys, on_select.as_deref(), rctx, cx),
        K::ExternalGrid { items, on_select } => {
            render_external_grid(items, on_select.as_deref(), rctx, cx)
        }
        K::Chart {
            kind,
            title,
            series,
        } => render_chart(*kind, title.as_deref(), series, cx),
        K::Unsupported { raw_type } => {
            Pill::tonal(format!("Unsupported: {raw_type}").into(), PillTone::Warning)
                .into_any_element()
        }
        _ => controls::render_control(node, rctx, cx),
    }
}

fn render_list(items: &[ListItem], rctx: &RenderCtx, cx: &App) -> AnyElement {
    let t = cx.theme();
    shell(cx)
        .overflow_hidden()
        .children(items.iter().enumerate().map(|(i, it)| {
            let mut row = hrow(0.5)
                .id(slot_eid(format!("list-{}", it.id)))
                .px(rems(0.6))
                .py(rems(0.45))
                .items_center()
                .justify_between()
                .when(i > 0, |r| r.border_t_1().border_color(hairline_color(cx)));
            if let Some(act) = &it.action {
                row = row
                    .cursor_pointer()
                    .hover(|s| s.bg(t.muted.opacity(0.35)))
                    .on_click(on_emit(rctx, act_ev(act)));
            }
            row.child(
                h_flex()
                    .min_w_0()
                    .flex_1()
                    .gap(rems(0.45))
                    .items_center()
                    .when_some(it.icon.as_deref(), |r, ic| {
                        r.child(Icon::new(surface_icon_name(ic)).small().flex_shrink_0())
                    })
                    .child(
                        v_flex()
                            .min_w_0()
                            .flex_1()
                            .child(txt_sm(it.title.clone(), t.foreground, false))
                            .when_some(it.subtitle.clone(), |c, s| c.child(muted_xs(s, cx))),
                    ),
            )
            .when_some(it.badge.clone(), |r, b| {
                r.child(Pill::tonal(b.into(), tone_pill(it.tone)))
            })
        }))
        .into_any_element()
}

fn render_table(cols: &[TableColumn], rows: &[TableRow], rctx: &RenderCtx, cx: &App) -> AnyElement {
    let t = cx.theme();
    let cell = |txt: String, bold: bool, col: Hsla| {
        let d = div()
            .flex_1()
            .w_0()
            .min_w_0()
            .truncate()
            .text_xs()
            .text_color(col)
            .child(txt);
        if bold { d.font_semibold() } else { d }
    };
    shell(cx)
        .overflow_hidden()
        .child(
            hrow(0.5)
                .px(rems(0.55))
                .py(rems(0.35))
                .bg(t.muted.opacity(0.45))
                .children(
                    cols.iter()
                        .map(|c| cell(c.label.clone(), true, t.muted_foreground)),
                ),
        )
        .children(rows.iter().map(|r| {
            let mut line = hrow(0.5)
                .id(slot_eid(format!("tbl-{}", r.id)))
                .px(rems(0.55))
                .py(rems(0.35))
                .border_t_1()
                .border_color(hairline_color(cx));
            if let Some(act) = &r.action {
                line = line
                    .cursor_pointer()
                    .hover(|s| s.bg(t.muted.opacity(0.3)))
                    .on_click(on_emit(rctx, act_ev(act)));
            }
            line.children(r.cells.iter().map(|c| cell(c.clone(), false, t.foreground)))
        }))
        .into_any_element()
}

fn render_game_grid(
    keys: &[String],
    on_select: Option<&str>,
    rctx: &RenderCtx,
    cx: &mut App,
) -> AnyElement {
    let cards: Vec<(&String, SharedString, Option<Img>)> = keys
        .iter()
        .map(|k| {
            let (title, cover) =
                resolve_game_card(k, cx).unwrap_or_else(|| (k.clone().into(), None));
            (k, title, cover)
        })
        .collect();
    let (t, border) = (cx.theme(), hairline_color(cx));
    hrow(0.5)
        .flex_wrap()
        .children(cards.into_iter().map(|(k, title, cover)| {
            let mut tile = grid_tile(format!("gg-{k}"), 6.8, border, t.secondary.opacity(0.65));
            if let Some(act) = on_select {
                tile = tile
                    .cursor_pointer()
                    .hover(|s| s.border_color(t.primary))
                    .on_click(on_emit(
                        rctx,
                        ExtSurfaceEvent::GameSelected {
                            action: act.to_owned(),
                            game_key: k.clone(),
                        },
                    ));
            }
            let art = cover.map_or_else(
                || {
                    div()
                        .w_full()
                        .h(rems(8.5))
                        .rounded(rems(0.35))
                        .bg(t.muted.opacity(0.35))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(Icon::new(IconName::Gamepad2).small())
                },
                |img| art_frame(rems(8.5), img),
            );
            tile.child(art).child(
                div()
                    .w_full()
                    .truncate()
                    .text_xs()
                    .font_medium()
                    .text_color(t.foreground)
                    .child(title),
            )
        }))
        .into_any_element()
}

fn render_external_grid(
    items: &[ExternalGridItem],
    on_select: Option<&str>,
    rctx: &RenderCtx,
    cx: &mut App,
) -> AnyElement {
    let cards: Vec<(&ExternalGridItem, Option<Img>)> = items
        .iter()
        .map(|it| {
            (
                it,
                it.image.as_deref().and_then(|s| resolve_image(s, rctx, cx)),
            )
        })
        .collect();
    let (t, border) = (cx.theme(), hairline_color(cx));
    hrow(0.5)
        .flex_wrap()
        .children(cards.into_iter().map(|(it, img)| {
            let mut tile = grid_tile(
                format!("eg-{}", it.id),
                7.6,
                border,
                t.secondary.opacity(0.65),
            );
            if let Some(act) = on_select {
                tile = tile
                    .cursor_pointer()
                    .hover(|s| s.border_color(t.primary))
                    .on_click(on_emit(
                        rctx,
                        ExtSurfaceEvent::ExternalSelected {
                            action: act.to_owned(),
                            item_id: it.id.clone(),
                        },
                    ));
            }
            tile.when_some(img, |d, img| d.child(art_frame(rems(5.0), img)))
                .child(
                    div()
                        .w_full()
                        .truncate()
                        .text_xs()
                        .font_semibold()
                        .text_color(t.foreground)
                        .child(it.title.clone()),
                )
                .when_some(it.subtitle.clone(), |c, s| c.child(muted_xs(s, cx)))
                .when_some(it.badge.clone(), |c, b| {
                    c.child(Pill::tonal(b.into(), PillTone::Neutral))
                })
        }))
        .into_any_element()
}

fn render_chart(
    kind: ChartKind,
    title: Option<&str>,
    series: &[ChartSeries],
    cx: &App,
) -> AnyElement {
    let t = cx.theme();
    let Some(first) = series.first() else {
        return div().into_any_element();
    };
    let max_val = first
        .points
        .iter()
        .map(|(_, v)| v.abs())
        .fold(0.0_f64, f64::max)
        .max(1.0);
    let accent = tone_pill(first.tone).accent(cx).unwrap_or(t.primary);
    let body: AnyElement =
        match kind {
            ChartKind::Donut => {
                let total = first
                    .points
                    .iter()
                    .map(|(_, v)| v.max(0.0))
                    .sum::<f64>()
                    .max(1.0);
                let pal = [t.chart_1, t.chart_2, t.chart_3, t.chart_4, t.chart_5];
                let bar = h_flex()
                    .w_full()
                    .h(rems(0.75))
                    .rounded_full()
                    .overflow_hidden()
                    .children(first.points.iter().enumerate().map(|(i, (_, v))| {
                        div()
                            .h_full()
                            .w(relative((v.max(0.0) / total) as f32))
                            .bg(pal[i % pal.len()])
                    }));
                let legend = hrow(0.45)
                    .flex_wrap()
                    .children(first.points.iter().enumerate().map(|(i, (l, v))| {
                        h_flex()
                            .gap(rems(0.25))
                            .items_center()
                            .child(div().size(rems(0.45)).rounded_full().bg(pal[i % pal.len()]))
                            .child(muted_xs(
                                format!("{l}: {:.0}%", (v.max(0.0) / total) * 100.0),
                                cx,
                            ))
                    }));
                vcol(0.4).child(bar).child(legend).into_any_element()
            }
            ChartKind::Sparkline => h_flex()
                .w_full()
                .h(rems(2.0))
                .items_end()
                .gap(px(2.0))
                .children(first.points.iter().take(48).map(|(_, v)| {
                    div()
                        .flex_1()
                        .min_w(px(2.0))
                        .h(rems(0.15 + 1.8 * (v.abs() / max_val) as f32))
                        .rounded_sm()
                        .bg(accent)
                }))
                .into_any_element(),
            ChartKind::Bar | ChartKind::Line => {
                let (h_rem, fill) = if kind == ChartKind::Line {
                    (4.2, accent.opacity(0.65))
                } else {
                    (5.0, accent)
                };
                let bars = hrow(0.25).h(rems(h_rem)).items_end().children(
                    first.points.iter().take(24).map(|(_, v)| {
                        div()
                            .flex_1()
                            .min_w_0()
                            .h(rems(0.2 + (h_rem - 0.3) * (v.abs() / max_val) as f32))
                            .rounded_t_sm()
                            .bg(fill)
                    }),
                );
                let labels = hrow(0.25).children(first.points.iter().take(24).map(|(l, _)| {
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .text_color(t.muted_foreground)
                        .child(l.clone())
                }));
                vcol(0.2).child(bars).child(labels).into_any_element()
            }
        };
    vcol(0.4)
        .when_some(title, |c, ttl| c.child(heading_xs(ttl.to_owned(), cx)))
        .child(body)
        .into_any_element()
}
