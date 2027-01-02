//! Interactive form controls and icon mapping for unified declarative
//! extension surfaces.

use gpui_kit::assets::IconName;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_extensions::ui_slot::surface::{ButtonVariant, SelectOption, SurfaceNode};
use irori_ui::components::action_button::{CapsuleBtnExt as _, CapsuleBtnVariant, cap_btn_xs};
use irori_ui::components::ext_slot::is_safe_https_href;
use irori_ui::components::layout::{muted_xs, row_between};
use irori_ui::surface::hairline_color;

use super::{ExtSurfaceEvent, RenderCtx, emit};

/// Map a validated declarative icon name onto a native [`IconName`].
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
        Some(lbl) => v_flex()
            .w_full()
            .min_w_0()
            .gap(rems(0.25))
            .child(muted_xs(lbl.to_owned(), cx))
            .child(child)
            .into_any_element(),
        None => child,
    }
}

struct ChoiceArgs<'a> {
    id: &'a str,
    name: &'a str,
    label: Option<&'a str>,
    value: Option<&'a str>,
    options: &'a [SelectOption],
    segmented: bool,
    disabled: bool,
    on_change: Option<&'a str>,
}

struct TextArgs<'a> {
    id: &'a str,
    name: &'a str,
    label: Option<&'a str>,
    value: &'a str,
    placeholder: Option<&'a str>,
    disabled: bool,
    is_search: bool,
    on_change: Option<&'a str>,
}

fn render_choice(a: ChoiceArgs<'_>, rctx: &RenderCtx, cx: &App) -> AnyElement {
    let ChoiceArgs {
        id,
        name,
        label,
        value,
        options,
        segmented,
        disabled,
        on_change,
    } = a;
    let ctrl: AnyElement = if segmented {
        let theme = cx.theme();
        h_flex()
            .w_full()
            .p_1()
            .gap_1()
            .rounded_full()
            .bg(theme.background)
            .border_1()
            .border_color(hairline_color(cx))
            .children(options.iter().enumerate().map(|(i, o)| {
                let sel = value == Some(o.value.as_str());
                let (rc, fld, act, val) = (
                    rctx.clone(),
                    name.to_owned(),
                    on_change.map(str::to_owned),
                    o.value.clone(),
                );
                let mut seg = h_flex()
                    .id(ElementId::Name(SharedString::from(format!("seg-{id}-{i}"))))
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
                        theme.primary.opacity(0.18)
                    } else {
                        theme.background
                    })
                    .text_color(if sel {
                        theme.primary
                    } else {
                        theme.muted_foreground
                    })
                    .child(o.label.clone());
                if !disabled {
                    seg = seg.cursor_pointer().on_click(move |_, w, cx| {
                        emit(
                            &rc,
                            ExtSurfaceEvent::Select {
                                name: fld.clone(),
                                action: act.clone(),
                                value: val.clone(),
                            },
                            w,
                            cx,
                        )
                    });
                }
                seg
            }))
            .into_any_element()
    } else {
        h_flex()
            .w_full()
            .flex_wrap()
            .gap(rems(0.3))
            .children(options.iter().enumerate().map(|(i, o)| {
                let sel = value == Some(o.value.as_str());
                let (rc, fld, act, val) = (
                    rctx.clone(),
                    name.to_owned(),
                    on_change.map(str::to_owned),
                    o.value.clone(),
                );
                cap_btn_xs(
                    ElementId::Name(SharedString::from(format!("sel-{id}-{i}"))),
                    if sel {
                        CapsuleBtnVariant::Primary
                    } else {
                        CapsuleBtnVariant::Outline
                    },
                    None,
                    o.label.clone().into(),
                    move |_, w, cx| {
                        emit(
                            &rc,
                            ExtSurfaceEvent::Select {
                                name: fld.clone(),
                                action: act.clone(),
                                value: val.clone(),
                            },
                            w,
                            cx,
                        )
                    },
                )
                .off(disabled)
            }))
            .into_any_element()
    };
    labeled(label, ctrl, cx)
}

