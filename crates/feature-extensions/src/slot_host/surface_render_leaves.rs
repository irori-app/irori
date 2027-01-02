//! Leaf, data, and chart (`bar`, `line`, `donut`, `sparkline`) renderers for
//! unified declarative extension surfaces.

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement as _, ObjectFit,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, div, px, relative, rems,
};
use irori_extensions::ui_slot::surface::{
    ChartKind, ChartSeries, DiffItem, ExternalGridItem, KvPair, ListItem, SurfaceNode, SurfaceSize,
    SurfaceTone, TableColumn, TableRow,
};
use irori_ui::components::action_button::{CapsuleBtnVariant, cap_btn_xs};
use irori_ui::components::ext_slot::normalized_progress;
use irori_ui::components::layout::{heading_xs, muted_xs, row_between};
use irori_ui::components::{Pill, PillTone};
use irori_ui::surface::hairline_color;

use super::{
    ExtSurfaceEvent, RenderCtx, controls, emit, resolve_game_card, resolve_image,
    surface_icon_name, tone_pill,
};

fn shell(cx: &App) -> gpui_kit::Div {
    v_flex()
        .w_full()
        .min_w_0()
        .rounded(rems(0.5))
        .border_1()
        .border_color(hairline_color(cx))
}

pub(super) fn render_leaf(node: &SurfaceNode, rctx: &RenderCtx, cx: &mut App) -> AnyElement {
    match node {
        SurfaceNode::Divider { .. } => div()
            .w_full()
            .h(px(1.0))
            .bg(hairline_color(cx))
            .into_any_element(),
        SurfaceNode::Spacer { size, .. } => {
            let r = match size {
                SurfaceSize::Sm => 0.35,
                SurfaceSize::Md => 0.75,
                SurfaceSize::Lg => 1.25,
            };
            div().h(rems(r)).into_any_element()
        }
        SurfaceNode::Text {
            text,
            tone,
            size,
            bold,
            ..
        } => {
            let theme = cx.theme();
            let color = if *tone == SurfaceTone::Muted {
                theme.muted_foreground
            } else {
                tone_pill(*tone).accent(cx).unwrap_or(theme.foreground)
            };
            let el = div().min_w_0().text_color(color).child(text.clone());
            let el = match size {
                SurfaceSize::Sm => el.text_xs(),
                SurfaceSize::Md => el.text_sm(),
                SurfaceSize::Lg => el.text_base(),
            };
            (if *bold { el.font_semibold() } else { el }).into_any_element()
        }
        SurfaceNode::Rich { id, markdown } => {
            irori_ui_dialogs::rich_text::rich_text_keyed(id.clone(), markdown)
        }
        SurfaceNode::Image { src, alt, size, .. } => {
            let h = rems(match size {
                SurfaceSize::Sm => 5.0,
                SurfaceSize::Md => 9.5,
                SurfaceSize::Lg => 14.0,
            });
            if let Some(img) = resolve_image(src, rctx, cx) {
                return div()
                    .w_full()
                    .h(h)
                    .rounded(rems(0.5))
                    .overflow_hidden()
                    .child(img.size_full().object_fit(ObjectFit::Cover))
                    .into_any_element();
            }
            let (muted_bg, muted_fg) = (cx.theme().muted.opacity(0.3), cx.theme().muted_foreground);
            h_flex()
                .w_full()
                .h(h)
                .rounded(rems(0.5))
                .bg(muted_bg)
                .border_1()
                .border_color(hairline_color(cx))
                .items_center()
                .justify_center()
                .gap(rems(0.4))
                .child(
                    Icon::new(IconName::Image)
                        .small()
                        .flex_shrink_0()
                        .text_color(muted_fg),
                )
                .child(muted_xs(alt.clone().unwrap_or_else(|| src.clone()), cx))
                .into_any_element()
        }
        SurfaceNode::Video { src, size, .. } => {
            let h = rems(match size {
                SurfaceSize::Sm => 6.0,
                SurfaceSize::Md => 10.5,
                SurfaceSize::Lg => 15.0,
            });
            h_flex()
                .w_full()
                .h(h)
                .rounded(rems(0.5))
                .bg(cx.theme().muted.opacity(0.35))
                .border_1()
                .border_color(hairline_color(cx))
                .items_center()
                .justify_center()
                .gap(rems(0.4))
                .child(Icon::new(IconName::Play).small().flex_shrink_0())
                .child(muted_xs(src.clone(), cx))
                .into_any_element()
        }
        SurfaceNode::Icon { name, tone, .. } => Icon::new(surface_icon_name(name))
            .small()
            .text_color(tone_pill(*tone).accent(cx).unwrap_or(cx.theme().foreground))
            .into_any_element(),
        SurfaceNode::Badge {
            text, tone, icon, ..
        } => {
            let mut p = Pill::tonal(text.clone().into(), tone_pill(*tone));
            if let Some(ic) = icon {
                p = p.icon(surface_icon_name(ic));
            }
            p.into_any_element()
        }
        SurfaceNode::Stat {
            label,
            value,
            detail,
            tone,
            ..
        } => {
            let theme = cx.theme();
            v_flex()
                .min_w_0()
                .p(rems(0.55))
                .rounded(rems(0.5))
                .bg(theme.muted.opacity(0.32))
                .gap(rems(0.15))
                .child(muted_xs(label.clone(), cx))
                .child(
                    div()
                        .text_base()
                        .font_semibold()
                        .text_color(tone_pill(*tone).accent(cx).unwrap_or(theme.foreground))
                        .child(value.clone()),
                )
                .when_some(detail.clone(), |c, d| c.child(muted_xs(d, cx)))
                .into_any_element()
        }
        SurfaceNode::Banner { .. } | SurfaceNode::Empty { .. } | SurfaceNode::Progress { .. } => {
            render_status_leaf(node, rctx, cx)
        }
        _ => render_data(node, rctx, cx),
    }
}

