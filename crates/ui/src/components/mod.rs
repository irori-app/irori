//! Domain-aware components shared by feature crates.
//!
//! Pure, backend-free primitives live in [`irori_ui_kit::components`] and are
//! re-exported here to preserve existing `irori_ui::components::*` imports.

mod backdrop;
mod brand;
mod clip;
pub mod color_wheel;
mod cover;
mod ext_slot_bridge;
pub mod fomod;
mod logo_media;
pub mod match_dialog;
mod protondb;
mod status;
mod store_badge;
mod store_logo;
mod system_logo;

pub use irori_ui_kit::components::{
    action_button, animated_art::Placeholder, bp_layout_preview, capsule_controls,
    detail_row_chips, dialog_controls, dialog_helpers, ext_slot, form_controls, gdrive_sync,
    layout, media_card, modal_shell, pill, popover_controls, restore_list_dialog, review_text,
    section_card, setting_row, status_card, sync_widgets,
};
use irori_ui_kit::components::{capsule_tabs, drag, empty, page};

pub use action_button::{
    CapsuleBtn, CapsuleBtnExt, CapsuleBtnVariant, cap_btn, cap_btn_xs, cap_icon_btn,
    tonal_secondary_btn,
};
pub use backdrop::{
    ArtBackdrop, BackdropInk, ambient_blur_for, library_backdrop, library_backdrop_url,
    strongest_legible_weight,
};
pub use bp_layout_preview::{
    bp_accent_swatch, bp_cover_shape_card, bp_layout_card, bp_look_card, bp_theme_card,
};
pub use brand::{
    BrandMark, BrandWordmark, GOOGLE_SVG, GoogleMark, PROTONDB_SVG, clear_wordmark_cache,
    google_sign_in_button, mark_svg, protondb_icon, settings_sunset_svg, symbolic_icon_svg,
    wine_layers_svg, wordmark_svg,
};
pub use capsule_controls::{
    capsule_input, capsule_select, icon_capsule, responsive_page_header, status_banner_card,
};
pub use capsule_tabs::{CapsuleTab, CapsuleTabs};
pub use clip::{clip_length, clip_mark, is_clip};
pub use color_wheel::{
    ColorSwatchTrigger, ColorWheel, ColorWheelLabels, ColorWheelPick, ColorWheelReset,
    ColorWheelSwatch, ColorWheelTarget, standard_color_wheel_labels,
};
pub use cover::{
    ArtImage, GameCover, art_arrival, art_image, art_image_cover, art_img, art_img_cover,
    art_img_path, art_is_fresh, art_is_fresh_cover, art_loading, art_logo_aspect, art_logo_image,
    art_logo_tone, art_missing, cover_art_for, cover_radius, emulated_box_size_for_aspect,
    game_banner_card, is_contained_emulated_cover, missing_art_fill, physical_width,
    prefetch_hero_art, program_icon_cover, program_icon_img, standalone_cover_size,
};
pub use detail_row_chips::{DetailChipClickFn, DetailChipItem, detail_row_chip_group};
pub use dialog_helpers::{
    ModalBodyFn, ModalFooterFn, ModalShellSpec, clamped_modal_height, close_modal_button,
    modal_footer, open_dialog, open_modal_shell,
};
pub use drag::DraggedItem;
pub use empty::EmptyState;
pub use ext_slot_bridge::ui_slot_node_to_widget;
pub use fomod::{
    FomodCallbacks, FomodDoneFn, FomodErrFn, FomodLabels, FomodStepLabelFn, open_fomod_dialog_any,
};
pub use form_controls::{
    SegmentSelectFn, SegmentSpec, ToggleFn, input_row, segmented_pill, segmented_rail,
    segmented_track, select_row, switch_row, tonal_pill_surface,
};
pub use irori_engines::console_icons;
pub use irori_ui_kit::components::controller_hint_bar::{
    ControllerHintItem, controller_hint_bar, desktop_hint_bar,
};
pub use irori_ui_kit::components::track_select::{TrackSelectFn, TrackSelectLabels, track_select};
pub use irori_ui_kit::motion::{BackdropHistory, hero_seam_fade};
pub use layout::{
    GridSpec, card, card_grid, card_grid_capped, card_grid_columns, card_grid_natural_rows,
    divided_list, filter_toolbar_bar, grid_columns, heading_xs, muted_sm, muted_xs,
    responsive_grid, row_between, scrim_overlay, title_sm, with_grid_arrows,
};
pub use logo_media::{
    LogoBackdrop, LogoBoundsFn, LogoMediaHooks, MediaTransformFn, logo_backdrop_for,
    logo_backdrop_shell, logo_with_media, logo_with_media_custom,
};
pub use match_dialog::{
    MatchAfterSaveFn, MatchCandidate, MatchDialogLabels, MatchDialogSpec, MatchSaveFn,
    MatchSearchFn, open_match_dialog,
};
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
pub use status::{ProgressSummary, progress_text};
pub use status_card::{HeroStatusCard, inline_empty_state, key_value_row};
pub use store_badge::{BadgeMark, BadgeRow, MAX_BADGES, StoreBadge, badge_row};
pub use store_logo::{StoreLogo, runner_icon};
pub use system_logo::{SystemLogo, clear_system_logo_cache};
pub mod context_game;

mod media_task;
pub use media_task::media_task;
