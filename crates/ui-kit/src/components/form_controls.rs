//! Non-generic form controls (switch, text input, select wrapper, and segmented rail).

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Div, ElementId, Entity, Hsla, InteractiveElement as _, IntoElement as _,
    ParentElement as _, Rems, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _,
    Window, div, rems, transparent_black,
};

use super::setting_row::{SettingRow, capsule_input_shell};
use crate::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use crate::surface::{hairline_color, hairline_strong, hover_wash};
use crate::tooltip::plain as plain_tooltip;

/// Toggle callback for [`switch_row`].
pub type ToggleFn = Box<dyn Fn(&bool, &mut Window, &mut App)>;

/// Index selection callback for [`segmented_rail`].
pub type SegmentSelectFn = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// Data-only specification for one option in [`segmented_rail`].
#[derive(Debug, Clone, Default)]
pub struct SegmentSpec {
    pub label: SharedString,
    pub icon: Option<IconName>,
    pub tooltip: Option<SharedString>,
    pub disabled: bool,
}

impl SegmentSpec {
    pub fn new(label: SharedString) -> Self {
        Self {
            label,
            ..Default::default()
        }
    }
}

fn finish_row(
    id: &'static str,
    title: SharedString,
    help: Option<SharedString>,
    control: AnyElement,
) -> AnyElement {
    SettingRow::new(title, control)
        .id(ElementId::Name(SharedString::new_static(id)))
        .when_some(help, SettingRow::help)
        .into_any_element()
}

fn capsule_shell(id: &'static str, width: Rems, cx: &App) -> Div {
    capsule_input_shell(cx)
        .w(width)
        .min_w_0()
        .debug_selector(move || id.to_string())
}

/// Settings row with a controlled `Switch` wrapped in a `debug_selector` container matching `id`.
pub fn switch_row(
    id: &'static str,
    title: SharedString,
    help: Option<SharedString>,
    checked: bool,
    disabled: bool,
    on_toggle: ToggleFn,
) -> AnyElement {
    let switch = Switch::new(id)
        .checked(checked)
        .disabled(disabled)
        .accessibility_label(title.clone())
        .on_change(move |val, window, cx| on_toggle(val, window, cx));
    let control = div()
        .flex_shrink_0()
        .debug_selector(move || id.to_string())
        .child(switch)
        .into_any_element();
    finish_row(id, title, help, control)
}

/// Settings row with a capsule-framed `Input::appearance(false).small()` and optional trailing action.
pub fn input_row(
    id: &'static str,
    title: SharedString,
    help: Option<SharedString>,
    input_state: &Entity<InputState>,
    right_action: Option<AnyElement>,
    width: Option<Rems>,
    cx: &App,
) -> AnyElement {
    let shell = capsule_shell(id, width.unwrap_or(rems(16.)), cx).child(
        Input::new(input_state)
            .id(id)
            .appearance(false)
            .small()
            .aria_label(title.clone())
            .w_full(),
    );
    let control = match right_action {
        Some(action) => h_flex().items_center().gap_2().child(shell).child(action),
        None => shell,
    };
    finish_row(id, title, help, control.into_any_element())
}

/// Settings row wrapping a pre-built `Select` element inside [`capsule_input_shell`].
pub fn select_row(
    id: &'static str,
    title: SharedString,
    help: Option<SharedString>,
    select_element: AnyElement,
    width: Option<Rems>,
    cx: &App,
) -> AnyElement {
    let control = capsule_shell(id, width.unwrap_or(rems(14.)), cx)
        .child(div().w_full().min_w_0().child(select_element))
        .into_any_element();
    finish_row(id, title, help, control)
}