fn render_status_leaf(node: &SurfaceNode, rctx: &RenderCtx, cx: &mut App) -> AnyElement {
    let theme = cx.theme();
    match node {
        SurfaceNode::Banner {
            title,
            text,
            tone,
            icon,
            ..
        } => {
            let accent = tone_pill(*tone).accent(cx).unwrap_or(theme.primary);
            h_flex()
                .w_full()
                .min_w_0()
                .p(rems(0.6))
                .rounded(rems(0.55))
                .gap(rems(0.5))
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
                    v_flex()
                        .min_w_0()
                        .flex_1()
                        .gap(rems(0.15))
                        .when_some(title.clone(), |c, t| {
                            c.child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(theme.foreground)
                                    .child(t),
                            )
                        })
                        .child(
                            div()
                                .min_w_0()
                                .text_sm()
                                .text_color(theme.foreground)
                                .child(text.clone()),
                        ),
                )
                .into_any_element()
        }
        SurfaceNode::Empty {
            id,
            title,
            detail,
            icon,
            action_label,
            action,
        } => {
            let mut col = v_flex()
                .w_full()
                .py(rems(1.2))
                .px(rems(0.75))
                .items_center()
                .gap(rems(0.35))
                .child(
                    Icon::new(icon.as_deref().map_or(IconName::Puzzle, surface_icon_name))
                        .small()
                        .text_color(theme.muted_foreground),
                )
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .text_color(theme.foreground)
                        .child(title.clone()),
                )
                .when_some(detail.clone(), |c, d| c.child(muted_xs(d, cx)));
            if let (Some(lbl), Some(act)) = (action_label, action) {
                let (rc, act) = (rctx.clone(), act.clone());
                col = col.child(cap_btn_xs(
                    ElementId::Name(SharedString::from(format!("empty-{id}"))),
                    CapsuleBtnVariant::Outline,
                    None,
                    lbl.clone().into(),
                    move |_, w, cx| {
                        emit(
                            &rc,
                            ExtSurfaceEvent::Action {
                                action: act.clone(),
                                confirm: None,
                            },
                            w,
                            cx,
                        )
                    },
                ));
            }
            col.into_any_element()
        }
        SurfaceNode::Progress {
            label,
            value,
            indeterminate,
            ..
        } => {
            let frac = if *indeterminate {
                0.35
            } else {
                normalized_progress(value.unwrap_or(0.0) as f32)
            };
            v_flex()
                .w_full()
                .min_w_0()
                .gap(rems(0.25))
                .when_some(label.clone(), |c, l| c.child(muted_xs(l, cx)))
                .child(
                    div()
                        .w_full()
                        .h(rems(0.4))
                        .rounded_full()
                        .bg(theme.muted.opacity(0.45))
                        .overflow_hidden()
                        .child(
                            div()
                                .h_full()
                                .w(relative(frac))
                                .rounded_full()
                                .bg(theme.primary),
                        ),
                )
                .into_any_element()
        }
        _ => div().into_any_element(),
    }
}