fn render_text_or_search(a: TextArgs<'_>, rctx: &RenderCtx, cx: &App) -> AnyElement {
    let TextArgs {
        id,
        name,
        label,
        value,
        placeholder,
        disabled,
        is_search,
        on_change,
    } = a;
    let theme = cx.theme();
    let shown = if value.is_empty() {
        placeholder.unwrap_or_default()
    } else {
        value
    };
    let (rc, fld, act, cur) = (
        rctx.clone(),
        name.to_owned(),
        on_change.map(str::to_owned),
        value.to_owned(),
    );
    let mut shell = h_flex()
        .id(ElementId::Name(SharedString::from(id.to_owned())))
        .w_full()
        .min_w_0()
        .px(rems(0.65))
        .py(rems(0.4))
        .gap(rems(0.35))
        .items_center()
        .rounded_full()
        .border_1()
        .border_color(hairline_color(cx))
        .bg(theme.background.opacity(0.65));
    if is_search {
        shell = shell.child(
            Icon::new(IconName::Search)
                .xsmall()
                .flex_shrink_0()
                .text_color(theme.muted_foreground),
        );
    }
    if !disabled {
        shell = shell.cursor_pointer().on_click(move |_, w, cx| {
            emit(
                &rc,
                ExtSurfaceEvent::TextEdit {
                    name: fld.clone(),
                    action: act.clone(),
                    value: cur.clone(),
                },
                w,
                cx,
            )
        });
    }
    shell = shell.child(
        div()
            .min_w_0()
            .flex_1()
            .truncate()
            .text_sm()
            .text_color(if value.is_empty() {
                theme.muted_foreground
            } else {
                theme.foreground
            })
            .child(shown.to_owned()),
    );
    labeled(label, shell.into_any_element(), cx)
}

pub(super) fn render_control(node: &SurfaceNode, rctx: &RenderCtx, cx: &App) -> AnyElement {
    match node {
        SurfaceNode::Switch { .. } | SurfaceNode::Checkbox { .. } | SurfaceNode::Number { .. } => {
            render_toggle_or_number(node, rctx, cx)
        }
        SurfaceNode::Select {
            id,
            name,
            label,
            value,
            options,
            disabled,
            on_change,
        } => render_choice(
            ChoiceArgs {
                id,
                name,
                label: label.as_deref(),
                value: value.as_deref(),
                options,
                segmented: false,
                disabled: *disabled,
                on_change: on_change.as_deref(),
            },
            rctx,
            cx,
        ),
        SurfaceNode::Segmented {
            id,
            name,
            label,
            value,
            options,
            disabled,
            on_change,
            ..
        } => render_choice(
            ChoiceArgs {
                id,
                name,
                label: label.as_deref(),
                value: value.as_deref(),
                options,
                segmented: true,
                disabled: *disabled,
                on_change: on_change.as_deref(),
            },
            rctx,
            cx,
        ),
        SurfaceNode::TextInput {
            id,
            name,
            label,
            value,
            placeholder,
            disabled,
            on_change,
        } => render_text_or_search(
            TextArgs {
                id,
                name,
                label: label.as_deref(),
                value,
                placeholder: placeholder.as_deref(),
                disabled: *disabled,
                is_search: false,
                on_change: on_change.as_deref(),
            },
            rctx,
            cx,
        ),
        SurfaceNode::Search {
            id,
            name,
            value,
            placeholder,
            on_change,
            ..
        } => render_text_or_search(
            TextArgs {
                id,
                name,
                label: None,
                value,
                placeholder: placeholder.as_deref(),
                disabled: false,
                is_search: true,
                on_change: on_change.as_deref(),
            },
            rctx,
            cx,
        ),
        _ => render_picker_or_action(node, rctx, cx),
    }
}

