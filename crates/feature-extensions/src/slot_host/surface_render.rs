//! Leaf, data, chart, and interactive control renderers for unified declarative
//! extension surfaces (`page`, `widget`, `dialog`, `wizard`, `sheet`, `overlay`).

use gpui_kit::assets::IconName as I;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Div, Img, InteractiveElement as _, IntoElement as _, ObjectFit,
    ParentElement as _, Rems, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, div, px, relative, rems,
};
use irori_extensions::ui_slot::surface::{
    ButtonVariant, ChartKind, ChartSeries, ChoiceNode, ExternalGridItem, ListItem, MediaNode,
    SurfaceNode, SurfaceNodeKind as K, SurfaceSize, TableColumn, TableRow, TextFieldNode,
    ToggleNode,
};
use irori_ui::components::action_button::{
    CapsuleBtnExt as _, CapsuleBtnVariant as BtnV, cap_btn_xs,
};
use irori_ui::components::ext_slot::{ExtSlotWidget, is_safe_https_href, render_ext_slot_widget};
use irori_ui::components::layout::{heading_xs, muted_xs, row_between};
use irori_ui::components::{Pill, PillTone, status_banner};
use irori_ui::surface::hairline_color;
use serde_json::{Value, json};

use super::{
    ExtSurfaceEvent as Ev, RenderCtx, emit, hrow, icon_el, on_emit, pill_chip, resolve_game,
    resolve_image, slot_eid, tone_fg, tone_pill, txt_sm, vcol,
};

pub(crate) fn surface_icon_name(name: &str) -> I {
    match name {
        "alert" | "alert-circle" => I::CircleAlert,
        "alert-triangle" => I::TriangleAlert,
        "archive" | "file" => I::FileArchive,
        "arrow-left" | "chevron-left" => I::ChevronLeft,
        "arrow-right" | "chevron-right" => I::ChevronRight,
        "chevron-down" | "arrow-down" => I::ChevronDown,
        "chevron-up" | "arrow-up" => I::ChevronUp,
        "award" | "trophy" => I::Trophy,
        "check" | "check-circle" => I::Check,
        "clock" | "calendar" => I::Clock,
        "cloud" => I::Cloud,
        "copy" => I::Copy,
        "database" | "server" => I::Database,
        "download" => I::Download,
        "edit" => I::Pencil,
        "external-link" | "globe" => I::ExternalLink,
        "eye" => I::Eye,
        "filter" => I::ListFilter,
        "folder" | "folder-open" | "folder-plus" => I::FolderOpen,
        "gamepad" => I::Gamepad2,
        "grid" => I::LayoutGrid,
        "hard-drive" => I::HardDrive,
        "heart" => I::Heart,
        "help" => I::CircleQuestionMark,
        "home" => I::House,
        "image" => I::Image,
        "info" => I::Info,
        "layers" => I::Layers,
        "library" => I::LibraryBig,
        "link" => I::Link,
        "list" => I::List,
        "lock" => I::Lock,
        "minus" => I::Minus,
        "monitor" => I::Monitor,
        "news" | "rss" => I::Newspaper,
        "palette" => I::Palette,
        "pause" => I::Pause,
        "pin" => I::Pin,
        "play" => I::Play,
        "plus" => I::Plus,
        "refresh" | "sync" => I::RefreshCw,
        "save" => I::Save,
        "search" => I::Search,
        "settings" | "cog" | "wrench" => I::Settings,
        "shield" => I::ShieldAlert,
        "sliders" => I::SlidersHorizontal,
        "sparkle" => I::Sparkles,
        "star" => I::Star,
        "stop" => I::Square,
        "tag" => I::Tag,
        "terminal" | "code" => I::SquareTerminal,
        "trash" => I::Trash,
        "undo" => I::Undo2,
        "upload" => I::Upload,
        "user" => I::Users,
        "wifi" => I::Wifi,
        "x" => I::X,
        _ => I::Puzzle,
    }
}

