//! Centered translucent 10-foot modal picker (`Overlay::Picker`) used for
//! Play Status, Compatibility tool, Sync method, FPS limit, VSync, Save
//! backup interval, and Ludusavi backup selection + confirmation.

use gpui_kit::assets::IconName;
use gpui_kit::component::slider::SliderState;
use gpui_kit::{Entity, ScrollHandle, SharedString, Subscription};
use irori_services::PlayStatus;
use irori_ui::i18n::t;
pub(crate) use irori_ui_bigpicture::hooks::PickerOption;
pub(crate) use irori_ui_bigpicture::types::{
    EditorRow, InstallChoiceRow, Overlay, PerfChoiceRow, PerfSliderRow, PickerKind, QuickChoiceRow,
    SAVE_INTERVALS, SyncMethod, controller_profile_display_name, format_backup_when, preset_desc,
    preset_label, save_interval_label,
};

mod extra_choices;
mod input;
mod modals;
mod options;
pub mod perf_choice;
mod render;
mod visual;
pub(crate) use visual::is_visual_editor_picker;

pub struct SliderModalState {
    pub row: PerfSliderRow,
    pub initial: u32,
    pub value: u32,
    pub state: Entity<SliderState>,
    pub(crate) _sub: Subscription,
}

pub struct PickerState {
    pub kind: PickerKind,
    pub ix: usize,
    pub scroll: ScrollHandle,
    pub slider: Option<SliderModalState>,
    /// True when focus in the visual Accent picker is on the Hue slider bar
    /// below the curated swatch grid.
    pub accent_hue_focus: bool,
    /// Current hue degree (`0..360`) on the Accent picker's Hue bar.
    pub accent_hue_deg: u16,
    /// True when focus in the visual Opacity picker is on the slider bar
    /// below the quick preset chips.
    pub backdrop_opacity_slider_focus: bool,
    /// Current opacity percent (`0..=100`) on the Opacity picker's slider bar.
    pub backdrop_opacity_pct: u8,
    /// Parent overlay to restore when this picker closes (e.g. `PerfStudio`,
    /// `HudCustomizer`, `Overlay::Menu`, `InstallSheet`, `ManageGame`).
    pub return_overlay: Option<Overlay>,
}

pub(super) fn play_status_desc(status: Option<PlayStatus>) -> SharedString {
    t(match status {
        None => "bigpicture.picker.status_none_desc",
        Some(PlayStatus::Playing) => "bigpicture.picker.status_playing_desc",
        Some(PlayStatus::Beaten) => "bigpicture.picker.status_beaten_desc",
        Some(PlayStatus::PlanToPlay) => "bigpicture.picker.status_plan_desc",
        Some(PlayStatus::OnHold) => "bigpicture.picker.status_on_hold_desc",
        Some(PlayStatus::Abandoned) => "bigpicture.picker.status_abandoned_desc",
        Some(PlayStatus::NotPlayed) => "bigpicture.picker.status_not_played_desc",
    })
}
