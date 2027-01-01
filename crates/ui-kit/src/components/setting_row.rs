//! Non-generic settings rows, paired controls rows, disclosure rows, and
//! capsule input shells shared across Irori's settings and dialog screens.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, Div, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, RenderOnce, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window, div, rems,
};

use crate::style::KeyboardFocusable as _;
use crate::surface::{hairline_strong, hover_wash};
use crate::tooltip::plain as plain_tooltip;

use super::pill::{CAPSULE_RADIUS, Pill, PillTone};

/// Concrete click callback for non-generic interactive rows.
pub type RowClickFn = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// Capsule hairline shell wrapping `Input::appearance(false)` or
/// `Select::appearance(false)`.
pub fn capsule_input_shell(cx: &App) -> Div {
    div()
        .px_2()
        .rounded_full()
        .bg(cx.theme().background)
        .border_1()
        .border_color(hairline_strong(cx))
}

/// Label paired with an optional focusable `(i)` tooltip cluster.
pub fn label_with_tooltip(
    label: SharedString,
    tooltip: Option<(SharedString, SharedString)>,
    cx: &App,
) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let Some((key, tip)) = tooltip.filter(|(_, tip)| !tip.is_empty()) else {
        return div()
            .text_sm()
            .font_medium()
            .child(label)
            .into_any_element();
    };
    let hover_tip = tip.clone();
    let tip_id = ElementId::Name(format!("tip-{key}").into());
    let icon_id = ElementId::Name(format!("tip-icon-{key}").into());
    let icon = Button::new(icon_id)
        .ghost()
        .xsmall()
        .compact()
        .rounded(CAPSULE_RADIUS)
        .flex_shrink_0()
        .icon(IconName::Info)
        .text_color(muted)
        .accessibility_label(tip);
    h_flex()
        .id(tip_id)
        .min_w_0()
        .gap_1()
        .items_center()
        .tooltip(move |window, cx| plain_tooltip(hover_tip.clone(), window, cx))
        .child(div().min_w_0().text_sm().font_medium().child(label))
        .child(icon)
        .into_any_element()
}

/// Non-generic settings row: label, qualifiers, help, disabled reason, and
/// trailing reset + control (or stacked control underneath).
#[derive(IntoElement)]
pub struct SettingRow {
    pub id: Option<ElementId>,
    pub debug_id: Option<SharedString>,
    pub label: SharedString,
    pub help: Option<SharedString>,
    pub help_link: Option<AnyElement>,
    pub tooltip: Option<(SharedString, SharedString)>,
    pub tag: Option<SharedString>,
    pub status: Option<AnyElement>,
    /// Optional localized pill label shown when `reset.is_some()` and not
    /// highlighted as changed-from-default.
    pub overridden_label: Option<SharedString>,
    pub reset: Option<AnyElement>,
    pub changed_from_default: bool,
    pub highlighted: bool,
    pub disabled_reason: Option<SharedString>,
    pub error: Option<SharedString>,
    pub stacked: bool,
    pub compact_switch: bool,
    pub control: AnyElement,
}

impl SettingRow {
    pub fn new(label: SharedString, control: AnyElement) -> Self {
        Self {
            id: None,
            debug_id: None,
            label,
            help: None,
            help_link: None,
            tooltip: None,
            tag: None,
            status: None,
            overridden_label: None,
            reset: None,
            changed_from_default: false,
            highlighted: false,
            disabled_reason: None,
            error: None,
            stacked: false,
            compact_switch: false,
            control,
        }
    }

    pub fn id(mut self, id: ElementId) -> Self {
        self.id = Some(id);
        self
    }

    pub fn debug_selector(mut self, selector: SharedString) -> Self {
        self.debug_id = Some(selector);
        self
    }

    pub fn help(mut self, text: SharedString) -> Self {
        if !text.is_empty() {
            self.help = Some(text);
        }
        self
    }

    pub fn tooltip(mut self, key: SharedString, text: SharedString) -> Self {
        if !text.is_empty() {
            self.tooltip = Some((key, text));
        }
        self
    }

    pub fn stacked(mut self, stacked: bool) -> Self {
        self.stacked = stacked;
        self
    }
}

