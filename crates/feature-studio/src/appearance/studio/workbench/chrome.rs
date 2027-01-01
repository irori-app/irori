//! Visual presentation of the existing command model. Keep the same IDs,
//! hints and command order for pointer, keyboard, controller and AccessKit.
use super::*;
use crate::host::style::KeyboardFocusable as _;
use gpui_kit::{
    Div, StatefulInteractiveElement as _, WeakEntity,
    component::{Icon, Sizable as _},
};

fn glyph(action: &Action) -> Option<I> {
    Some(match action {
        Action::Legacy => I::LayoutGrid,
        Action::Restore => I::RotateCcw,
        Action::Pane(Pane::Structure) => I::Layers,
        Action::Pane(Pane::Design) => I::SlidersHorizontal,
        Action::Pane(Pane::Motion) => I::Play,
        Action::Pane(Pane::Preview) => I::Monitor,
        Action::Destinations => I::LayoutDashboard,
        Action::Styles => I::Palette,
        _ => return None,
    })
}

fn layer_icon(kind: Kind) -> I {
    use gpui_kit::assets::IconName;
    match kind {
        Kind::Column => IconName::LayoutPanelLeft,
        Kind::Row => IconName::Rows3,
        Kind::Grid | Kind::Cards => IconName::LayoutGrid,
        Kind::Cover | Kind::Artwork => IconName::Image,
        Kind::Banner | Kind::Hero => IconName::PanelTop,
        Kind::Title | Kind::Logo => IconName::FileText,
        Kind::Information => IconName::Info,
        Kind::Actions => IconName::Play,
        Kind::Achievements => IconName::Trophy,
        Kind::Widget | Kind::Extensions => IconName::Package,
        Kind::Media => IconName::Images,
        _ => IconName::Layers,
    }
}

pub(super) fn heading(label: SharedString, icon: I, cx: &App) -> Div {
    h_flex()
        .w_full()
        .gap_2()
        .py_2()
        .border_b_1()
        .border_color(cx.theme().border)
        .child(
            Icon::new(icon)
                .small()
                .text_color(cx.theme().muted_foreground),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_sm()
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .child(label),
        )
}

pub(super) fn command(
    position: (usize, usize),
    b: &OptionButton,
    focused: bool,
    busy: bool,
    labels: bool,
    view: &WeakEntity<Sheet>,
    cx: &App,
) -> gpui_kit::Stateful<Div> {
    let row = position.0;
    let theme = cx.theme();
    let disabled = busy || b.read_only() || b.error.is_some();
    let accent = theme.primary;
    let is_value = b.origin.is_some() && b.label.contains(" · ");
    let mut cell = h_flex()
        .min_w_0()
        .max_w_full()
        .gap_1()
        .rounded_md()
        .text_sm()
        .px_2()
        .py_1()
        .border_1()
        .border_color(if focused {
            theme.ring
        } else {
            theme.border.opacity(0.)
        })
        .when(b.active && !is_value, |d| {
            d.bg(accent.opacity(0.14))
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
        })
        .when(b.active && !focused && b.layer.is_some(), |d| {
            d.border_color(accent.opacity(0.55))
        })
        .when(
            !b.active && row >= MENU_ROWS && b.layer.is_none() && !is_value,
            |d| d.bg(theme.secondary.opacity(0.65)),
        )
        .when(disabled && !is_value && !b.active, |d| {
            d.text_color(theme.muted_foreground)
        });
    if let Some((title, depth, kind)) = &b.layer {
        cell = cell
            .w_full()
            .gap_1()
            .pr_1()
            .pl(rems(0.18 + (*depth).min(5) as f32 * 0.42))
            .child(
                Icon::new(layer_icon(*kind))
                    .small()
                    .text_color(if b.active {
                        accent
                    } else {
                        theme.muted_foreground
                    }),
            )
            .when(b.label.starts_with('✓'), |d| d.child("✓"))
            .child(div().min_w_0().flex_1().truncate().child(title.clone()))
            .when(b.draggable, |d| {
                d.child(
                    Icon::new(I::GripVertical)
                        .xsmall()
                        .text_color(theme.muted_foreground),
                )
            });
    } else if is_value && let Some((name, value)) = b.label.split_once(" · ") {
        cell = cell
            .flex_1()
            .justify_between()
            .child(div().min_w_0().truncate().child(name.to_owned()))
            .child(
                div()
                    .flex_shrink_0()
                    .rounded_sm()
                    .px_1()
                    .bg(if b.active {
                        accent.opacity(0.14)
                    } else {
                        theme.background.opacity(0.7)
                    })
                    .child(value.to_owned()),
            );
    } else {
        if let Some(icon) = glyph(&b.action) {
            cell = cell.child(Icon::new(icon).small());
        }
        if !matches!(b.action, Action::Legacy | Action::Restore)
            && (!matches!(b.action, Action::Pane(_)) || labels)
        {
            cell = cell.child(div().min_w_0().truncate().child(b.label.clone()));
        }
    }
    bind(cell, position, b, busy, view, cx)
}