fn sz(s: SurfaceSize, sm: f32, md: f32, lg: f32) -> Rems {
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
fn labeled(label: Option<&str>, child: AnyElement, cx: &App) -> AnyElement {
    match label {
        Some(l) => vcol(0.25)
            .child(muted_xs(l.to_owned(), cx))
            .child(child)
            .into_any_element(),
        None => child,
    }
}
fn media_box(h: Rems, ic: I, lbl: String, cx: &App) -> AnyElement {
    let t = cx.theme();
    hrow(0.4)
        .h(h)
        .rounded(rems(0.5))
        .bg(t.muted.opacity(0.32))
        .border_1()
        .border_color(hairline_color(cx))
        .items_center()
        .justify_center()
        .child(icon_el(ic, true, t.muted_foreground))
        .child(muted_xs(lbl, cx))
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

fn render_media(m: &MediaNode, video: bool, rctx: &RenderCtx, cx: &mut App) -> AnyElement {
    let h = if video {
        sz(m.size, 6.0, 10.5, 15.0)
    } else {
        sz(m.size, 5.0, 9.5, 14.0)
    };
    if !video && let Some(img) = resolve_image(&m.src, rctx, cx) {
        return art_frame(h, img).rounded(rems(0.5)).into_any_element();
    }
    let lbl = if video {
        m.src.clone()
    } else {
        m.alt.clone().unwrap_or_else(|| m.src.clone())
    };
    media_box(h, if video { I::Play } else { I::Image }, lbl, cx)
}

pub(super) fn render_leaf(node: &SurfaceNode, rctx: &RenderCtx, cx: &mut App) -> AnyElement {
    let (id, t) = (&node.id, cx.theme());
    match &node.kind {
        K::Divider => div()
            .w_full()
            .h(px(1.0))
            .bg(hairline_color(cx))
            .into_any_element(),
        K::Spacer { size } => div().h(sz(*size, 0.35, 0.75, 1.25)).into_any_element(),
        K::Text(tx) => {
            let base = match tx.size {
                SurfaceSize::Sm => div().text_xs(),
                SurfaceSize::Md => div().text_sm(),
                SurfaceSize::Lg => div().text_base(),
            };
            let el = base
                .min_w_0()
                .text_color(tone_fg(tx.tone, cx))
                .child(tx.text.clone());
            (if tx.bold { el.font_semibold() } else { el }).into_any_element()
        }
        K::Rich { markdown } => irori_ui_dialogs::rich_text::rich_text_keyed(id.clone(), markdown),
        K::Image(m) | K::Video(m) => render_media(m, matches!(node.kind, K::Video(_)), rctx, cx),
        K::Icon(ic) => {
            icon_el(surface_icon_name(&ic.name), true, tone_fg(ic.tone, cx)).into_any_element()
        }
        K::Badge(b) => {
            let mut p = Pill::tonal(b.text.clone().into(), tone_pill(b.tone));
            if let Some(ic) = b.icon.as_deref() {
                p = p.icon(surface_icon_name(ic));
            }
            p.into_any_element()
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
            let msg = c
                .title
                .as_ref()
                .map_or_else(|| c.text.clone(), |ttl| format!("{ttl} · {}", c.text));
            status_banner(
                id.clone().into(),
                c.icon.as_deref().map_or(I::Info, surface_icon_name),
                tone_pill(c.tone),
                msg.into(),
                None,
                cx,
            )
        }
        K::Empty(c) => {
            let mut col = vcol(0.35)
                .py(rems(1.2))
                .px(rems(0.75))
                .items_center()
                .child(icon_el(
                    c.icon.as_deref().map_or(I::Puzzle, surface_icon_name),
                    true,
                    t.muted_foreground,
                ))
                .child(txt_sm(
                    c.title.clone().unwrap_or_default(),
                    t.foreground,
                    true,
                ))
                .when_some(c.detail.clone(), |el, d| el.child(muted_xs(d, cx)));
            if let (Some(lbl), Some(act)) = (&c.action_label, &c.action) {
                col = col.child(cap_btn_xs(
                    slot_eid(format!("empty-{id}")),
                    BtnV::Outline,
                    None,
                    lbl.clone().into(),
                    on_emit(rctx, Ev::Action(act.clone(), None)),
                ));
            }
            col.into_any_element()
        }
        K::Progress(p) => {
            let w = ExtSlotWidget::Progress {
                label: p.label.clone().map(Into::into),
                value: if p.indeterminate {
                    0.35
                } else {
                    p.value.unwrap_or(0.0) as f32
                },
            };
            render_ext_slot_widget(id, &w, None, cx)
        }
        K::Kv { items } => {
            let w = ExtSlotWidget::Column {
                children: items
                    .iter()
                    .map(|p| ExtSlotWidget::metric(p.label.clone(), p.value.clone()))
                    .collect(),
            };
            render_ext_slot_widget(id, &w, None, cx)
        }
        K::Unsupported { raw_type } => {
            Pill::tonal(format!("Unsupported: {raw_type}").into(), PillTone::Warning)
                .into_any_element()
        }
        _ => render_data(node, rctx, cx),
    }
}

fn render_data(node: &SurfaceNode, rctx: &RenderCtx, cx: &mut App) -> AnyElement {
    let t = cx.theme();
    match &node.kind {
        K::Diff { items } => shell(cx)
            .children(items.iter().enumerate().map(|(i, d)| {
                let pills = h_flex()
                    .gap(rems(0.35))
                    .items_center()
                    .child(Pill::tonal(d.before.clone().into(), PillTone::Danger))
                    .child(muted_xs("->", cx))
                    .child(Pill::tonal(d.after.clone().into(), PillTone::Success));
                row_between()
                    .px(rems(0.55))
                    .py(rems(0.35))
                    .gap(rems(0.5))
                    .when(i > 0, |r| r.border_t_1().border_color(hairline_color(cx)))
                    .child(txt_sm(d.label.clone(), t.foreground, false))
                    .child(pills)
            }))
            .into_any_element(),
        K::List { items } => render_list(items, rctx, cx),
        K::Table { columns, rows } => render_table(columns, rows, rctx, cx),
        K::GameGrid {
            game_keys,
            on_select,
        } => {
            let cards = game_keys
                .iter()
                .map(|k| {
                    let (ttl, img) =
                        resolve_game(k, false, cx).unwrap_or_else(|| (k.clone().into(), None));
                    (
                        format!("gg-{k}"),
                        ttl,
                        None,
                        None,
                        img,
                        on_select
                            .as_ref()
                            .map(|a| Ev::GameSelected(a.clone(), k.clone())),
                    )
                })
                .collect();
            render_cards_grid(cards, 6.8, 8.5, rctx, cx)
        }
        K::ExternalGrid { items, on_select } => {
            let cards = items
                .iter()
                .map(|it: &ExternalGridItem| {
                    let img = it.image.as_deref().and_then(|s| resolve_image(s, rctx, cx));
                    (
                        format!("eg-{}", it.id),
                        it.title.clone().into(),
                        it.subtitle.clone(),
                        it.badge.clone(),
                        img,
                        on_select
                            .as_ref()
                            .map(|a| Ev::ExternalSelected(a.clone(), it.id.clone())),
                    )
                })
                .collect();
            render_cards_grid(cards, 7.6, 5.0, rctx, cx)
        }
        K::Chart {
            kind,
            title,
            series,
        } => render_chart(&node.id, *kind, title.as_deref(), series, cx),
        _ => render_control(node, rctx, cx),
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
                    .on_click(on_emit(rctx, Ev::Action(a.clone(), None)));
            }
            let body = v_flex()
                .min_w_0()
                .flex_1()
                .child(txt_sm(it.title.clone(), t.foreground, false))
                .when_some(it.subtitle.clone(), |c, s| c.child(muted_xs(s, cx)));
            let left = h_flex()
                .min_w_0()
                .flex_1()
                .gap(rems(0.45))
                .items_center()
                .when_some(it.icon.as_deref(), |r, ic| {
                    r.child(Icon::new(surface_icon_name(ic)).small().flex_shrink_0())
                })
                .child(body);
            row.child(left).when_some(it.badge.clone(), |r, b| {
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
                    .on_click(on_emit(rctx, Ev::Action(a.clone(), None)))
                    .child(line)
                    .into_any_element(),
                None => line,
            }
        }))
        .into_any_element()
}