impl RenderOnce for SettingRow {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let danger = theme.danger;
        let warning = theme.warning;
        let primary = theme.primary;
        let radius = theme.radius;

        let show_overridden = self.reset.is_some() && !self.changed_from_default;
        let label = h_flex()
            .gap_2()
            .items_center()
            .flex_wrap()
            .child(label_with_tooltip(self.label, self.tooltip, cx))
            .when_some(self.tag, |row, tag| row.child(Pill::neutral(tag)))
            .when_some(self.status, |row, status| row.child(status))
            .when(show_overridden, |row| {
                row.when_some(self.overridden_label, |r, text| {
                    r.child(Pill::tonal(text, PillTone::Info))
                })
            });

        let text = v_flex()
            .gap_0p5()
            .min_w_0()
            .flex_1()
            .child(label)
            .when_some(self.help.filter(|h| !h.is_empty()), |col, help| {
                col.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .text_xs()
                        .text_color(muted)
                        .debug_selector(|| "field-row-help".into())
                        .child(help),
                )
            })
            .when_some(self.help_link, |col, link| {
                col.child(h_flex().w_full().min_w_0().items_center().child(link))
            })
            .when_some(self.disabled_reason, |col, reason| {
                col.child(
                    h_flex()
                        .gap_1()
                        .text_xs()
                        .text_color(muted)
                        .child(Icon::new(IconName::Info).xsmall().flex_shrink_0())
                        .child(reason),
                )
            });

        let error = self.error.map(|err| {
            h_flex()
                .gap_1()
                .text_xs()
                .text_color(danger)
                .child(Icon::new(IconName::CircleAlert).xsmall().flex_shrink_0())
                .child(err)
        });

        let trailing = h_flex()
            .gap_2()
            .flex_shrink_0()
            .when_some(self.reset, |row, reset| row.child(reset));

        let row = if self.stacked {
            v_flex()
                .w_full()
                .gap_2()
                .px_4()
                .py_2()
                .child(h_flex().gap_4().items_start().child(text).child(trailing))
                .child(self.control)
                .when_some(error, |col, e| col.child(e))
        } else {
            v_flex()
                .w_full()
                .gap_1()
                .px(if self.compact_switch {
                    rems(0.75)
                } else {
                    rems(1.)
                })
                .py_2()
                .child(
                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .items_center()
                        .gap_x(if self.compact_switch {
                            rems(0.25)
                        } else {
                            rems(1.)
                        })
                        .gap_y_2()
                        .justify_between()
                        .child(text.min_w(rems(if self.compact_switch { 4. } else { 12. })))
                        .child(trailing.child(div().flex_shrink_0().child(self.control))),
                )
                .when_some(error, |col, e| col.child(e))
        }
        .when(self.changed_from_default, |d| {
            d.bg(warning.opacity(0.08))
                .border_l_2()
                .border_color(warning)
        })
        .when(self.highlighted, |d| {
            d.rounded(radius)
                .bg(primary.opacity(0.14))
                .border_1()
                .border_color(primary.opacity(0.45))
        })
        .when_some(self.debug_id, |d, sel| {
            d.debug_selector(move || sel.to_string())
        });

        match self.id {
            Some(id) => row.id(id).into_any_element(),
            None => row.into_any_element(),
        }
    }
}

/// Non-generic paired side-by-side controls row (such as width and height).
#[derive(IntoElement)]
pub struct PairedSettingRow {
    pub label: SharedString,
    pub help: Option<SharedString>,
    pub tooltip: Option<(SharedString, SharedString)>,
    pub first_sublabel: SharedString,
    pub first_ctrl: AnyElement,
    pub separator: Option<&'static str>,
    pub second_sublabel: SharedString,
    pub second_ctrl: AnyElement,
    pub reset: Option<AnyElement>,
    pub changed_from_default: bool,
    pub error: Option<SharedString>,
}

impl RenderOnce for PairedSettingRow {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let muted_fg = theme.muted_foreground;
        let danger = theme.danger;
        let warning = theme.warning;

