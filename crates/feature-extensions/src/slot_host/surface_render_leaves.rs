//! Leaf, data, and chart (`bar`, `line`, `donut`, `sparkline`) renderers for
//! unified declarative extension surfaces.

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Div, Hsla, Img, InteractiveElement as _, IntoElement as _, ObjectFit,
    ParentElement as _, Rems, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, div, px, relative, rems,
};
use irori_extensions::ui_slot::surface::{
    ChartKind, ChartSeries, DiffItem, ExternalGridItem, KvPair, ListItem, MediaNode, SurfaceNode,
    SurfaceNodeKind as K, SurfaceSize, TableColumn, TableRow,
};
use irori_ui::components::action_button::{CapsuleBtnVariant, cap_btn_xs};
use irori_ui::components::ext_slot::normalized_progress;
use irori_ui::components::layout::{heading_xs, muted_xs, row_between};
use irori_ui::components::{Pill, PillTone, status_banner};
use irori_ui::surface::hairline_color;

use super::{
    ExtSurfaceEvent, RenderCtx, controls, hrow, icon_el, on_emit, resolve_game, resolve_image,
    slot_eid, surface_icon_name, tone_fg, tone_pill, txt_sm, vcol,
};

fn size_rems(s: SurfaceSize, sm: f32, md: f32, lg: f32) -> Rems {
    rems(match s {
        SurfaceSize::Sm => sm,
        SurfaceSize::Md => md,
        SurfaceSize::Lg => lg,
    })
}
fn shell(cx: &App) -> Div {
    vcol(0.0)
        .rounded(rems(0.5))
        .border_1()
        .border_color(hairline_color(cx))
        .overflow_hidden()
}
fn media_box(h: Rems, icon: IconName, label: String, cx: &App) -> AnyElement {
    let t = cx.theme();
    hrow(0.4)
        .h(h)
        .rounded(rems(0.5))
        .bg(t.muted.opacity(0.32))
        .border_1()
        .border_color(hairline_color(cx))
        .items_center()
        .justify_center()
        .child(icon_el(icon, true, t.muted_foreground))
        .child(muted_xs(label, cx))
        .into_any_element()
}
fn art_frame(h: Rems, img: Img) -> Div {
    div()
        .w_full()
        .h(h)
        .rounded(rems(0.35))
        .overflow_hidden()
        .child(img.size_full().object_fit(ObjectFit::Cover))
}
fn tile_caption(text: impl Into<SharedString>, color: Hsla, bold: bool) -> Div {
    let d = div()
        .w_full()
        .truncate()
        .text_xs()
        .text_color(color)
        .child(text.into());
    if bold {
        d.font_semibold()
    } else {
        d.font_medium()
    }
}
fn clickable_tile(
    id: String,
    w_rem: f32,
    ev: Option<ExtSurfaceEvent>,
    rctx: &RenderCtx,
    cx: &App,
) -> Stateful<Div> {
    let t = cx.theme();
    let mut tile = v_flex()
        .id(slot_eid(id))
        .w(rems(w_rem))
        .gap(rems(0.25))
        .p(rems(0.32))
        .rounded(rems(0.55))
        .border_1()
        .border_color(hairline_color(cx))
        .bg(t.secondary.opacity(0.65));
    if let Some(ev) = ev {
        let primary = t.primary;
        tile = tile
            .cursor_pointer()
            .hover(move |s| s.border_color(primary))
            .on_click(on_emit(rctx, ev));
    }
    tile
}

fn render_media(m: &MediaNode, is_video: bool, rctx: &RenderCtx, cx: &mut App) -> AnyElement {
    let h = if is_video {
        size_rems(m.size, 6.0, 10.5, 15.0)
    } else {
        size_rems(m.size, 5.0, 9.5, 14.0)
    };
    if !is_video && let Some(img) = resolve_image(&m.src, rctx, cx) {
        return art_frame(h, img).rounded(rems(0.5)).into_any_element();
    }
    let ic = if is_video {
        IconName::Play
    } else {
        IconName::Image
    };
    let lbl = if is_video {
        m.src.clone()
    } else {
        m.alt.clone().unwrap_or_else(|| m.src.clone())
    };
    media_box(h, ic, lbl, cx)
}