type GridCard = (
    String,
    SharedString,
    Option<String>,
    Option<String>,
    Option<Img>,
    Option<Ev>,
);

fn render_cards_grid(
    cards: Vec<GridCard>,
    w: f32,
    img_h: f32,
    rctx: &RenderCtx,
    cx: &App,
) -> AnyElement {
    let t = cx.theme();
    hrow(0.5)
        .flex_wrap()
        .children(cards.into_iter().map(|(id, title, sub, badge, img, ev)| {
            let mut box_el = v_flex()
                .id(slot_eid(id))
                .w(rems(w))
                .gap(rems(0.25))
                .p(rems(0.32))
                .rounded(rems(0.55))
                .border_1()
                .border_color(hairline_color(cx))
                .bg(t.secondary.opacity(0.65));
            if let Some(ev) = ev {
                let p = t.primary;
                box_el = box_el
                    .cursor_pointer()
                    .hover(move |s| s.border_color(p))
                    .on_click(on_emit(rctx, ev));
            }
            let art = img.map_or_else(
                || media_box(rems(img_h), I::Gamepad2, String::new(), cx),
                |i| art_frame(rems(img_h), i).into_any_element(),
            );
            box_el
                .child(art)
                .child(
                    div()
                        .w_full()
                        .truncate()
                        .text_xs()
                        .font_medium()
                        .text_color(t.foreground)
                        .child(title),
                )
                .when_some(sub, |c, s| c.child(muted_xs(s, cx)))
                .when_some(badge, |c, b| {
                    c.child(Pill::tonal(b.into(), PillTone::Neutral))
                })
        }))
        .into_any_element()
}

