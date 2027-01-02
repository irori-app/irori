//! Interactive form controls and icon mapping for unified declarative
//! extension surfaces (`irori-ui-kit`).

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};

use super::{
    ExtSurfaceActionFn, ExtSurfaceEvent, ExtSurfaceNode, ExtSurfaceRenderCtx, leaves,
    surface_icon_name,
};
use crate::components::action_button::{CapsuleBtnExt as _, CapsuleBtnVariant, cap_btn_xs};
use crate::components::form_controls::{SegmentSpec, segmented_rail};
use crate::components::layout::{muted_xs, row_between};
use crate::components::pill::Pill;
use crate::components::pill::PillTone;
use crate::surface::hairline_color;

/// Declarative option item shared by `Select` and `Segmented` controls.
#[derive(Clone, Debug, PartialEq)]
pub struct SurfaceOption {
    pub value: String,
    pub label: SharedString,
    pub icon: Option<String>,
    pub tone: PillTone,
}

/// Visual emphasis for a declarative `Segmented` control.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceSegmentVariant {
    Default,
    Compact,
    Scale,
}

fn emit_toggle(
    cb: &Option<ExtSurfaceActionFn>,
    name: &str,
    on_change: Option<&str>,
) -> impl Fn(&bool, &mut Window, &mut App) + 'static {
    let cb = cb.clone();
    let field = name.to_owned();
    let action = on_change.map(str::to_owned);
    move |val: &bool, window: &mut Window, cx: &mut App| {
        if let Some(cb) = &cb {
            cb(
                ExtSurfaceEvent::Toggle {
                    name: field.clone(),
                    action: action.clone(),
                    value: *val,
                },
                window,
                cx,
            );
        }
    }
}

struct ToggleSpec<'a> {
    id: &'a str,
    name: &'a str,
    label: &'a SharedString,
    checked: bool,
    disabled: bool,
    on_change: Option<&'a str>,
}

fn render_switch_control(
    spec: ToggleSpec<'_>,
    on_event: &Option<ExtSurfaceActionFn>,
    cx: &App,
) -> AnyElement {
    let el_id = ElementId::Name(SharedString::from(spec.id.to_owned()));
    row_between()
        .gap(rems(0.75))
        .child(
            div()
                .min_w_0()
                .text_sm()
                .text_color(cx.theme().foreground)
                .child(spec.label.clone()),
        )
        .child(
            Switch::new(el_id)
                .checked(spec.checked)
                .disabled(spec.disabled)
                .accessibility_label(spec.label.clone())
                .on_change(emit_toggle(on_event, spec.name, spec.on_change)),
        )
        .into_any_element()
}

fn render_checkbox_control(
    spec: ToggleSpec<'_>,
    on_event: &Option<ExtSurfaceActionFn>,
) -> AnyElement {
    Checkbox::new(ElementId::Name(SharedString::from(spec.id.to_owned())))
        .label(spec.label.clone())
        .checked(spec.checked)
        .disabled(spec.disabled)
        .on_change(emit_toggle(on_event, spec.name, spec.on_change))
        .into_any_element()
}

struct NumberCtrlSpec<'a> {
    id: &'a str,
    name: &'a str,
    label: Option<&'a SharedString>,
    value: f64,
    min: Option<f64>,
    max: Option<f64>,
    step: f64,
    disabled: bool,
    on_change: Option<&'a str>,
}

struct SegmentedCtrlSpec<'a> {
    id: &'a str,
    name: &'a str,
    label: Option<&'a SharedString>,
    value: Option<&'a str>,
    options: &'a [SurfaceOption],
    variant: SurfaceSegmentVariant,
    disabled: bool,
    on_change: Option<&'a str>,
}