fn render_toggle_or_number(node: &SurfaceNode, rctx: &RenderCtx, cx: &App) -> AnyElement {
    let theme = cx.theme();
    match node {
        SurfaceNode::Switch {
            id,
            name,
            label,
            checked,
            disabled,
            on_change,
        }
        | SurfaceNode::Checkbox {
            id,
            name,
            label,
            checked,
            disabled,
            on_change,
        } => {
            let (rc, fld, act) = (rctx.clone(), name.clone(), on_change.clone());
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
            let eid = ElementId::Name(SharedString::from(id.clone()));
            if matches!(node, SurfaceNode::Checkbox { .. }) {
                Checkbox::new(eid)
                    .label(label.clone())
                    .checked(*checked)
                    .disabled(*disabled)
                    .on_change(on_ch)
                    .into_any_element()
            } else {
                row_between()
                    .gap(rems(0.75))
                    .child(
                        div()
                            .min_w_0()
                            .text_sm()
                            .text_color(theme.foreground)
                            .child(label.clone()),
                    )
                    .child(
                        Switch::new(eid)
                            .checked(*checked)
                            .disabled(*disabled)
                            .accessibility_label(label.clone())
                            .on_change(on_ch),
                    )
                    .into_any_element()
            }
        }
        SurfaceNode::Number {
            id,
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
            let mk = |suffix: &str, icon: IconName, next: f64| {
                let (rc, fld, act) = (rctx.clone(), name.clone(), on_change.clone());
                let dbg = format!("{id}-{suffix}");
                cap_btn_xs(
                    ElementId::Name(SharedString::from(dbg.clone())),
                    CapsuleBtnVariant::Outline,
                    Some(icon),
                    SharedString::new_static(""),
                    move |_, w, cx| {
                        emit(
                            &rc,
                            ExtSurfaceEvent::Number {
                                name: fld.clone(),
                                action: act.clone(),
                                value: next,
                            },
                            w,
                            cx,
                        )
                    },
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
                        .text_color(theme.foreground)
                        .child(format!("{value}")),
                )
                .child(mk("inc", IconName::Plus, clamp(*value + step)));
            labeled(label.as_deref(), row.into_any_element(), cx)
        }
        _ => div().into_any_element(),
    }
}

fn render_picker_or_action(node: &SurfaceNode, rctx: &RenderCtx, cx: &App) -> AnyElement {
    match node {
        SurfaceNode::FolderPicker {
            id,
            name,
            label,
            pick_id,
            display,
            on_pick,
            ..
        }
        | SurfaceNode::FilePicker {
            id,
            name,
            label,
            pick_id,
            display,
            on_pick,
            ..
        } => {
            let is_file = matches!(node, SurfaceNode::FilePicker { .. });
            let (rc, fld, pid, act) =
                (rctx.clone(), name.clone(), pick_id.clone(), on_pick.clone());
            let btn = cap_btn_xs(
                ElementId::Name(SharedString::from(id.clone())),
                CapsuleBtnVariant::Outline,
                Some(if is_file {
                    IconName::FileArchive
                } else {
                    IconName::FolderOpen
                }),
                display.clone().unwrap_or_else(|| pick_id.clone()).into(),
                move |_, w, cx| {
                    emit(
                        &rc,
                        ExtSurfaceEvent::Pick {
                            name: fld.clone(),
                            pick_id: pid.clone(),
                            is_file,
                            action: act.clone(),
                        },
                        w,
                        cx,
                    )
                },
            );
            labeled(label.as_deref(), btn.into_any_element(), cx)
        }
        SurfaceNode::Button {
            id,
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
            let (rc, act, conf) = (
                rctx.clone(),
                action.clone(),
                confirm.clone().map(Into::into),
            );
            cap_btn_xs(
                ElementId::Name(SharedString::from(id.clone())),
                v,
                icon.as_deref().map(surface_icon_name),
                label.clone().into(),
                move |_, w, cx| {
                    emit(
                        &rc,
                        ExtSurfaceEvent::Action {
                            action: act.clone(),
                            confirm: conf.clone(),
                        },
                        w,
                        cx,
                    )
                },
            )
            .debug(id.clone())
            .off(*disabled)
            .into_any_element()
        }
        SurfaceNode::Link {
            id,
            label,
            url,
            icon,
        } => {
            if !is_safe_https_href(url) {
                return muted_xs(label.clone(), cx).into_any_element();
            }
            let (rc, href) = (rctx.clone(), url.clone());
            cap_btn_xs(
                ElementId::Name(SharedString::from(id.clone())),
                CapsuleBtnVariant::Ghost,
                Some(
                    icon.as_deref()
                        .map_or(IconName::ExternalLink, surface_icon_name),
                ),
                label.clone().into(),
                move |_, w, cx| emit(&rc, ExtSurfaceEvent::Link(href.clone()), w, cx),
            )
            .into_any_element()
        }
        _ => div().into_any_element(),
    }
}