fn render_chart(
    id: &str,
    kind: ChartKind,
    title: Option<&str>,
    series: &[ChartSeries],
    cx: &App,
) -> AnyElement {
    let (t, Some(first)) = (cx.theme(), series.first()) else {
        return div().into_any_element();
    };
    let body: AnyElement = match kind {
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
        ChartKind::Sparkline => {
            let w = ExtSlotWidget::Sparkline {
                values: first
                    .points
                    .iter()
                    .take(48)
                    .map(|(_, v)| v.abs().clamp(0.0, f64::from(u16::MAX)) as u16)
                    .collect(),
                label: title.map(|s| s.to_owned().into()),
            };
            return render_ext_slot_widget(id, &w, None, cx);
        }
        ChartKind::Bar | ChartKind::Line => {
            let tone = tone_pill(first.tone);
            let w = ExtSlotWidget::BarChart {
                bars: first
                    .points
                    .iter()
                    .take(24)
                    .map(|(l, v)| (l.clone().into(), v.abs() as f32, tone))
                    .collect(),
                height_rem: if kind == ChartKind::Line { 4.2 } else { 5.0 },
            };
            render_ext_slot_widget(id, &w, None, cx)
        }
    };
    vcol(0.4)
        .when_some(title, |c, ttl| c.child(heading_xs(ttl.to_owned(), cx)))
        .child(body)
        .into_any_element()
}