fn render_number_control(
    spec: NumberCtrlSpec<'_>,
    on_event: &Option<ExtSurfaceActionFn>,
    cx: &App,
) -> AnyElement {
    let NumberCtrlSpec {
        id,
        name,
        label,
        value,
        min,
        max,
        step,
        disabled,
        on_change,
    } = spec;
    let step = if step.is_finite() && step > 0.0 {
        step
    } else {
        1.0
    };
    let dec_val = min.map_or(value - step, |lo| (value - step).max(lo));
    let inc_val = max.map_or(value + step, |hi| (value + step).min(hi));
    let can_dec = !disabled && min.is_none_or(|lo| value > lo);
    let can_inc = !disabled && max.is_none_or(|hi| value < hi);

    let make_step = |suffix: &str, txt: &'static str, next_v: f64, enabled: bool| {
        let cb = on_event.clone();
        let field = name.to_owned();
        let action = on_change.map(str::to_owned);
        let btn_id = format!("{id}-{suffix}");
        cap_btn_xs(
            ElementId::Name(btn_id.clone().into()),
            CapsuleBtnVariant::Outline,
            None,
            SharedString::new_static(txt),
            move |_, window, cx| {
                if let Some(cb) = &cb {
                    cb(
                        ExtSurfaceEvent::Number {
                            name: field.clone(),
                            action: action.clone(),
                            value: next_v,
                        },
                        window,
                        cx,
                    );
                }
            },
        )
        .off(!enabled)
        .debug(btn_id)
    };

    let formatted = if (value.fract()).abs() < 1e-6 {
        format!("{}", value as i64)
    } else {
        format!("{value:.2}")
    };
    let stepper = h_flex()
        .items_center()
        .gap(rems(0.35))
        .child(make_step("dec", "-", dec_val, can_dec))
        .child(
            div()
                .min_w(rems(3.0))
                .text_center()
                .text_sm()
                .text_color(cx.theme().foreground)
                .child(formatted),
        )
        .child(make_step("inc", "+", inc_val, can_inc));

    match label {
        Some(lbl) => row_between()
            .gap(rems(0.75))
            .child(muted_xs(lbl.clone(), cx))
            .child(stepper)
            .into_any_element(),
        None => stepper.into_any_element(),
    }
}

fn render_segmented_control(
    spec: SegmentedCtrlSpec<'_>,
    on_event: &Option<ExtSurfaceActionFn>,
    cx: &App,
) -> AnyElement {
    let SegmentedCtrlSpec {
        id,
        name,
        label,
        value,
        options,
        variant,
        disabled,
        on_change,
    } = spec;
    let active_idx = value
        .and_then(|v| options.iter().position(|o| o.value == v))
        .unwrap_or(0);
    let specs: Vec<SegmentSpec> = options
        .iter()
        .map(|o| SegmentSpec {
            label: o.label.clone(),
            icon: o.icon.as_deref().map(surface_icon_name),
            tooltip: None,
            disabled,
        })
        .collect();
    let values: Vec<String> = options.iter().map(|o| o.value.clone()).collect();
    let cb = on_event.clone();
    let field = name.to_owned();
    let action = on_change.map(str::to_owned);
    let rail = if variant == SurfaceSegmentVariant::Default && specs.len() <= 5 {
        segmented_rail(
            "ext-surface-seg",
            &specs,
            active_idx,
            disabled,
            Rc::new(move |idx, window, cx| {
                if let (Some(cb), Some(val)) = (&cb, values.get(idx)) {
                    cb(
                        ExtSurfaceEvent::Select {
                            name: field.clone(),
                            action: action.clone(),
                            value: val.clone(),
                        },
                        window,
                        cx,
                    );
                }
            }),
            cx,
        )
    } else {
        render_option_chips(id, name, value, options, disabled, on_change, on_event)
    };
    with_opt_label(label, rail, rems(0.3), cx)
}

fn with_opt_label(
    label: Option<&SharedString>,
    child: AnyElement,
    gap: gpui_kit::Rems,
    cx: &App,
) -> AnyElement {
    match label {
        Some(lbl) => v_flex()
            .w_full()
            .gap(gap)
            .child(muted_xs(lbl.clone(), cx))
            .child(child)
            .into_any_element(),
        None => child,
    }
}

pub(super) fn render_option_chips(
    id: &str,
    name: &str,
    value: Option<&str>,
    options: &[SurfaceOption],
    disabled: bool,
    on_change: Option<&str>,
    on_event: &Option<ExtSurfaceActionFn>,
) -> AnyElement {
    h_flex()
        .flex_wrap()
        .gap(rems(0.3))
        .children(options.iter().enumerate().map(|(i, opt)| {
            let selected = value == Some(opt.value.as_str());
            let cb = on_event.clone();
            let field = name.to_owned();
            let action = on_change.map(str::to_owned);
            let val = opt.value.clone();
            let btn_id = format!("{id}-opt-{i}");
            let var = if selected {
                CapsuleBtnVariant::Primary
            } else {
                CapsuleBtnVariant::Outline
            };
            cap_btn_xs(
                ElementId::Name(btn_id.clone().into()),
                var,
                opt.icon.as_deref().map(surface_icon_name),
                opt.label.clone(),
                move |_, window, cx| {
                    if let Some(cb) = &cb {
                        cb(
                            ExtSurfaceEvent::Select {
                                name: field.clone(),
                                action: action.clone(),
                                value: val.clone(),
                            },
                            window,
                            cx,
                        );
                    }
                },
            )
            .off(disabled)
            .debug(btn_id)
        }))
        .into_any_element()
}