fn render_data(node: &SurfaceNode, rctx: &RenderCtx, cx: &mut App) -> AnyElement {
    let theme = cx.theme();
    match node {
        SurfaceNode::Kv { items, .. } => v_flex()
            .w_full()
            .gap(rems(0.3))
            .children(items.iter().map(|p: &KvPair| {
                row_between()
                    .gap(rems(0.5))
                    .child(muted_xs(p.label.clone(), cx))
                    .child(
                        div()
                            .min_w_0()
                            .text_sm()
                            .text_color(tone_pill(p.tone).accent(cx).unwrap_or(theme.foreground))
                            .child(p.value.clone()),
                    )
            }))
            .into_any_element(),
        SurfaceNode::Diff { items, .. } => shell(cx)
            .children(items.iter().enumerate().map(|(i, d): (usize, &DiffItem)| {
                let mut r = row_between()
                    .px(rems(0.55))
                    .py(rems(0.35))
                    .gap(rems(0.5))
                    .child(
                        div()
                            .min_w_0()
                            .text_xs()
                            .font_medium()
                            .text_color(theme.foreground)
                            .child(d.label.clone()),
                    )
                    .child(
                        h_flex()
                            .gap(rems(0.35))
                            .items_center()
                            .child(Pill::tonal(d.before.clone().into(), PillTone::Danger))
                            .child(muted_xs("->", cx))
                            .child(Pill::tonal(d.after.clone().into(), PillTone::Success)),
                    );
                if i > 0 {
                    r = r.border_t_1().border_color(hairline_color(cx));
                }
                r
            }))
            .into_any_element(),
        SurfaceNode::List { items, .. } => render_list(items, rctx, cx),
        SurfaceNode::Table { columns, rows, .. } => render_table(columns, rows, rctx, cx),
        SurfaceNode::GameGrid {
            game_keys,
            on_select,
            ..
        } => render_game_grid(game_keys, on_select.as_deref(), rctx, cx),
        SurfaceNode::ExternalGrid {
            items, on_select, ..
        } => render_external_grid(items, on_select.as_deref(), rctx, cx),
        SurfaceNode::Chart {
            kind,
            title,
            series,
            ..
        } => render_chart(*kind, title.as_deref(), series, cx),
        SurfaceNode::Unsupported { raw_type, .. } => {
            Pill::tonal(format!("Unsupported: {raw_type}").into(), PillTone::Warning)
                .into_any_element()
        }
        _ => controls::render_control(node, rctx, cx),
    }
}