        let text = v_flex()
            .debug_selector(|| "paired-row-label".into())
            .gap_0p5()
            .min_w(rems(12.))
            .max_w_full()
            .flex_1()
            .child(label_with_tooltip(self.label, self.tooltip, cx))
            .when_some(self.help.filter(|h| !h.is_empty()), |col, help| {
                col.child(div().text_xs().text_color(muted_fg).child(help))
            });

        let labeled = |sublabel: SharedString, ctrl: AnyElement| {
            v_flex()
                .gap_0p5()
                .child(div().text_xs().text_color(muted_fg).child(sublabel))
                .child(ctrl)
        };

        let controls = h_flex()
            .debug_selector(|| "paired-row-controls".into())
            .gap_2()
            .items_end()
            .max_w_full()
            .flex_shrink_0()
            .flex_wrap()
            .when_some(self.reset, |row, reset| row.child(reset))
            .child(labeled(self.first_sublabel, self.first_ctrl))
            .when_some(self.separator, |row, sep| {
                row.child(div().pb_1p5().text_sm().text_color(muted_fg).child(sep))
            })
            .child(labeled(self.second_sublabel, self.second_ctrl));

        let error = self.error.map(|err| {
            h_flex()
                .gap_1()
                .text_xs()
                .text_color(danger)
                .child(Icon::new(IconName::CircleAlert).xsmall().flex_shrink_0())
                .child(err)
        });

        v_flex()
            .w_full()
            .gap_1()
            .px_4()
            .py_2()
            .when(self.changed_from_default, |d| {
                d.bg(warning.opacity(0.08))
                    .border_l_2()
                    .border_color(warning)
            })
            .child(
                h_flex()
                    .w_full()
                    .gap_x_4()
                    .gap_y_2()
                    .flex_wrap()
                    .justify_between()
                    .child(text)
                    .child(controls),
            )
            .when_some(error, |col, e| col.child(e))
    }
}

/// Clickable progressive-disclosure row with keyboard focus ring and chevron.
#[derive(IntoElement)]
pub struct DisclosureRow {
    id: ElementId,
    icon: Option<IconName>,
    label: SharedString,
    summary: Option<SharedString>,
    expanded: bool,
    on_click: RowClickFn,
}

impl DisclosureRow {
    pub fn new(id: ElementId, label: SharedString, expanded: bool, on_click: RowClickFn) -> Self {
        Self {
            id,
            icon: None,
            label,
            summary: None,
            expanded,
            on_click,
        }
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn opt_icon(mut self, icon: Option<IconName>) -> Self {
        self.icon = icon;
        self
    }

    pub fn summary(mut self, summary: SharedString) -> Self {
        self.summary = Some(summary);
        self
    }

    pub fn opt_summary(mut self, summary: Option<SharedString>) -> Self {
        self.summary = summary;
        self
    }
}

impl RenderOnce for DisclosureRow {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let hover = hover_wash(cx);
        let muted_fg = theme.muted_foreground;
        let fg = theme.foreground;
        let chevron = if self.expanded {
            IconName::ChevronUp
        } else {
            IconName::ChevronDown
        };
        let on_click = self.on_click;