struct PickerSpec<'a> {
    id: &'a str,
    name: &'a str,
    label: Option<&'a SharedString>,
    pick_id: &'a str,
    display: Option<&'a SharedString>,
    is_file: bool,
    on_pick: Option<&'a str>,
}

fn render_picker_control(
    spec: PickerSpec<'_>,
    on_event: &Option<ExtSurfaceActionFn>,
    cx: &App,
) -> AnyElement {
    let PickerSpec {
        id,
        name,
        label,
        pick_id,
        display,
        is_file,
        on_pick,
    } = spec;
    let cb = on_event.clone();
    let field = name.to_owned();
    let pid = pick_id.to_owned();
    let action = on_pick.map(str::to_owned);
    let btn_id = format!("{id}-pick");
    let icon = if is_file {
        IconName::FileArchive
    } else {
        IconName::FolderOpen
    };
    let shown = display
        .cloned()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| SharedString::from(pick_id.to_owned()));
    let pill = h_flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .gap(rems(0.4))
        .px(rems(0.65))
        .py(rems(0.35))
        .rounded_full()
        .border_1()
        .border_color(hairline_color(cx))
        .bg(cx.theme().background)
        .child(Icon::new(icon).xsmall().flex_shrink_0())
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_xs()
                .text_color(cx.theme().foreground)
                .child(shown),
        );
    let row = h_flex()
        .w_full()
        .items_center()
        .gap(rems(0.45))
        .child(pill)
        .child(
            cap_btn_xs(
                ElementId::Name(btn_id.clone().into()),
                CapsuleBtnVariant::Outline,
                Some(icon),
                SharedString::new_static("..."),
                move |_, window, cx| {
                    if let Some(cb) = &cb {
                        cb(
                            ExtSurfaceEvent::Pick {
                                name: field.clone(),
                                pick_id: pid.clone(),
                                is_file,
                                action: action.clone(),
                            },
                            window,
                            cx,
                        );
                    }
                },
            )
            .debug(btn_id),
        );
    with_opt_label(label, row.into_any_element(), rems(0.25), cx)
}

struct TextFieldSpec<'a> {
    id: &'a str,
    name: &'a str,
    label: Option<&'a SharedString>,
    value: &'a SharedString,
    placeholder: Option<&'a SharedString>,
    is_search: bool,
    disabled: bool,
    on_submit: Option<&'a str>,
}