fn render_list(items: &[ListItem], rctx: &RenderCtx, cx: &App) -> AnyElement {
    let theme = cx.theme();
    shell(cx)
        .overflow_hidden()
        .children(items.iter().enumerate().map(|(i, it)| {
            let mut row = h_flex()
                .id(ElementId::Name(SharedString::from(format!(
                    "list-{}",
                    it.id
                ))))
                .w_full()
                .min_w_0()
                .px(rems(0.6))
                .py(rems(0.45))
                .gap(rems(0.5))
                .items_center()
                .justify_between();
            if i > 0 {
                row = row.border_t_1().border_color(hairline_color(cx));
            }
            if let Some(act) = &it.action {
                let (rc, act) = (rctx.clone(), act.clone());
                row = row
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.muted.opacity(0.35)))
                    .on_click(move |_, w, cx| {
                        emit(
                            &rc,
                            ExtSurfaceEvent::Action {
                                action: act.clone(),
                                confirm: None,
                            },
                            w,
                            cx,
                        )
                    });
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
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_sm()
                                    .text_color(theme.foreground)
                                    .child(it.title.clone()),
                            )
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
    let theme = cx.theme();
    shell(cx)
        .overflow_hidden()
        .child(
            h_flex()
                .w_full()
                .px(rems(0.55))
                .py(rems(0.35))
                .gap(rems(0.5))
                .bg(theme.muted.opacity(0.45))
                .children(cols.iter().map(|c| {
                    div()
                        .flex_1()
                        .w_0()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .font_semibold()
                        .text_color(theme.muted_foreground)
                        .child(c.label.clone())
                })),
        )
        .children(rows.iter().map(|r| {
            let mut line = h_flex()
                .id(ElementId::Name(SharedString::from(format!("tbl-{}", r.id))))
                .w_full()
                .px(rems(0.55))
                .py(rems(0.35))
                .gap(rems(0.5))
                .border_t_1()
                .border_color(hairline_color(cx));
            if let Some(act) = &r.action {
                let (rc, act) = (rctx.clone(), act.clone());
                line = line
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.muted.opacity(0.3)))
                    .on_click(move |_, w, cx| {
                        emit(
                            &rc,
                            ExtSurfaceEvent::Action {
                                action: act.clone(),
                                confirm: None,
                            },
                            w,
                            cx,
                        )
                    });
            }
            line.children(r.cells.iter().map(|c| {
                div()
                    .flex_1()
                    .w_0()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(theme.foreground)
                    .child(c.clone())
            }))
        }))
        .into_any_element()
}