pub(super) fn bind(
    cell: Div,
    position: (usize, usize),
    b: &OptionButton,
    busy: bool,
    view: &WeakEntity<Sheet>,
    cx: &App,
) -> gpui_kit::Stateful<Div> {
    let (row, col) = position;
    let tag = if matches!(b.action, Action::Number(_)) {
        format!("scene-number-{row}")
    } else {
        format!("scene-option-{row}-{col}")
    };
    let disabled = busy || b.read_only() || b.error.is_some();
    let accent = cx.theme().primary;
    let hover = accent.opacity(0.1);
    let hint = b.hint();
    let owner = view.clone();
    let action = b.action.clone();
    cell.id(ElementId::Name(tag.clone().into()))
        .role(gpui_kit::Role::Button)
        .accessibility_id(tag.clone())
        .aria_label(hint.clone())
        .map(|el| {
            if matches!(b.action, Action::Fold(_)) {
                el.aria_expanded(b.active)
            } else {
                el.aria_selected(b.active)
            }
        })
        .debug_selector(move || tag.clone())
        .tooltip(move |w, cx| crate::host::tooltip::plain(hint.clone(), w, cx))
        .when(!disabled, |el| {
            el.keyboard_focusable(cx)
                .cursor_pointer()
                .hover(move |d| d.bg(hover).border_color(accent))
                .on_click(move |_, w, cx| {
                    let Some(owner) = owner.upgrade() else { return };
                    owner.update(cx, |ed, cx| {
                        if let Some(s) = &mut ed.studio {
                            s.work.cursor = s.work.area(w).map(|_| position);
                        }
                        ed.invoke(action.clone(), w, cx);
                    })
                })
        })
}

impl Sheet {
    pub(in crate::appearance) fn status_bar(
        view: &Entity<Self>,
        window: &Window,
        cx: &App,
    ) -> Option<AnyElement> {
        let sheet = view.read(cx);
        let s = sheet.studio.as_ref()?;
        let ws = &s.work;
        if !matches!(s.pane, Page::Layout | Page::Looks) || ws.prepared.is_none() || ws.legacy {
            return None;
        }
        let rem = crate::host::theme::preview_rem(
            false,
            sheet.preview_design(s).draft.desktop.typography,
            cx,
        )
        .unwrap_or_else(|| window.rem_size().into());
        let (width, height) = ws.sample_size(s.width, rem);
        let mut row = h_flex()
            .min_w_0()
            .gap_1()
            .child(muted(cx, format!("{width} × {height}")).mr_2());
        if s.pane == Page::Layout {
            for (id, text, zoom) in [
                ("studio-zoom-out", "−".into(), ws.zoom.saturating_sub(5)),
                ("studio-zoom-reset", format!("{}%", ws.zoom).into(), 100),
                ("studio-zoom-in", "+".into(), ws.zoom + 5),
            ] {
                let owner = view.clone();
                let tip = format!("{} · {zoom}%", t("ui.media.in")).into();
                row = row.child(
                    CapsuleBtn::ghost(id, text)
                        .debug(id)
                        .tip_a11y(tip)
                        .off(sheet.busy || !(75..=250).contains(&zoom))
                        .on_press(move |_, w, cx| {
                            owner.update(cx, |ed, cx| ed.invoke(Action::Zoom(zoom), w, cx))
                        }),
                );
            }
        } else {
            row = row.child(muted(cx, format!("{}%", ws.zoom)));
        }
        Some(row.into_any_element())
    }
}