        h_flex()
            .id(self.id)
            .keyboard_focusable(cx)
            .w_full()
            .px_4()
            .py_2p5()
            .items_center()
            .justify_between()
            .gap_3()
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .on_click(move |ev, window, cx| on_click(ev, window, cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .when_some(self.icon, |row, ic| {
                        row.child(Icon::new(ic).small().flex_shrink_0().text_color(muted_fg))
                    })
                    .child(
                        div()
                            .min_w_0()
                            .text_sm()
                            .font_medium()
                            .text_color(fg)
                            .truncate()
                            .child(self.label),
                    ),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap_2()
                    .when_some(self.summary, |row, sum| {
                        row.child(div().text_xs().text_color(muted_fg).child(sum))
                    })
                    .child(
                        Icon::new(chevron)
                            .small()
                            .flex_shrink_0()
                            .text_color(muted_fg),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{
        AppContext as _, Context, Render, TestAppContext, VisualTestContext, Window, WindowBounds,
        WindowOptions, px, size,
    };

    use super::*;

    struct RowHarness;

    impl Render for RowHarness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            v_flex()
                .w(px(500.))
                .gap_2()
                .child(
                    SettingRow::new(
                        SharedString::new_static("Enable feature"),
                        div().child("Toggle").into_any_element(),
                    )
                    .debug_selector(SharedString::new_static("setting-row-basic"))
                    .help(SharedString::new_static("Applies on next launch."))
                    .tooltip(
                        SharedString::new_static("feature-tip"),
                        SharedString::new_static("Detailed tooltip"),
                    ),
                )
                .child(DisclosureRow::new(
                    ElementId::Name(SharedString::new_static("disclosure-test")),
                    SharedString::new_static("Advanced"),
                    false,
                    Box::new(|_, _, _| {}),
                ))
        }
    }

    #[gpui_kit::test]
    fn setting_row_and_disclosure_render_cleanly(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let options = cx.update(|cx| WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(gpui_kit::Bounds::centered(
                None,
                size(px(560.), px(260.)),
                cx,
            ))),
            ..Default::default()
        });
        let (handle, _) = cx.update(|cx| {
            gpui_kit::open_window(options, cx, |_, cx| cx.new(|_| RowHarness))
                .expect("open test window")
        });
        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        vcx.run_until_parked();

        let bounds = vcx
            .debug_bounds("setting-row-basic")
            .expect("setting row rendered");
        assert!(bounds.size.height > px(0.));
    }

    #[gpui_kit::test]
    fn paired_setting_row_stacks_controls_below_label_in_bento_card_at_1440x900(
        cx: &mut TestAppContext,
    ) {
        struct BentoPairedHarness;

        impl Render for BentoPairedHarness {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                // Mirrors one column of the 2-column Downloads bento grid inside a
                // 1440x900 window beside the collapsed rail + 17.5 rem sidebar (~460 px).
                div()
                    .debug_selector(|| "bento-card".into())
                    .w(px(460.))
                    .child(PairedSettingRow {
                        label: "Horário das atualizações automáticas".into(),
                        help: None,
                        tooltip: Some(("sched-tip".into(), "Janela de atualização".into())),
                        first_sublabel: "De".into(),
                        first_ctrl: div()
                            .w(px(175.))
                            .h(px(32.))
                            .child("A qualquer hora")
                            .into_any_element(),
                        separator: None,
                        second_sublabel: "Até".into(),
                        second_ctrl: div()
                            .w(px(175.))
                            .h(px(32.))
                            .child("A qualquer hora")
                            .into_any_element(),
                        reset: None,
                        changed_from_default: false,
                        error: None,
                    })
            }
        }

        cx.update(gpui_kit::init);
        let options = cx.update(|cx| WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(gpui_kit::Bounds::centered(
                None,
                size(px(1440.), px(900.)),
                cx,
            ))),
            ..Default::default()
        });
        let (handle, _) = cx.update(|cx| {
            gpui_kit::open_window(options, cx, |_, cx| cx.new(|_| BentoPairedHarness))
                .expect("open 1440x900 paired row window")
        });

        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.update(|w, cx| {
            w.set_rem_size(px(18.));
            w.refresh();
            let _ = w.draw(cx);
        });
        vcx.run_until_parked();

        let card = vcx.debug_bounds("bento-card").expect("bento card rendered");
        let label = vcx
            .debug_bounds("paired-row-label")
            .expect("paired row label rendered");
        let controls = vcx
            .debug_bounds("paired-row-controls")
            .expect("paired row controls rendered");

        // Label must stay wide and readable (never crushed to ~25px / 15 vertical lines).
        assert!(
            label.size.width >= px(18. * 12. - 1.),
            "paired row label was crushed horizontally: {label:?}"
        );
        assert!(
            label.size.height < px(64.),
            "paired row label wrapped vertically into too many lines: {label:?}"
        );
        assert!(
            controls.top() >= label.bottom(),
            "De/Ate controls {controls:?} should stack cleanly below label {label:?} in a 2-col bento card"
        );
        assert!(
            controls.right() <= card.right() + px(1.),
            "paired controls {controls:?} overflowed bento card {card:?}"
        );
    }
}