fn render_choice(id: &str, c: &ChoiceNode, seg: bool, rctx: &RenderCtx, cx: &App) -> AnyElement {
    let ev = |val: &str| {
        Ev::Field(
            c.name.clone(),
            c.on_change.clone(),
            Value::String(val.to_owned()),
        )
    };
    let ctrl: AnyElement = if seg {
        h_flex()
            .w_full()
            .p_1()
            .gap_1()
            .rounded_full()
            .bg(cx.theme().background)
            .border_1()
            .border_color(hairline_color(cx))
            .children(c.options.iter().enumerate().map(|(i, o)| {
                let s = pill_chip(
                    format!("seg-{id}-{i}"),
                    c.value.as_deref() == Some(o.value.as_str()),
                    None,
                    o.label.clone(),
                    true,
                    cx,
                );
                if c.disabled {
                    s
                } else {
                    s.cursor_pointer().on_click(on_emit(rctx, ev(&o.value)))
                }
            }))
            .into_any_element()
    } else {
        hrow(0.3)
            .flex_wrap()
            .children(c.options.iter().enumerate().map(|(i, o)| {
                let v = if c.value.as_deref() == Some(o.value.as_str()) {
                    BtnV::Primary
                } else {
                    BtnV::Outline
                };
                cap_btn_xs(
                    slot_eid(format!("sel-{id}-{i}")),
                    v,
                    None,
                    o.label.clone().into(),
                    on_emit(rctx, ev(&o.value)),
                )
                .off(c.disabled)
            }))
            .into_any_element()
    };
    labeled(c.label.as_deref(), ctrl, cx)
}

fn render_toggle(id: &str, f: &ToggleNode, cb: bool, rctx: &RenderCtx, cx: &App) -> AnyElement {
    let (rc, fld, act) = (rctx.clone(), f.name.clone(), f.on_change.clone());
    let on_ch = move |v: &bool, w: &mut Window, cx: &mut App| {
        emit(
            &rc,
            Ev::Field(fld.clone(), act.clone(), Value::Bool(*v)),
            w,
            cx,
        )
    };
    if cb {
        Checkbox::new(slot_eid(id.to_owned()))
            .label(f.label.clone())
            .checked(f.checked)
            .disabled(f.disabled)
            .on_change(on_ch)
            .into_any_element()
    } else {
        let sw = Switch::new(slot_eid(id.to_owned()))
            .checked(f.checked)
            .disabled(f.disabled)
            .accessibility_label(f.label.clone())
            .on_change(on_ch);
        row_between()
            .gap(rems(0.75))
            .child(txt_sm(f.label.clone(), cx.theme().foreground, false))
            .child(sw)
            .into_any_element()
    }
}

fn render_text(
    id: &str,
    f: &TextFieldNode,
    search: bool,
    rctx: &RenderCtx,
    cx: &App,
) -> AnyElement {
    let t = cx.theme();
    let shown = if f.value.is_empty() {
        f.placeholder.as_deref().unwrap_or_default()
    } else {
        &f.value
    };
    let mut s = hrow(0.35)
        .id(slot_eid(id.to_owned()))
        .px(rems(0.65))
        .py(rems(0.4))
        .items_center()
        .rounded_full()
        .border_1()
        .border_color(hairline_color(cx))
        .bg(t.background.opacity(0.65));
    if search {
        s = s.child(icon_el(I::Search, false, t.muted_foreground));
    }
    if !f.disabled {
        s = s.cursor_pointer().on_click(on_emit(
            rctx,
            Ev::Field(
                f.name.clone(),
                f.on_change.clone(),
                Value::String(f.value.clone()),
            ),
        ));
    }
    let col = if f.value.is_empty() {
        t.muted_foreground
    } else {
        t.foreground
    };
    labeled(
        f.label.as_deref(),
        s.child(
            div()
                .min_w_0()
                .flex_1()
                .truncate()
                .text_sm()
                .text_color(col)
                .child(shown.to_owned()),
        )
        .into_any_element(),
        cx,
    )
}

