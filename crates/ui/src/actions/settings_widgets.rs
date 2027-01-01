//! Presentational settings form helpers shared across `feature-settings` and
//! its tuning satellites (`feature-hud`, `feature-graphics-tuning`,
//! `feature-controller`).

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::{AnyElement, App, Div, ParentElement as _, SharedString, Styled as _, Window, div};

pub use irori_ui_kit::components::settings_widgets::{
    ChoiceItem, ClickHandler, HighlightChangedBtnSpec, NavStatus, SegmentedOption, ToggleHandler,
    cap_choice, capsule_choice, capsule_choice_gated, disclosure_row, group_header, group_heading,
    group_panel, highlight_changed_button, muted, nav_button, nav_button_with_dot,
    nav_button_with_status, neutral_pill_tag, panel, section_heading, segmented_choice,
    semantic_pill_tag, settings_label_with_tooltip as label_with_tooltip, sidebar_section_label,
};

pub use crate::components::{CAPSULE_RADIUS, capsule_input_shell};
use crate::components::{ConfirmModalSpec, PairedSettingRow, SettingRow, open_confirm_modal};
use crate::i18n::t;

/// Decorations of one field row besides its control.
#[derive(Default)]
pub struct RowState {
    pub label: SharedString,
    pub help: SharedString,
    /// Optional link placed below the help line.
    pub help_link: Option<AnyElement>,
    /// `(id_key, text)` shown in a wrapped tooltip when hovering the label or its info icon.
    pub tooltip: Option<(SharedString, SharedString)>,
    pub tag: Option<SharedString>,
    /// Optional status pill placed next to the label (such as Configured / Not set).
    pub status: Option<AnyElement>,
    /// Shown as "Overridden" with this reset button next to the control.
    pub reset: Option<AnyElement>,
    /// True when the global "Highlight changed settings" mode is on and this
    /// row differs from Irori's default.
    pub changed_from_default: bool,
    /// Suppress the "Overridden" pill (e.g. inside the Changed overview where
    /// every row is overridden by definition).
    pub hide_overridden_pill: bool,
    pub disabled_reason: Option<SharedString>,
    pub error: Option<SharedString>,
    /// Lay the control out under the label (lists, wide editors).
    pub stacked: bool,
    /// Keep short switch labels beside their controls in a multi-field row.
    pub compact_switch: bool,
}

/// A labelled settings row: label, qualifiers and help on the leading side,
/// the control on the trailing side (or below for stacked editors).
pub fn field_row(state: RowState, control: AnyElement, _cx: &App) -> Div {
    let row = SettingRow {
        id: None,
        debug_id: None,
        label: state.label,
        help: (!state.help.is_empty()).then_some(state.help),
        help_link: state.help_link,
        tooltip: state.tooltip,
        tag: state.tag,
        status: state.status,
        overridden_label: (!state.hide_overridden_pill).then(|| t("settings.field.overridden")),
        reset: state.reset,
        changed_from_default: state.changed_from_default,
        highlighted: false,
        disabled_reason: state.disabled_reason,
        error: state.error,
        stacked: state.stacked && !state.compact_switch,
        compact_switch: state.compact_switch,
        control,
    };
    div().w_full().child(row)
}

/// Two closely related controls laid out side by side on a single row.
pub struct PairedRow {
    pub label: SharedString,
    pub help: SharedString,
    /// `(id_key, text)` shown in a wrapped tooltip when hovering the label or its info icon.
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

/// Two closely related controls laid out side by side on a single compact settings row.
pub fn paired_field_row(pair: PairedRow, _cx: &App) -> Div {
    let row = PairedSettingRow {
        label: pair.label,
        help: (!pair.help.is_empty()).then_some(pair.help),
        tooltip: pair.tooltip,
        first_sublabel: pair.first_sublabel,
        first_ctrl: pair.first_ctrl,
        separator: pair.separator,
        second_sublabel: pair.second_sublabel,
        second_ctrl: pair.second_ctrl,
        reset: pair.reset,
        changed_from_default: pair.changed_from_default,
        error: pair.error,
    };
    div().w_full().child(row)
}

/// Shared styled confirmation dialog with semantic circular icon halo and
/// capsule footer buttons.
pub struct ConfirmDialogSpec {
    pub id_prefix: &'static str,
    pub icon: IconName,
    pub title: SharedString,
    pub description: SharedString,
    pub confirm_label: SharedString,
    pub danger: bool,
}

pub fn open_confirm_dialog(
    spec: ConfirmDialogSpec,
    on_confirm: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    open_confirm_modal(
        ConfirmModalSpec::new(
            spec.id_prefix,
            spec.icon,
            spec.title,
            spec.description,
            t("settings.common.cancel"),
            spec.confirm_label,
        )
        .danger(spec.danger),
        Rc::new(on_confirm),
        window,
        cx,
    );
}