fn render_text_field_stub(
    spec: TextFieldSpec<'_>,
    on_event: &Option<ExtSurfaceActionFn>,
    cx: &App,
) -> AnyElement {
    let TextFieldSpec {
        id,
        name,
        label,
        value,
        placeholder,
        is_search,
        disabled,
        on_submit,
    } = spec;
    let shown = if value.is_empty() {
        placeholder.cloned().unwrap_or_default()
    } else {
        value.clone()
    };
    let text_color = if value.is_empty() {
        cx.theme().muted_foreground
    } else {
        cx.theme().foreground
    };
    let cb = on_event.clone();
    let field = name.to_owned();
    let cur = value.to_string();
    let action = on_submit.map(str::to_owned);
    let field_el = h_flex()
        .id(ElementId::Name(SharedString::from(id.to_owned())))
        .w_full()
        .min_w_0()
        .items_center()
        .gap(rems(0.4))
        .px(rems(0.75))
        .py(rems(0.4))
        .rounded_full()
        .border_1()
        .border_color(hairline_color(cx))
        .bg(cx.theme().background)
        .when(disabled, |d| d.opacity(0.5))
        .when(is_search, |d| {
            d.child(Icon::new(IconName::Search).xsmall().flex_shrink_0())
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_sm()
                .text_color(text_color)
                .child(shown),
        )
        .when(!disabled, |d| {
            d.cursor_pointer().on_click(move |_, window, cx| {
                if let Some(cb) = &cb {
                    cb(
                        ExtSurfaceEvent::TextEdit {
                            name: field.clone(),
                            action: action.clone(),
                            value: cur.clone(),
                        },
                        window,
                        cx,
                    );
                }
            })
        });
    with_opt_label(label, field_el.into_any_element(), rems(0.25), cx)
}

pub(super) fn render_control_node(
    node: &ExtSurfaceNode,
    rctx: &ExtSurfaceRenderCtx,
    cx: &App,
) -> AnyElement {
    match node {
        ExtSurfaceNode::TextInput {
            id,
            name,
            label,
            value,
            placeholder,
            disabled,
            on_change,
        } => render_text_field_stub(
            TextFieldSpec {
                id,
                name,
                label: label.as_ref(),
                value,
                placeholder: placeholder.as_ref(),
                is_search: false,
                disabled: *disabled,
                on_submit: on_change.as_deref(),
            },
            &rctx.on_event,
            cx,
        ),
        ExtSurfaceNode::Search {
            id,
            name,
            value,
            placeholder,
            on_submit,
        } => render_text_field_stub(
            TextFieldSpec {
                id,
                name,
                label: None,
                value,
                placeholder: placeholder.as_ref(),
                is_search: true,
                disabled: false,
                on_submit: on_submit.as_deref(),
            },
            &rctx.on_event,
            cx,
        ),
        ExtSurfaceNode::Number {
            id,
            name,
            label,
            value,
            min,
            max,
            step,
            disabled,
            on_change,
        } => render_number_control(
            NumberCtrlSpec {
                id,
                name,
                label: label.as_ref(),
                value: *value,
                min: *min,
                max: *max,
                step: *step,
                disabled: *disabled,
                on_change: on_change.as_deref(),
            },
            &rctx.on_event,
            cx,
        ),
        ExtSurfaceNode::Switch {
            id,
            name,
            label,
            checked,
            disabled,
            on_change,
        } => render_switch_control(
            ToggleSpec {
                id,
                name,
                label,
                checked: *checked,
                disabled: *disabled,
                on_change: on_change.as_deref(),
            },
            &rctx.on_event,
            cx,
        ),
        ExtSurfaceNode::Select {
            id,
            name,
            label,
            value,
            options,
            disabled,
            on_change,
        } => {
            let chips = render_option_chips(
                id,
                name,
                value.as_deref(),
                options,
                *disabled,
                on_change.as_deref(),
                &rctx.on_event,
            );
            with_opt_label(label.as_ref(), chips, rems(0.25), cx)
        }
        ExtSurfaceNode::Segmented {
            id,
            variant,
            name,
            label,
            value,
            options,
            disabled,
            on_change,
        } => render_segmented_control(
            SegmentedCtrlSpec {
                id,
                name,
                label: label.as_ref(),
                value: value.as_deref(),
                options,
                variant: *variant,
                disabled: *disabled,
                on_change: on_change.as_deref(),
            },
            &rctx.on_event,
            cx,
        ),
        other => render_action_control_node(other, rctx, cx),
    }
}

fn render_action_control_node(
    node: &ExtSurfaceNode,
    rctx: &ExtSurfaceRenderCtx,
    cx: &App,
) -> AnyElement {
    match node {
        ExtSurfaceNode::Checkbox {
            id,
            name,
            label,
            checked,
            disabled,
            on_change,
        } => render_checkbox_control(
            ToggleSpec {
                id,
                name,
                label,
                checked: *checked,
                disabled: *disabled,
                on_change: on_change.as_deref(),
            },
            &rctx.on_event,
        ),
        ExtSurfaceNode::FolderPicker {
            id,
            name,
            label,
            pick_id,
            display,
            on_pick,
        } => render_picker_control(
            PickerSpec {
                id,
                name,
                label: label.as_ref(),
                pick_id,
                display: display.as_ref(),
                is_file: false,
                on_pick: on_pick.as_deref(),
            },
            &rctx.on_event,
            cx,
        ),
        ExtSurfaceNode::FilePicker {
            id,
            name,
            label,
            pick_id,
            display,
            on_pick,
        } => render_picker_control(
            PickerSpec {
                id,
                name,
                label: label.as_ref(),
                pick_id,
                display: display.as_ref(),
                is_file: true,
                on_pick: on_pick.as_deref(),
            },
            &rctx.on_event,
            cx,
        ),
        ExtSurfaceNode::Button {
            id,
            label,
            variant,
            icon,
            disabled,
            action,
            confirm,
        } => leaves::render_surface_button(
            leaves::SurfaceBtnSpec {
                id,
                label,
                variant: *variant,
                icon: icon.as_deref(),
                disabled: *disabled,
                action,
                confirm: confirm.as_ref(),
            },
            &rctx.on_event,
        ),
        ExtSurfaceNode::Link {
            id,
            label,
            url,
            icon,
        } => leaves::render_surface_link(id, label, url, icon.as_deref(), &rctx.on_event, cx),
        ExtSurfaceNode::Unsupported { raw_type } => {
            Pill::neutral(format!("[{raw_type}]").into()).into_any_element()
        }
        _ => div().into_any_element(),
    }
}
