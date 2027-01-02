//! Interactive form controls and icon mapping for unified declarative
//! extension surfaces.

use gpui_kit::assets::IconName;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex,
};
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement as _, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_extensions::ui_slot::surface::{
    ButtonVariant, ChoiceNode, PickerNode, SelectOption, SurfaceNode, SurfaceNodeKind as K,
    ToggleNode,
};
use irori_ui::components::action_button::{CapsuleBtnExt as _, CapsuleBtnVariant, cap_btn_xs};
use irori_ui::components::ext_slot::is_safe_https_href;
use irori_ui::components::layout::{muted_xs, row_between};
use irori_ui::surface::hairline_color;

use super::{ExtSurfaceEvent, RenderCtx, emit, hrow, on_emit, slot_eid, vcol};

pub(crate) fn surface_icon_name(name: &str) -> IconName {
    match name {
        "alert" | "alert-circle" => IconName::CircleAlert,
        "alert-triangle" => IconName::TriangleAlert,
        "archive" | "file" => IconName::FileArchive,
        "arrow-left" | "chevron-left" => IconName::ChevronLeft,
        "arrow-right" => IconName::ArrowRight,
        "chevron-right" => IconName::ChevronRight,
        "chevron-down" | "arrow-down" => IconName::ChevronDown,
        "chevron-up" | "arrow-up" => IconName::ChevronUp,
        "award" | "trophy" => IconName::Trophy,
        "check" => IconName::Check,
        "check-circle" => IconName::CircleCheck,
        "clock" | "calendar" => IconName::Clock,
        "cloud" => IconName::Cloud,
        "copy" => IconName::Copy,
        "database" | "server" => IconName::Database,
        "download" => IconName::Download,
        "edit" => IconName::Pencil,
        "external-link" | "globe" => IconName::ExternalLink,
        "eye" => IconName::Eye,
        "filter" => IconName::ListFilter,
        "folder" => IconName::Folder,
        "folder-open" => IconName::FolderOpen,
        "folder-plus" => IconName::FolderPlus,
        "gamepad" => IconName::Gamepad2,
        "grid" => IconName::LayoutGrid,
        "hard-drive" => IconName::HardDrive,
        "heart" => IconName::Heart,
        "help" => IconName::CircleQuestionMark,
        "home" => IconName::House,
        "image" => IconName::Image,
        "info" => IconName::Info,
        "layers" => IconName::Layers,
        "library" => IconName::LibraryBig,
        "link" => IconName::Link,
        "list" => IconName::List,
        "lock" => IconName::Lock,
        "minus" => IconName::Minus,
        "monitor" => IconName::Monitor,
        "news" | "rss" => IconName::Newspaper,
        "palette" => IconName::Palette,
        "pause" => IconName::Pause,
        "pin" => IconName::Pin,
        "play" => IconName::Play,
        "plus" => IconName::Plus,
        "refresh" | "sync" => IconName::RefreshCw,
        "save" => IconName::Save,
        "search" => IconName::Search,
        "settings" | "cog" | "wrench" => IconName::Settings,
        "shield" => IconName::ShieldAlert,
        "sliders" => IconName::SlidersHorizontal,
        "sparkle" => IconName::Sparkles,
        "star" => IconName::Star,
        "stop" => IconName::Square,
        "tag" => IconName::Tag,
        "terminal" | "code" => IconName::SquareTerminal,
        "trash" => IconName::Trash,
        "undo" => IconName::Undo2,
        "upload" => IconName::Upload,
        "user" => IconName::Users,
        "wifi" => IconName::Wifi,
        "x" => IconName::X,
        _ => IconName::Puzzle,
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
    let t = cx.theme();
    let ctrl: AnyElement = if segmented {
        h_flex()
            .w_full()
            .p_1()
            .gap_1()
            .rounded_full()
            .bg(t.background)
            .border_1()
            .border_color(hairline_color(cx))
            .children(
                c.options
                    .iter()
                    .enumerate()
                    .map(|(i, o): (usize, &SelectOption)| {
                        let sel = c.value.as_deref() == Some(o.value.as_str());
                        let mut seg = h_flex()
                            .id(slot_eid(format!("seg-{id}-{i}")))
                            .flex_1()
                            .w_0()
                            .min_w_0()
                            .items_center()
                            .justify_center()
                            .px(rems(0.5))
                            .py(rems(0.25))
                            .rounded_full()
                            .text_xs()
                            .font_medium()
                            .bg(if sel {
                                t.primary.opacity(0.18)
                            } else {
                                t.background
                            })
                            .text_color(if sel { t.primary } else { t.muted_foreground })
                            .child(o.label.clone());
                        if !c.disabled {
                            let ev = ExtSurfaceEvent::Select {
                                name: c.name.clone(),
                                action: c.on_change.clone(),
                                value: o.value.clone(),
                            };
                            seg = seg.cursor_pointer().on_click(on_emit(rctx, ev));
                        }
                        seg
                    }),
            )
            .into_any_element()
    } else {
        hrow(0.3)
            .flex_wrap()
            .children(
                c.options
                    .iter()
                    .enumerate()
                    .map(|(i, o): (usize, &SelectOption)| {
                        let var = if c.value.as_deref() == Some(o.value.as_str()) {
                            CapsuleBtnVariant::Primary
                        } else {
                            CapsuleBtnVariant::Outline
                        };
                        let ev = ExtSurfaceEvent::Select {
                            name: c.name.clone(),
                            action: c.on_change.clone(),
                            value: o.value.clone(),
                        };
                        cap_btn_xs(
                            slot_eid(format!("sel-{id}-{i}")),
                            var,
                            None,
                            o.label.clone().into(),
                            on_emit(rctx, ev),
                        )
                        .off(c.disabled)
                    }),
            )
            .into_any_element()
    };
    labeled(c.label.as_deref(), ctrl, cx)
}

fn render_toggle(id: &str, f: &ToggleNode, is_cb: bool, rctx: &RenderCtx, cx: &App) -> AnyElement {
    let (rc, fld, act) = (rctx.clone(), f.name.clone(), f.on_change.clone());
    let on_ch = move |v: &bool, w: &mut Window, cx: &mut App| {
        emit(
            &rc,
            ExtSurfaceEvent::Toggle {
                name: fld.clone(),
                action: act.clone(),
                value: *v,
            },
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
    let ev = ExtSurfaceEvent::Pick {
        name: p.name.clone(),
        pick_id: p.pick_id.clone(),
        is_file,
        action: p.on_pick.clone(),
    };
    let btn = cap_btn_xs(
        slot_eid(id.to_owned()),
        CapsuleBtnVariant::Outline,
        Some(if is_file {
            IconName::FileArchive
        } else {
            IconName::FolderOpen
        }),
        p.display
            .clone()
            .unwrap_or_else(|| p.pick_id.clone())
            .into(),
        on_emit(rctx, ev),
    );
    labeled(p.label.as_deref(), btn.into_any_element(), cx)
}

pub(super) fn render_control(node: &SurfaceNode, rctx: &RenderCtx, cx: &App) -> AnyElement {
    let (id, t) = (&node.id, cx.theme());
    match &node.kind {
        K::Switch(f) | K::Checkbox(f) => {
            render_toggle(id, f, matches!(node.kind, K::Checkbox(_)), rctx, cx)
        }
        K::Number {
            name,
            label,
            value,
            min,
            max,
            step,
            disabled,
            on_change,
        } => {
            let step = step.filter(|s| *s > 0.0).unwrap_or(1.0);
            let clamp = |v: f64| {
                min.map_or(v, |lo| v.max(lo))
                    .min(max.unwrap_or(f64::INFINITY))
            };
            let mk = |sfx: &str, icon: IconName, next: f64| {
                let dbg = format!("{id}-{sfx}");
                let ev = ExtSurfaceEvent::Number {
                    name: name.clone(),
                    action: on_change.clone(),
                    value: next,
                };
                cap_btn_xs(
                    slot_eid(dbg.clone()),
                    CapsuleBtnVariant::Outline,
                    Some(icon),
                    SharedString::new_static(""),
                    on_emit(rctx, ev),
                )
                .debug(dbg)
                .off(*disabled)
            };
            let row = h_flex()
                .gap(rems(0.35))
                .items_center()
                .child(mk("dec", IconName::Minus, clamp(*value - step)))
                .child(
                    div()
                        .min_w(rems(3.2))
                        .text_center()
                        .text_sm()
                        .font_medium()
                        .text_color(t.foreground)
                        .child(format!("{value}")),
                )
                .child(mk("inc", IconName::Plus, clamp(*value + step)));
            labeled(label.as_deref(), row.into_any_element(), cx)
        }
        K::Select(c) | K::Segmented(c) => {
            render_choice(id, c, matches!(node.kind, K::Segmented(_)), rctx, cx)
        }
        K::TextInput { .. } | K::Search { .. } => render_text(node, rctx, cx),
        K::FolderPicker(p) | K::FilePicker(p) => {
            render_picker(id, p, matches!(node.kind, K::FilePicker(_)), rctx, cx)
        }
        K::Button {
            label,
            variant,
            icon,
            disabled,
            action,
            confirm,
        } => {
            let v = match variant {
                ButtonVariant::Primary => CapsuleBtnVariant::Primary,
                ButtonVariant::Secondary | ButtonVariant::Outline => CapsuleBtnVariant::Outline,
                ButtonVariant::Ghost => CapsuleBtnVariant::Ghost,
                ButtonVariant::Danger => CapsuleBtnVariant::Danger,
            };
            let ev = ExtSurfaceEvent::Action {
                action: action.clone(),
                confirm: confirm.clone().map(Into::into),
            };
            cap_btn_xs(
                slot_eid(id.clone()),
                v,
                icon.as_deref().map(surface_icon_name),
                label.clone().into(),
                on_emit(rctx, ev),
            )
            .debug(id.clone())
            .off(*disabled)
            .into_any_element()
        }
        K::Link { label, url, icon } => {
            if !is_safe_https_href(url) {
                return muted_xs(label.clone(), cx).into_any_element();
            }
            let ic = icon
                .as_deref()
                .map_or(IconName::ExternalLink, surface_icon_name);
            cap_btn_xs(
                slot_eid(id.clone()),
                CapsuleBtnVariant::Ghost,
                Some(ic),
                label.clone().into(),
                on_emit(rctx, ExtSurfaceEvent::Link(url.clone())),
            )
            .into_any_element()
        }
        _ => div().into_any_element(),
    }
}

fn render_text(node: &SurfaceNode, rctx: &RenderCtx, cx: &App) -> AnyElement {
    let (name, label, value, placeholder, disabled, is_search, on_change) = match &node.kind {
        K::TextInput {
            name,
            label,
            value,
            placeholder,
            disabled,
            on_change,
        } => (
            name,
            label.as_deref(),
            value,
            placeholder.as_deref(),
            *disabled,
            false,
            on_change,
        ),
        K::Search {
            name,
            value,
            placeholder,
            on_change,
            ..
        } => (
            name,
            None,
            value,
            placeholder.as_deref(),
            false,
            true,
            on_change,
        ),
        _ => return div().into_any_element(),
    };
    let t = cx.theme();
    let shown = if value.is_empty() {
        placeholder.unwrap_or_default()
    } else {
        value
    };
    let mut shell = hrow(0.35)
        .id(slot_eid(node.id.clone()))
        .px(rems(0.65))
        .py(rems(0.4))
        .items_center()
        .rounded_full()
        .border_1()
        .border_color(hairline_color(cx))
        .bg(t.background.opacity(0.65));
    if is_search {
        shell = shell.child(
            Icon::new(IconName::Search)
                .xsmall()
                .flex_shrink_0()
                .text_color(t.muted_foreground),
        );
    }
    if !disabled {
        shell = shell.cursor_pointer().on_click(on_emit(
            rctx,
            ExtSurfaceEvent::TextEdit {
                name: name.clone(),
                action: on_change.clone(),
                value: value.clone(),
            },
        ));
    }
    shell = shell.child(
        div()
            .min_w_0()
            .flex_1()
            .truncate()
            .text_sm()
            .text_color(if value.is_empty() {
                t.muted_foreground
            } else {
                t.foreground
            })
            .child(shown.to_owned()),
    );
    labeled(label, shell.into_any_element(), cx)
}
