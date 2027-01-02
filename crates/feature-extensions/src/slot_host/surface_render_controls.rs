//! Interactive form controls and icon mapping for unified declarative
//! extension surfaces.

use gpui_kit::assets::IconName as I;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, StyledExt as _, h_flex};
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement as _, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_extensions::ui_slot::surface::{
    ButtonVariant, ChoiceNode, PickerNode, SelectOption, SurfaceNode, SurfaceNodeKind as K,
    TextFieldNode, ToggleNode,
};
use irori_ui::components::action_button::{CapsuleBtnExt as _, CapsuleBtnVariant, cap_btn_xs};
use irori_ui::components::ext_slot::is_safe_https_href;
use irori_ui::components::layout::{muted_xs, row_between};
use irori_ui::surface::hairline_color;

use super::{ExtSurfaceEvent, RenderCtx, emit, hrow, icon_el, on_emit, pill_chip, slot_eid, vcol};

pub(crate) fn surface_icon_name(name: &str) -> I {
    match name {
        "alert" | "alert-circle" => I::CircleAlert,
        "alert-triangle" => I::TriangleAlert,
        "archive" | "file" => I::FileArchive,
        "arrow-left" | "chevron-left" => I::ChevronLeft,
        "arrow-right" => I::ArrowRight,
        "chevron-right" => I::ChevronRight,
        "chevron-down" | "arrow-down" => I::ChevronDown,
        "chevron-up" | "arrow-up" => I::ChevronUp,
        "award" | "trophy" => I::Trophy,
        "check" => I::Check,
        "check-circle" => I::CircleCheck,
        "clock" | "calendar" => I::Clock,
        "cloud" => I::Cloud,
        "copy" => I::Copy,
        "database" | "server" => I::Database,
        "download" => I::Download,
        "edit" => I::Pencil,
        "external-link" | "globe" => I::ExternalLink,
        "eye" => I::Eye,
        "filter" => I::ListFilter,
        "folder" => I::Folder,
        "folder-open" => I::FolderOpen,
        "folder-plus" => I::FolderPlus,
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

fn labeled(label: Option<&str>, child: AnyElement, cx: &App) -> AnyElement {
    match label {
        Some(lbl) => vcol(0.25)
            .child(muted_xs(lbl.to_owned(), cx))
            .child(child)
            .into_any_element(),
        None => child,
    }
}

fn render_choice(
    id: &str,
    c: &ChoiceNode,
    segmented: bool,
    rctx: &RenderCtx,
    cx: &App,
) -> AnyElement {
    let ev = |o: &SelectOption| {
        ExtSurfaceEvent::Select(c.name.clone(), c.on_change.clone(), o.value.clone())
    };
    let ctrl: AnyElement = if segmented {
        h_flex()
            .w_full()
            .p_1()
            .gap_1()
            .rounded_full()
            .bg(cx.theme().background)
            .border_1()
            .border_color(hairline_color(cx))
            .children(c.options.iter().enumerate().map(|(i, o)| {
                let mut seg = pill_chip(
                    format!("seg-{id}-{i}"),
                    c.value.as_deref() == Some(o.value.as_str()),
                    None,
                    o.label.clone(),
                    true,
                    cx,
                );
                if !c.disabled {
                    seg = seg.cursor_pointer().on_click(on_emit(rctx, ev(o)));
                }
                seg
            }))
            .into_any_element()
    } else {
        hrow(0.3)
            .flex_wrap()
            .children(c.options.iter().enumerate().map(|(i, o)| {
                let var = if c.value.as_deref() == Some(o.value.as_str()) {
                    CapsuleBtnVariant::Primary
                } else {
                    CapsuleBtnVariant::Outline
                };
                cap_btn_xs(
                    slot_eid(format!("sel-{id}-{i}")),
                    var,
                    None,
                    o.label.clone().into(),
                    on_emit(rctx, ev(o)),
                )
                .off(c.disabled)
            }))
            .into_any_element()
    };
    labeled(c.label.as_deref(), ctrl, cx)
}

fn render_toggle(id: &str, f: &ToggleNode, is_cb: bool, rctx: &RenderCtx, cx: &App) -> AnyElement {
    let (rc, fld, act) = (rctx.clone(), f.name.clone(), f.on_change.clone());
    let on_ch = move |v: &bool, w: &mut Window, cx: &mut App| {
        emit(
            &rc,
            ExtSurfaceEvent::Toggle(fld.clone(), act.clone(), *v),
            w,
            cx,
        )
    };
    if is_cb {
        Checkbox::new(slot_eid(id.to_owned()))
            .label(f.label.clone())
            .checked(f.checked)
            .disabled(f.disabled)
            .on_change(on_ch)
            .into_any_element()
    } else {
        row_between()
            .gap(rems(0.75))
            .child(
                div()
                    .min_w_0()
                    .text_sm()
                    .text_color(cx.theme().foreground)
                    .child(f.label.clone()),
            )
            .child(
                Switch::new(slot_eid(id.to_owned()))
                    .checked(f.checked)
                    .disabled(f.disabled)
                    .accessibility_label(f.label.clone())
                    .on_change(on_ch),
            )
            .into_any_element()
    }
}

fn render_picker(
    id: &str,
    p: &PickerNode,
    is_file: bool,
    rctx: &RenderCtx,
    cx: &App,
) -> AnyElement {
    let ev = ExtSurfaceEvent::Pick(
        p.name.clone(),
        p.pick_id.clone(),
        is_file,
        p.on_pick.clone(),
    );
    let ic = if is_file {
        I::FileArchive
    } else {
        I::FolderOpen
    };
    let lbl = p
        .display
        .clone()
        .unwrap_or_else(|| p.pick_id.clone())
        .into();
    labeled(
        p.label.as_deref(),
        cap_btn_xs(
            slot_eid(id.to_owned()),
            CapsuleBtnVariant::Outline,
            Some(ic),
            lbl,
            on_emit(rctx, ev),
        )
        .into_any_element(),
        cx,
    )
}

fn render_text(
    id: &str,
    f: &TextFieldNode,
    is_search: bool,
    rctx: &RenderCtx,
    cx: &App,
) -> AnyElement {
    let t = cx.theme();
    let shown = if f.value.is_empty() {
        f.placeholder.as_deref().unwrap_or_default()
    } else {
        &f.value
    };
    let mut shell = hrow(0.35)
        .id(slot_eid(id.to_owned()))
        .px(rems(0.65))
        .py(rems(0.4))
        .items_center()
        .rounded_full()
        .border_1()
        .border_color(hairline_color(cx))
        .bg(t.background.opacity(0.65));
    if is_search {
        shell = shell.child(icon_el(I::Search, false, t.muted_foreground));
    }
    if !f.disabled {
        shell = shell.cursor_pointer().on_click(on_emit(
            rctx,
            ExtSurfaceEvent::TextEdit(f.name.clone(), f.on_change.clone(), f.value.clone()),
        ));
    }
    shell = shell.child(
        div()
            .min_w_0()
            .flex_1()
            .truncate()
            .text_sm()
            .text_color(if f.value.is_empty() {
                t.muted_foreground
            } else {
                t.foreground
            })
            .child(shown.to_owned()),
    );
    labeled(f.label.as_deref(), shell.into_any_element(), cx)
}

pub(super) fn render_control(node: &SurfaceNode, rctx: &RenderCtx, cx: &App) -> AnyElement {
    let (id, t) = (&node.id, cx.theme());
    match &node.kind {
        K::Switch(f) | K::Checkbox(f) => {
            render_toggle(id, f, matches!(node.kind, K::Checkbox(_)), rctx, cx)
        }
        K::Select(c) | K::Segmented(c) => {
            render_choice(id, c, matches!(node.kind, K::Segmented(_)), rctx, cx)
        }
        K::FolderPicker(p) | K::FilePicker(p) => {
            render_picker(id, p, matches!(node.kind, K::FilePicker(_)), rctx, cx)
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
            let mk = |sfx: &str, icon: I, next: f64| {
                let dbg = format!("{id}-{sfx}");
                let ev = ExtSurfaceEvent::Number(n.name.clone(), n.on_change.clone(), next);
                cap_btn_xs(
                    slot_eid(dbg.clone()),
                    CapsuleBtnVariant::Outline,
                    Some(icon),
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
                ButtonVariant::Primary => CapsuleBtnVariant::Primary,
                ButtonVariant::Secondary | ButtonVariant::Outline => CapsuleBtnVariant::Outline,
                ButtonVariant::Ghost => CapsuleBtnVariant::Ghost,
                ButtonVariant::Danger => CapsuleBtnVariant::Danger,
            };
            let ev = ExtSurfaceEvent::Action(b.action.clone(), b.confirm.clone().map(Into::into));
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
            let ic = l.icon.as_deref().map_or(I::ExternalLink, surface_icon_name);
            cap_btn_xs(
                slot_eid(id.clone()),
                CapsuleBtnVariant::Ghost,
                Some(ic),
                l.label.clone().into(),
                on_emit(rctx, ExtSurfaceEvent::Link(l.url.clone())),
            )
            .into_any_element()
        }
        K::Link(l) => muted_xs(l.label.clone(), cx).into_any_element(),
        _ => div().into_any_element(),
    }
}
