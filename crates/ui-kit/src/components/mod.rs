//! Backend-free, non-generic GPUI components shared across Irori.

pub mod action_button;
pub mod animated_art;
pub mod bp_layout_preview;
pub mod brand;
pub mod capsule_controls;
pub mod capsule_tabs;
pub mod color_wheel;
pub mod controller_hint_bar;
pub mod detail_row_chips;
pub mod dialog_controls;
pub mod dialog_helpers;
pub mod drag;
pub mod empty;
pub mod ext_slot;
pub mod form_controls;
pub mod gdrive_sync;
pub mod layout;
pub mod logo_backdrop;
pub mod media_card;
pub mod modal_shell;
pub mod overview;
pub mod page;
pub mod panels;
pub mod pill;
pub mod popover_controls;
pub mod protondb;
pub mod restore_list_dialog;
pub mod review_text;
pub mod section_card;
pub mod setting_row;
pub mod settings_widgets;
pub mod status_card;
pub mod sync_widgets;
pub mod track_select;

pub use action_button::{
    CapsuleBtn, CapsuleBtnExt, CapsuleBtnVariant, cap_btn, cap_btn_xs, cap_icon_btn,
    tonal_secondary_btn,
};
pub use animated_art::{
    animated_frame_overlay, art_loading, art_missing, icon_side, missing_art_fill,
    program_icon_cover,
};
pub use bp_layout_preview::{
    bp_accent_swatch, bp_cover_shape_card, bp_layout_card, bp_look_card, bp_theme_card,
};
pub use brand::{
    BrandMark, BrandWordmark, GOOGLE_SVG, GoogleMark, PROTONDB_SVG, clear_wordmark_cache,
    google_sign_in_button, protondb_icon,
};
pub use capsule_controls::{
    capsule_input, capsule_select, icon_capsule, responsive_page_header, status_banner_card,
};
pub use capsule_tabs::{CapsuleTab, CapsuleTabs};
pub use color_wheel::{
    ColorSwatchTrigger, ColorWheel, ColorWheelLabels, ColorWheelPick, ColorWheelReset,
    ColorWheelSwatch, ColorWheelTarget, WHEEL_TEX_SIZE, hex6_to_hsv, hs_to_wheel_offset,
    hsla_to_hex6, hsv_to_hex6, hsv_to_rgb, rgb_to_hsv, wcag_contrast_ratio, wheel_point_to_hs,
};
pub use controller_hint_bar::{ControllerHintItem, controller_hint_bar, desktop_hint_bar};
pub use detail_row_chips::{DetailChipClickFn, DetailChipItem, detail_row_chip_group};
pub use dialog_helpers::{
    ModalBodyFn, ModalFooterFn, ModalShellSpec, clamped_modal_height, close_modal_button,
    modal_footer, open_dialog, open_modal_shell,
};
pub use drag::DraggedItem;
pub use empty::EmptyState;
pub use ext_slot::{
    ExtSlotActionFn, ExtSlotInteraction, ExtSlotWidget, apply_ext_slot_feedback,
    ext_slot_action_handler, is_safe_https_href, render_ext_slot_widget, slot_pill_tone,
};
pub use form_controls::{
    SegmentSelectFn, SegmentSpec, ToggleFn, input_row, segmented_pill, segmented_rail,
    segmented_track, select_row, switch_row, tonal_pill_surface,
};
pub use layout::{
    GridSpec, card, card_grid, card_grid_capped, card_grid_columns, card_grid_natural_rows,
    divided_list, filter_toolbar_bar, grid_columns, heading_xs, muted_sm, muted_xs,
    responsive_grid, row_between, scrim_overlay, title_sm, with_grid_arrows,
};
pub use logo_backdrop::{LogoBackdrop, logo_backdrop_shell};
pub use media_card::{
    MusicCapsuleVisual, ffmpeg_hint_banner, media_card_body_text, media_card_shell,
    media_card_thumb_frame, music_capsule_shell,
};
pub use modal_shell::{
    ConfirmModalSpec, ModalActionFn, ModalShell, clamped_modal_width, modal_title_with_icon,
    open_confirm_for_entity, open_confirm_modal,
};
pub use page::{PageHeader, SectionTitle};
pub use pill::{
    CAPSULE_RADIUS, Pill, PillTone, pill_div, status_banner, status_dot, status_dot_icon,
};
pub use protondb::{
    protondb_badge_pill, protondb_tier_accent, protondb_tier_fg, protondb_tier_label,
};
pub use restore_list_dialog::{
    RestoreAllFn, RestoreBatchFn, RestoreCountLabelFn, RestoreHintFn, RestoreLabelsFn,
    RestoreListDialog, RestoreListDialogSpec, RestoreListLabels, RestoreListRow,
    RestoreSuccessMsgFn, RestoreSummaryView, matching_restore_rows, open_restore_list_dialog,
    restore_summary_row, restore_summary_view,
};
pub use section_card::{SectionCard, divided_stack};
pub use setting_row::{
    DisclosureRow, PairedSettingRow, RowClickFn, SettingRow, capsule_input_shell,
    label_with_tooltip,
};
pub use status_card::{HeroStatusCard, inline_empty_state, key_value_row};
pub use track_select::{TrackSelectFn, TrackSelectLabels, track_select};

pub mod menu_shortcut;
pub mod scene_badge;
pub mod studio_art;