fn render_control(node: &SurfaceNode, rctx: &RenderCtx, cx: &App) -> AnyElement {
    let (id, t) = (&node.id, cx.theme());
    match &node.kind {
        K::Switch(f) | K::Checkbox(f) => {
            render_toggle(id, f, matches!(node.kind, K::Checkbox(_)), rctx, cx)
        }
        K::Select(c) | K::Segmented(c) => {
            render_choice(id, c, matches!(node.kind, K::Segmented(_)), rctx, cx)
        }
        K::FolderPicker(p) | K::FilePicker(p) => {
            let file = matches!(node.kind, K::FilePicker(_));
            let ev = Ev::Pick(p.name.clone(), p.pick_id.clone(), file, p.on_pick.clone());
            let lbl = p
                .display
                .clone()
                .unwrap_or_else(|| p.pick_id.clone())
                .into();
            let ic = Some(if file { I::FileArchive } else { I::FolderOpen });
            labeled(
                p.label.as_deref(),
                cap_btn_xs(
                    slot_eid(id.to_owned()),
                    BtnV::Outline,
                    ic,
                    lbl,
                    on_emit(rctx, ev),
                )
                .into_any_element(),
                cx,
            )
        }
        K::TextInput(f) | K::Search(f) => {
            render_text(id, f, matches!(node.kind, K::Search(_)), rctx, cx)
        }
        K::Number(n) => {
            let step = n.step.filter(|s| *s > 0.0).unwrap_or(1.0);
            let clamp = |v: f64| {
                n.min
                    .map_or(v, |lo| v.max(lo))
                    .min(n.max.unwrap_or(f64::INFINITY))
            };
            let mk = |sfx: &str, ic: I, next: f64| {
                let dbg = format!("{id}-{sfx}");
                let ev = Ev::Field(n.name.clone(), n.on_change.clone(), json!(next));
                cap_btn_xs(
                    slot_eid(dbg.clone()),
                    BtnV::Outline,
                    Some(ic),
                    SharedString::new_static(""),
                    on_emit(rctx, ev),
                )
                .debug(dbg)
                .off(n.disabled)
            };
            let row = h_flex()
                .gap(rems(0.35))
                .items_center()
                .child(mk("dec", I::Minus, clamp(n.value - step)))
                .child(
                    div()
                        .min_w(rems(3.2))
                        .text_center()
                        .text_sm()
                        .font_medium()
                        .text_color(t.foreground)
                        .child(format!("{}", n.value)),
                )
                .child(mk("inc", I::Plus, clamp(n.value + step)));
            labeled(n.label.as_deref(), row.into_any_element(), cx)
        }
        K::Button(b) => {
            let v = match b.variant {
                ButtonVariant::Primary => BtnV::Primary,
                ButtonVariant::Secondary | ButtonVariant::Outline => BtnV::Outline,
                ButtonVariant::Ghost => BtnV::Ghost,
                ButtonVariant::Danger => BtnV::Danger,
            };
            let ev = Ev::Action(b.action.clone(), b.confirm.clone().map(Into::into));
            cap_btn_xs(
                slot_eid(id.clone()),
                v,
                b.icon.as_deref().map(surface_icon_name),
                b.label.clone().into(),
                on_emit(rctx, ev),
            )
            .debug(id.clone())
            .off(b.disabled)
            .into_any_element()
        }
        K::Link(l) if is_safe_https_href(&l.url) => {
            let ic = Some(l.icon.as_deref().map_or(I::ExternalLink, surface_icon_name));
            cap_btn_xs(
                slot_eid(id.clone()),
                BtnV::Ghost,
                ic,
                l.label.clone().into(),
                on_emit(rctx, Ev::Link(l.url.clone())),
            )
            .into_any_element()
        }
        K::Link(l) => muted_xs(l.label.clone(), cx).into_any_element(),
        _ => div().into_any_element(),
    }
}