/// Equal-width (`flex_1().w_0()`) capsule segmented rail with `{id}-{ix}` selectors.
pub fn segmented_rail(
    id: &'static str,
    items: &[SegmentSpec],
    active_idx: usize,
    disabled: bool,
    on_select: SegmentSelectFn,
    cx: &App,
) -> AnyElement {
    let t = cx.theme();
    let (bg, fg, muted) = (t.background, t.foreground, t.muted_foreground);
    let (primary, hover) = (t.primary, hover_wash(cx));
    let active_bg = primary.opacity(if t.mode.is_dark() { 0.18 } else { 0.12 });
    let active_bd = primary.opacity(0.55);
    let active_fg = legible(primary, &[bg, t.secondary], TEXT_CONTRAST, cx);

    h_flex()
        .id(ElementId::Name(SharedString::new_static(id)))
        .debug_selector(move || id.to_string())
        .w_full()
        .min_w_0()
        .p_1()
        .gap_1()
        .rounded_full()
        .bg(bg)
        .border_1()
        .border_color(hairline_strong(cx))
        .when(disabled, |d| d.opacity(0.5))
        .children(items.iter().enumerate().map(|(ix, item)| {
            let (selected, seg_disabled) = (ix == active_idx, disabled || item.disabled);
            let seg_id: SharedString = format!("{id}-{ix}").into();
            let (seg_sel, on_select) = (seg_id.clone(), Rc::clone(&on_select));
            let (bd_c, fg_c) = if selected {
                (active_bd, active_fg)
            } else {
                (transparent_black(), muted)
            };

            let segment = h_flex()
                .id(ElementId::Name(seg_id))
                .debug_selector(move || seg_sel.to_string())
                .flex_1()
                .w_0()
                .min_w_0()
                .items_center()
                .justify_center()
                .gap_1p5()
                .px_2p5()
                .py_1()
                .rounded_full()
                .border_1()
                .text_xs()
                .border_color(bd_c)
                .text_color(fg_c)
                .font_medium()
                .when(selected, |d| d.font_semibold())
                .when(!selected && !seg_disabled, |d| {
                    d.hover(move |h| h.bg(hover).text_color(fg))
                })
                .when(seg_disabled, |d| {
                    d.cursor_not_allowed().when(!disabled, |d| d.opacity(0.5))
                })
                .when(!seg_disabled, |d| {
                    d.cursor_pointer()
                        .keyboard_focusable(cx)
                        .on_click(move |_, window, cx| on_select(ix, window, cx))
                })
                .when_some(item.tooltip.clone().filter(|t| !t.is_empty()), |d, tip| {
                    d.tooltip(move |window, cx| plain_tooltip(tip.clone(), window, cx))
                })
                .children(item.icon.map(|ic| Icon::new(ic).xsmall().flex_shrink_0()))
                .child(div().min_w_0().truncate().child(item.label.clone()));
            crate::motion::selection_fill(("segment", ix), segment, selected, active_bg)
        }))
        .into_any_element()
}

fn pill_surface(
    id: impl Into<ElementId>,
    active: bool,
    tone: Hsla,
    idle_bg: Hsla,
    idle_border: Hsla,
    cx: &App,
) -> Stateful<Div> {
    let t = cx.theme();
    let (bg, secondary, fg, muted) = (t.background, t.secondary, t.foreground, t.muted_foreground);
    let active_fg = legible(tone, &[bg, secondary], TEXT_CONTRAST, cx);
    let hover = hover_wash(cx);
    h_flex()
        .id(id)
        .items_center()
        .justify_center()
        .gap_1p5()
        .px_2p5()
        .py_1()
        .rounded_full()
        .border_1()
        .text_xs()
        .cursor_pointer()
        .keyboard_focusable(cx)
        .when(crate::surface::is_night(cx), |el| {
            el.rounded(gpui_kit::rems(0.42))
        })
        .when(active, |el| {
            el.bg(tone.opacity(0.16))
                .border_color(tone.opacity(0.55))
                .font_semibold()
                .text_color(active_fg)
                .when(crate::surface::is_night(cx), |d| {
                    d.border_l_2().border_color(active_fg)
                })
        })
        .when(!active, |el| {
            el.bg(idle_bg)
                .border_color(idle_border)
                .font_medium()
                .text_color(muted)
                .hover(move |s| s.bg(hover).text_color(fg))
        })
}

/// Interactive standalone capsule pill using translucent tonal active fills
/// (`tone.opacity(0.16)` fill, `tone.opacity(0.55)` border, legible ink)
/// instead of solid inverted blocks.
pub fn tonal_pill_surface(
    id: impl Into<ElementId>,
    active: bool,
    tone: Hsla,
    cx: &App,
) -> Stateful<Div> {
    pill_surface(
        id,
        active,
        tone,
        cx.theme().secondary.opacity(0.45),
        hairline_color(cx),
        cx,
    )
}

