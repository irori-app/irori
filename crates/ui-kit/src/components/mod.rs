//! Backend-free, non-generic GPUI components shared across Irori.

pub mod action_button;
pub mod capsule_tabs;
pub mod dialog_helpers;
pub mod drag;
pub mod empty;
pub mod form_controls;
pub mod modal_shell;
pub mod page;
pub mod pill;
pub mod section_card;
pub mod setting_row;
pub mod status_card;

pub use action_button::{CapsuleBtn, CapsuleBtnVariant};
pub use capsule_tabs::{CapsuleTab, CapsuleTabs};
pub use dialog_helpers::{
    ModalBodyFn, ModalFooterFn, ModalShellSpec, clamped_modal_height, close_modal_button,
    modal_footer, open_modal_shell,
};
pub use drag::DraggedItem;
pub use empty::EmptyState;
pub use form_controls::{
    SegmentSelectFn, SegmentSpec, ToggleFn, input_row, segmented_rail, select_row, switch_row,
};
pub use modal_shell::{
    ConfirmModalSpec, ModalActionFn, ModalShell, clamped_modal_width, modal_title_with_icon,
    open_confirm_modal,
};
pub use page::{PageHeader, SectionTitle};
pub use pill::{CAPSULE_RADIUS, Pill, PillTone, pill_div, status_banner};
pub use section_card::{SectionCard, divided_stack};
pub use setting_row::{
    DisclosureRow, PairedSettingRow, RowClickFn, SettingRow, capsule_input_shell,
    label_with_tooltip,
};
pub use status_card::{HeroStatusCard, inline_empty_state, key_value_row};