pub(super) fn render_leaf(node: &SurfaceNode, rctx: &RenderCtx, cx: &mut App) -> AnyElement {
    let t = cx.theme();
    match &node.kind {
        K::Divider => div()
            .w_full()
            .h(px(1.0))
            .bg(hairline_color(cx))
            .into_any_element(),
        K::Spacer { size } => div()
            .h(size_rems(*size, 0.35, 0.75, 1.25))
            .into_any_element(),
        K::Text(tx) => {
            let el = match tx.size {
                SurfaceSize::Sm => div().text_xs(),
                SurfaceSize::Md => div().text_sm(),
                SurfaceSize::Lg => div().text_base(),
            }
            .min_w_0()
            .text_color(tone_fg(tx.tone, cx))
            .child(tx.text.clone());
            (if tx.bold { el.font_semibold() } else { el }).into_any_element()
        }
        K::Rich { markdown } => {
            irori_ui_dialogs::rich_text::rich_text_keyed(node.id.clone(), markdown)
        }
        K::Image(m) | K::Video(m) => render_media(m, matches!(node.kind, K::Video(_)), rctx, cx),
        K::Icon(ic) => {
            icon_el(surface_icon_name(&ic.name), true, tone_fg(ic.tone, cx)).into_any_element()
        }
        K::Badge(b) => {
            let p = Pill::tonal(b.text.clone().into(), tone_pill(b.tone));
            match &b.icon {
                Some(ic) => p.icon(surface_icon_name(ic)),
                None => p,
            }
            .into_any_element()
        }
        K::Stat(s) => v_flex()
            .min_w_0()
            .p(rems(0.55))
            .rounded(rems(0.5))
            .bg(t.muted.opacity(0.32))
            .gap(rems(0.15))
            .child(muted_xs(s.label.clone(), cx))
            .child(
                div()
                    .text_base()
                    .font_semibold()
                    .text_color(tone_fg(s.tone, cx))
                    .child(s.value.clone()),
            )
            .when_some(s.detail.clone(), |c, d| c.child(muted_xs(d, cx)))
            .into_any_element(),
        K::Banner(c) => {
            let ic = c.icon.as_deref().map_or(IconName::Info, surface_icon_name);
            let msg = c
                .title
                .as_ref()
                .map_or_else(|| c.text.clone(), |ttl| format!("{ttl} · {}", c.text));
            status_banner(
                node.id.clone().into(),
                ic,
                tone_pill(c.tone),
                msg.into(),
                None,
                cx,
            )
        }
        K::Empty(c) => {
            let ic = c
                .icon
                .as_deref()
                .map_or(IconName::Puzzle, surface_icon_name);
            let mut col = vcol(0.35)
                .py(rems(1.2))
                .px(rems(0.75))
                .items_center()
                .child(icon_el(ic, true, t.muted_foreground))
                .child(txt_sm(
                    c.title.clone().unwrap_or_default(),
                    t.foreground,
                    true,
                ))
                .when_some(c.detail.clone(), |el, d| el.child(muted_xs(d, cx)));
            if let (Some(lbl), Some(act)) = (&c.action_label, &c.action) {
                col = col.child(cap_btn_xs(
                    slot_eid(format!("empty-{}", node.id)),
                    CapsuleBtnVariant::Outline,
                    None,
                    lbl.clone().into(),
                    on_emit(rctx, ExtSurfaceEvent::Action(act.clone(), None)),
                ));
            }
            col.into_any_element()
        }
        K::Progress(p) => {
            let frac = if p.indeterminate {
                0.35
            } else {
                normalized_progress(p.value.unwrap_or(0.0) as f32)
            };
            vcol(0.25)
                .when_some(p.label.clone(), |c, l| c.child(muted_xs(l, cx)))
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
        _ => render_data(node, rctx, cx),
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
                            .text_color(tone_fg(p.tone, cx))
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
                    .child(tile_caption(d.label.clone(), t.foreground, false))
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
        .children(items.iter().enumerate().map(|(i, it)| {
            let mut row = hrow(0.5)
                .id(slot_eid(format!("list-{}", it.id)))
                .px(rems(0.6))
                .py(rems(0.45))
                .items_center()
                .justify_between()
                .when(i > 0, |r| r.border_t_1().border_color(hairline_color(cx)));
            if let Some(a) = &it.action {
                row = row
                    .cursor_pointer()
                    .hover(|s| s.bg(t.muted.opacity(0.32)))
                    .on_click(on_emit(rctx, ExtSurfaceEvent::Action(a.clone(), None)));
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
    let headers: Vec<String> = cols.iter().map(|c| c.label.clone()).collect();
    let hover = cx.theme().muted.opacity(0.3);
    shell(cx)
        .child(crate::slot_host::desktop::table_line(&headers, true, cx))
        .children(rows.iter().map(|r| {
            let line = crate::slot_host::desktop::table_line(&r.cells, false, cx);
            match &r.action {
                Some(a) => div()
                    .id(slot_eid(format!("tbl-{}", r.id)))
                    .w_full()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .on_click(on_emit(rctx, ExtSurfaceEvent::Action(a.clone(), None)))
                    .child(line)
                    .into_any_element(),
                None => line,
            }
        }))
        .into_any_element()
}

fn render_game_grid(
    keys: &[String],
    on_select: Option<&str>,
    rctx: &RenderCtx,
    cx: &mut App,
) -> AnyElement {
    let cards: Vec<_> = keys
        .iter()
        .map(|k| {
            (
                k,
                resolve_game(k, false, cx).unwrap_or_else(|| (k.clone().into(), None)),
            )
        })
        .collect();
    let t = cx.theme();
    hrow(0.5)
        .flex_wrap()
        .children(cards.into_iter().map(|(k, (title, cover))| {
            let ev = on_select.map(|a| ExtSurfaceEvent::GameSelected(a.to_owned(), k.clone()));
            let art = cover.map_or_else(
                || media_box(rems(8.5), IconName::Gamepad2, String::new(), cx),
                |img| art_frame(rems(8.5), img).into_any_element(),
            );
            clickable_tile(format!("gg-{k}"), 6.8, ev, rctx, cx)
                .child(art)
                .child(tile_caption(title, t.foreground, false))
        }))
        .into_any_element()
}

fn render_external_grid(
    items: &[ExternalGridItem],
    on_select: Option<&str>,
    rctx: &RenderCtx,
    cx: &mut App,
) -> AnyElement {
    let cards: Vec<_> = items
        .iter()
        .map(|it| {
            (
                it,
                it.image.as_deref().and_then(|s| resolve_image(s, rctx, cx)),
            )
        })
        .collect();
    let fg = cx.theme().foreground;
    hrow(0.5)
        .flex_wrap()
        .children(cards.into_iter().map(|(it, img)| {
            let ev =
                on_select.map(|a| ExtSurfaceEvent::ExternalSelected(a.to_owned(), it.id.clone()));
            clickable_tile(format!("eg-{}", it.id), 7.6, ev, rctx, cx)
                .when_some(img, |d, img| d.child(art_frame(rems(5.0), img)))
                .child(tile_caption(it.title.clone(), fg, true))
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
    let body: AnyElement =
        if kind == ChartKind::Donut {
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
        } else {
            let max_val = first
                .points
                .iter()
                .map(|(_, v)| v.abs())
                .fold(0.0_f64, f64::max)
                .max(1.0);
            let accent = tone_pill(first.tone).accent(cx).unwrap_or(t.primary);
            let (h_rem, cap, fill, show_lbls) = match kind {
                ChartKind::Sparkline => (2.0, 48, accent, false),
                ChartKind::Line => (4.2, 24, accent.opacity(0.65), true),
                _ => (5.0, 24, accent, true),
            };
            let bars =
                hrow(0.2)
                    .h(rems(h_rem))
                    .items_end()
                    .children(first.points.iter().take(cap).map(|(_, v)| {
                        div()
                            .flex_1()
                            .min_w(px(2.0))
                            .h(rems(0.15 + (h_rem - 0.25) * (v.abs() / max_val) as f32))
                            .rounded_t_sm()
                            .bg(fill)
                    }));
            vcol(0.2)
                .child(bars)
                .when(show_lbls, |col| {
                    col.child(hrow(0.2).children(
                        first.points.iter().take(cap).map(|(l, _)| {
                            tile_caption(l.clone(), t.muted_foreground, false).flex_1()
                        }),
                    ))
                })
                .into_any_element()
        };
    vcol(0.4)
        .when_some(title, |c, ttl| c.child(heading_xs(ttl.to_owned(), cx)))
        .child(body)
        .into_any_element()
}