/// Hairline-bordered capsule track for grouped segmented controls.
pub fn segmented_track(cx: &App) -> Div {
    h_flex()
        .flex_shrink_0()
        .items_center()
        .p(rems(0.16))
        .gap(rems(0.14))
        .rounded_full()
        .bg(cx.theme().secondary.opacity(0.55))
        .border_1()
        .border_color(hairline_color(cx))
}

/// Interactive capsule item inside a [`segmented_track`] using translucent
/// tonal active fills (`tone.opacity(0.16)` fill, `tone.opacity(0.55)` border,
/// legible ink) and transparent idle chrome.
pub fn segmented_pill(
    id: impl Into<ElementId>,
    active: bool,
    tone: Hsla,
    cx: &App,
) -> Stateful<Div> {
    pill_surface(
        id,
        active,
        tone,
        transparent_black(),
        transparent_black(),
        cx,
    )
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use gpui_kit::component::v_flex;
    use gpui_kit::{
        AppContext as _, Bounds, Context, IntoElement, Modifiers, Render, TestAppContext,
        VisualTestContext, WindowBounds, WindowOptions, px, size,
    };

    use super::*;

    #[derive(Clone, Default)]
    struct HarnessCounters {
        toggle_calls: Rc<Cell<usize>>,
        last_toggle: Rc<Cell<Option<bool>>>,
        disabled_toggle_calls: Rc<Cell<usize>>,
        seg_calls: Rc<Cell<usize>>,
        last_seg: Rc<Cell<Option<usize>>>,
        disabled_rail_calls: Rc<Cell<usize>>,
    }

    struct FormHarness {
        input: Entity<InputState>,
        checked: bool,
        active_seg: usize,
        counters: HarnessCounters,
    }

    impl FormHarness {
        fn new(window: &mut Window, cx: &mut Context<Self>, counters: HarnessCounters) -> Self {
            Self {
                input: cx.new(|cx| InputState::new(window, cx)),
                checked: false,
                active_seg: 0,
                counters,
            }
        }
    }

    impl Render for FormHarness {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let entity = cx.entity().clone();
            let c_toggle = self.counters.clone();
            let c_dis_toggle = self.counters.clone();
            let seg_entity = cx.entity().clone();
            let c_seg = self.counters.clone();
            let c_dis_rail = self.counters.clone();

            let items = [
                SegmentSpec {
                    icon: Some(IconName::Check),
                    ..SegmentSpec::new(SharedString::new_static("Auto"))
                },
                SegmentSpec {
                    tooltip: Some(SharedString::new_static("Use manual path")),
                    ..SegmentSpec::new(SharedString::new_static("Manual"))
                },
                SegmentSpec {
                    disabled: true,
                    ..SegmentSpec::new(SharedString::new_static("Locked"))
                },
            ];
            let rail_items = [
                SegmentSpec::new(SharedString::new_static("One")),
                SegmentSpec::new(SharedString::new_static("Two")),
            ];

            v_flex()
                .w(px(520.))
                .gap_2()
                .p_2()
                .child(switch_row(
                    "sw-enabled",
                    SharedString::new_static("Enable sync"),
                    Some(SharedString::new_static("Sync saves after exit.")),
                    self.checked,
                    false,
                    Box::new(move |val, _, cx| {
                        c_toggle.toggle_calls.set(c_toggle.toggle_calls.get() + 1);
                        c_toggle.last_toggle.set(Some(*val));
                        let next = *val;
                        entity.update(cx, |this, cx| {
                            this.checked = next;
                            cx.notify();
                        });
                    }),
                ))
                .child(switch_row(
                    "sw-disabled",
                    SharedString::new_static("Locked switch"),
                    None,
                    false,
                    true,
                    Box::new(move |_, _, _| {
                        let c = &c_dis_toggle.disabled_toggle_calls;
                        c.set(c.get() + 1);
                    }),
                ))
                .child(input_row(
                    "in-path",
                    SharedString::new_static("Install folder"),
                    Some(SharedString::new_static("Default location.")),
                    &self.input,
                    Some(
                        div()
                            .debug_selector(|| "in-path-action".into())
                            .child("Browse")
                            .into_any_element(),
                    ),
                    Some(rems(14.)),
                    cx,
                ))
                .child(select_row(
                    "sel-runner",
                    SharedString::new_static("Runner"),
                    None,
                    div().child("Proton").into_any_element(),
                    None,
                    cx,
                ))
                .child(segmented_rail(
                    "seg-mode",
                    &items,
                    self.active_seg,
                    false,
                    Rc::new(move |ix, _, cx| {
                        c_seg.seg_calls.set(c_seg.seg_calls.get() + 1);
                        c_seg.last_seg.set(Some(ix));
                        seg_entity.update(cx, |this, cx| {
                            this.active_seg = ix;
                            cx.notify();
                        });
                    }),
                    cx,
                ))
                .child(segmented_rail(
                    "seg-disabled",
                    &rail_items,
                    0,
                    true,
                    Rc::new(move |_, _, _| {
                        let c = &c_dis_rail.disabled_rail_calls;
                        c.set(c.get() + 1);
                    }),
                    cx,
                ))
        }
    }

    #[gpui_kit::test]
    fn form_controls_render_and_dispatch_callbacks(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let counters = HarnessCounters::default();
        let harness_counters = counters.clone();

        let options = cx.update(|cx| WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(600.), px(520.)),
                cx,
            ))),
            ..Default::default()
        });
        let (handle, _) = cx.update(|cx| {
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| FormHarness::new(window, cx, harness_counters))
            })
            .expect("open test window")
        });
        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        vcx.run_until_parked();

        for sel in [
            "sw-enabled",
            "sw-disabled",
            "in-path",
            "in-path-action",
            "sel-runner",
            "seg-mode",
            "seg-mode-0",
            "seg-mode-1",
            "seg-mode-2",
            "seg-disabled-1",
        ] {
            let bounds = vcx
                .debug_bounds(sel)
                .unwrap_or_else(|| panic!("expected {sel} to render"));
            assert!(
                bounds.size.width > px(0.) && bounds.size.height > px(0.),
                "{sel} had empty bounds: {bounds:?}"
            );
        }

        // Enabled switch toggles from false to true.
        let sw_bounds = vcx.debug_bounds("sw-enabled").expect("sw-enabled bounds");
        vcx.simulate_click(sw_bounds.center(), Modifiers::default());
        vcx.run_until_parked();
        assert_eq!(counters.toggle_calls.get(), 1);
        assert_eq!(counters.last_toggle.get(), Some(true));

        // Disabled switch ignores clicks.
        let sw_dis = vcx.debug_bounds("sw-disabled").expect("sw-disabled bounds");
        vcx.simulate_click(sw_dis.center(), Modifiers::default());
        vcx.run_until_parked();
        assert_eq!(counters.disabled_toggle_calls.get(), 0);

        // Enabled segment invokes on_select with its index.
        let seg1 = vcx.debug_bounds("seg-mode-1").expect("seg-mode-1 bounds");
        vcx.simulate_click(seg1.center(), Modifiers::default());
        vcx.run_until_parked();
        assert_eq!(counters.seg_calls.get(), 1);
        assert_eq!(counters.last_seg.get(), Some(1));

        // Item-disabled segment ignores clicks.
        let seg2 = vcx.debug_bounds("seg-mode-2").expect("seg-mode-2 bounds");
        vcx.simulate_click(seg2.center(), Modifiers::default());
        vcx.run_until_parked();
        assert_eq!(counters.seg_calls.get(), 1);
        assert_eq!(counters.last_seg.get(), Some(1));

        // Rail-disabled segment ignores clicks.
        let rail_dis = vcx
            .debug_bounds("seg-disabled-1")
            .expect("seg-disabled-1 bounds");
        vcx.simulate_click(rail_dis.center(), Modifiers::default());
        vcx.run_until_parked();
        assert_eq!(counters.disabled_rail_calls.get(), 0);
    }
}