fn render_game_grid(
    keys: &[String],
    on_select: Option<&str>,
    rctx: &RenderCtx,
    cx: &mut App,
) -> AnyElement {
    let cards: Vec<(&String, SharedString, Option<gpui_kit::Img>)> = keys
        .iter()
        .map(|k| {
            let (title, cover) =
                resolve_game_card(k, cx).unwrap_or_else(|| (k.clone().into(), None));
            (k, title, cover)
        })
        .collect();
    let theme = cx.theme();
    let border = hairline_color(cx);
    h_flex()
        .w_full()
        .flex_wrap()
        .gap(rems(0.5))
        .children(cards.into_iter().map(|(k, title, cover)| {
            let mut tile = v_flex()
                .id(ElementId::Name(SharedString::from(format!("gg-{k}"))))
                .w(rems(6.8))
                .gap(rems(0.25))
                .p(rems(0.3))
                .rounded(rems(0.55))
                .border_1()
                .border_color(border)
                .bg(theme.secondary.opacity(0.65));
            if let Some(act) = on_select {
                let (rc, act, gk) = (rctx.clone(), act.to_owned(), k.clone());
                tile = tile
                    .cursor_pointer()
                    .hover(|s| s.border_color(theme.primary))
                    .on_click(move |_, w, cx| {
                        emit(
                            &rc,
                            ExtSurfaceEvent::GameSelected {
                                action: act.clone(),
                                game_key: gk.clone(),
                            },
                            w,
                            cx,
                        )
                    });
            }
            let art = cover.map_or_else(
                || {
                    div()
                        .w_full()
                        .h(rems(8.5))
                        .rounded(rems(0.35))
                        .bg(theme.muted.opacity(0.35))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(Icon::new(IconName::Gamepad2).small())
                        .into_any_element()
                },
                |img| {
                    div()
                        .w_full()
                        .h(rems(8.5))
                        .rounded(rems(0.35))
                        .overflow_hidden()
                        .child(img.size_full().object_fit(ObjectFit::Cover))
                        .into_any_element()
                },
            );
            tile.child(art).child(
                div()
                    .w_full()
                    .truncate()
                    .text_xs()
                    .font_medium()
                    .text_color(theme.foreground)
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
    let cards: Vec<(&ExternalGridItem, Option<gpui_kit::Img>)> = items
        .iter()
        .map(|it| {
            let img = it
                .image
                .as_deref()
                .and_then(|src| resolve_image(src, rctx, cx));
            (it, img)
        })
        .collect();
    let theme = cx.theme();
    let border = hairline_color(cx);
    h_flex()
        .w_full()
        .flex_wrap()
        .gap(rems(0.5))
        .children(cards.into_iter().map(|(it, img)| {
            let mut tile = v_flex()
                .id(ElementId::Name(SharedString::from(format!("eg-{}", it.id))))
                .w(rems(7.6))
                .gap(rems(0.25))
                .p(rems(0.35))
                .rounded(rems(0.55))
                .border_1()
                .border_color(border)
                .bg(theme.secondary.opacity(0.65));
            if let Some(act) = on_select {
                let (rc, act, iid) = (rctx.clone(), act.to_owned(), it.id.clone());
                tile = tile
                    .cursor_pointer()
                    .hover(|s| s.border_color(theme.primary))
                    .on_click(move |_, w, cx| {
                        emit(
                            &rc,
                            ExtSurfaceEvent::ExternalSelected {
                                action: act.clone(),
                                item_id: iid.clone(),
                            },
                            w,
                            cx,
                        )
                    });
            }
            if let Some(img) = img {
                tile = tile.child(
                    div()
                        .w_full()
                        .h(rems(5.0))
                        .rounded(rems(0.35))
                        .overflow_hidden()
                        .child(img.size_full().object_fit(ObjectFit::Cover)),
                );
            }
            tile.child(
                div()
                    .w_full()
                    .truncate()
                    .text_xs()
                    .font_semibold()
                    .text_color(theme.foreground)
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
    let theme = cx.theme();
    let Some(first) = series.first() else {
        return div().into_any_element();
    };
    let max_val = first
        .points
        .iter()
        .map(|(_, v)| v.abs())
        .fold(0.0_f64, f64::max)
        .max(1.0);
    let accent = tone_pill(first.tone).accent(cx).unwrap_or(theme.primary);
    let body: AnyElement = match kind {
        ChartKind::Donut => {
            let total: f64 = first
                .points
                .iter()
                .map(|(_, v)| v.max(0.0))
                .sum::<f64>()
                .max(1.0);
            let pal = [
                theme.chart_1,
                theme.chart_2,
                theme.chart_3,
                theme.chart_4,
                theme.chart_5,
            ];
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
            let legend = h_flex().w_full().flex_wrap().gap(rems(0.45)).children(
                first.points.iter().enumerate().map(|(i, (l, v))| {
                    h_flex()
                        .gap(rems(0.25))
                        .items_center()
                        .child(div().size(rems(0.45)).rounded_full().bg(pal[i % pal.len()]))
                        .child(muted_xs(
                            format!("{l}: {:.0}%", (v.max(0.0) / total) * 100.0),
                            cx,
                        ))
                }),
            );
            v_flex()
                .w_full()
                .gap(rems(0.4))
                .child(bar)
                .child(legend)
                .into_any_element()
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
            let h_rem = if kind == ChartKind::Line { 4.2 } else { 5.0 };
            let bars = h_flex()
                .w_full()
                .h(rems(h_rem))
                .items_end()
                .gap(rems(0.25))
                .children(first.points.iter().take(24).map(|(_, v)| {
                    div()
                        .flex_1()
                        .min_w_0()
                        .h(rems(0.2 + (h_rem - 0.3) * (v.abs() / max_val) as f32))
                        .rounded_t_sm()
                        .bg(if kind == ChartKind::Line {
                            accent.opacity(0.65)
                        } else {
                            accent
                        })
                }));
            let labels =
                h_flex()
                    .w_full()
                    .gap(rems(0.25))
                    .children(first.points.iter().take(24).map(|(l, _)| {
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(l.clone())
                    }));
            v_flex()
                .w_full()
                .gap(rems(0.2))
                .child(bars)
                .child(labels)
                .into_any_element()
        }
    };
    v_flex()
        .w_full()
        .min_w_0()
        .gap(rems(0.4))
        .when_some(title, |c, t| c.child(heading_xs(t.to_owned(), cx)))
        .child(body)
        .into_any_element()
}
