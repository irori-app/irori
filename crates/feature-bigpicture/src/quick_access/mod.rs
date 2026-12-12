//! Unified 4-tab Left Irori Sidebar model (Menu, Performance, Audio, Controllers).

pub(crate) mod actions;
pub(crate) mod media;
pub(crate) mod rows;
pub(crate) mod view;

use gpui_kit::SharedString;
use gpui_kit::assets::IconName;
use irori_core::GameId;
use irori_core::big_picture_prefs::StartupIntroMode;
use irori_core::controller_prefs::{
    ConfirmButton, DEFAULT_GAME_PROFILE_ID, GameRemapProfile, GlyphStyle,
};
use irori_ui::i18n::t;

use crate::model::MenuItem;

/// Tabs in the unified left Irori sidebar, switched with LB / RB.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum QuickTab {
    #[default]
    Menu,
    Performance,
    Audio,
    Controllers,
}

impl QuickTab {
    pub const ALL: [Self; 4] = [
        Self::Menu,
        Self::Performance,
        Self::Audio,
        Self::Controllers,
    ];

    pub fn step(self, delta: isize) -> Self {
        let ix = Self::ALL.iter().position(|t| *t == self).unwrap_or(0) as isize;
        let len = Self::ALL.len() as isize;
        Self::ALL[(ix + delta).rem_euclid(len) as usize]
    }

    pub fn label(self) -> SharedString {
        t(match self {
            Self::Menu => "bigpicture.menu.title",
            Self::Performance => "bigpicture.quick.tab.performance",
            Self::Audio => "bigpicture.quick.tab.audio",
            Self::Controllers => "bigpicture.quick.tab.controllers",
        })
    }

    pub fn icon(self) -> IconName {
        match self {
            Self::Menu => IconName::LayoutGrid,
            Self::Performance => IconName::Gauge,
            Self::Audio => IconName::Volume2,
            Self::Controllers => IconName::Gamepad2,
        }
    }
}

/// Interactive row inside a [`QuickTab`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum QuickRow {
    /// Big Picture navigation destinations on `QuickTab::Menu`.
    NavHome,
    NavLibrary,
    NavMods,
    NavMediaActivity,
    OpenPower,
    /// Display/customization menu entries (shown on `QuickTab::Controllers` when idle).
    Menu(MenuItem),
    /// Toggle offline mode (`Backend::set_working_offline`).
    OfflineMode,
    /// Performance tab summary doors opening the 10-foot Performance Studio.
    OpenPerfHud,
    OpenPerfFrameGen,
    OpenPerfPostFx,
    OpenPerfUpscaling,
    OpenPerfSystem,
    /// 1-click Save & Restart running game after changing next-launch enhancers.
    RestartRunningGame(GameId),
    /// Compact horizontal Media Transport row (`Prev | Play/Pause | Next`).
    MediaPlayPause,
    MediaVolume,
    MediaSwitchPlayer,
    LaunchYtmRs,
    /// Audio tab sound output switcher.
    AudioOutput,
    /// Audio tab navigation sounds cycle.
    AudioNavSounds,
    /// Audio tab startup splash + jingle mode cycle (hidden while a game runs).
    AudioStartupIntro,
    /// Controller glyph family cycle (`Auto`, `Xbox`, `PlayStation`, `Nintendo`).
    GlyphStyle,
    /// Face button used to confirm (`Auto`, `South`, `East`).
    ConfirmButton,
    /// Hide the mouse pointer when using a controller.
    HidePointer,
    /// Enable/disable in-game SDL button remapping.
    GameRemapEnabled,
    /// Active global in-game remap profile cycle.
    GameRemapProfile,
    /// Disconnect a Bluetooth controller (`(address, label)`).
    DisconnectController(String, String),
    /// Activity tab: bring a running game to front.
    ResumeGame(GameId),
    /// Activity tab: stop a running game.
    StopGame(GameId),
    /// Activity tab: pause or resume active downloads.
    ToggleDownloads,
    /// Activity tab: refresh all connected stores.
    RefreshLibrary,
}

impl QuickRow {
    pub fn has_value(&self) -> bool {
        matches!(
            self,
            Self::Menu(MenuItem::SoundOutput)
                | Self::Menu(MenuItem::InterfaceSize(_))
                | Self::Menu(MenuItem::Layout(_))
                | Self::Menu(MenuItem::Sounds(_))
                | Self::OfflineMode
                | Self::MediaPlayPause
                | Self::MediaVolume
                | Self::MediaSwitchPlayer
                | Self::AudioOutput
                | Self::AudioNavSounds
                | Self::AudioStartupIntro
                | Self::GlyphStyle
                | Self::ConfirmButton
                | Self::HidePointer
                | Self::GameRemapEnabled
                | Self::GameRemapProfile
        )
    }
}

pub(crate) const BG_FPS_CAPS: [u32; 4] = [0, 10, 15, 30];

pub(crate) fn step_bg_fps_cap(current: u32, delta: isize) -> u32 {
    let ix = BG_FPS_CAPS.iter().position(|v| *v == current).unwrap_or(1) as isize;
    let len = BG_FPS_CAPS.len() as isize;
    BG_FPS_CAPS[(ix + delta).rem_euclid(len) as usize]
}

#[cfg(test)]
pub(crate) fn toggle_hud_mode(current: irori_core::GlobalHudMode) -> irori_core::GlobalHudMode {
    match current {
        irori_core::GlobalHudMode::Off => irori_core::GlobalHudMode::IroriProfile,
        irori_core::GlobalHudMode::IroriProfile | irori_core::GlobalHudMode::MangoHudUserConfig => {
            irori_core::GlobalHudMode::Off
        }
    }
}

pub(crate) fn step_glyph_style(current: GlyphStyle, delta: isize) -> GlyphStyle {
    const ALL: [GlyphStyle; 4] = [
        GlyphStyle::Auto,
        GlyphStyle::Xbox,
        GlyphStyle::PlayStation,
        GlyphStyle::Nintendo,
    ];
    let ix = ALL.iter().position(|g| *g == current).unwrap_or(0) as isize;
    let len = ALL.len() as isize;
    ALL[(ix + delta).rem_euclid(len) as usize]
}

pub(crate) fn step_confirm_button(current: ConfirmButton, delta: isize) -> ConfirmButton {
    const ALL: [ConfirmButton; 3] = [
        ConfirmButton::Auto,
        ConfirmButton::South,
        ConfirmButton::East,
    ];
    let ix = ALL.iter().position(|c| *c == current).unwrap_or(0) as isize;
    let len = ALL.len() as isize;
    ALL[(ix + delta).rem_euclid(len) as usize]
}

pub(crate) fn step_startup_intro(current: StartupIntroMode, delta: isize) -> StartupIntroMode {
    const ALL: [StartupIntroMode; 4] = [
        StartupIntroMode::VoiceAndChime,
        StartupIntroMode::ChimeOnly,
        StartupIntroMode::VisualOnly,
        StartupIntroMode::Off,
    ];
    let ix = ALL.iter().position(|m| *m == current).unwrap_or(0) as isize;
    let len = ALL.len() as isize;
    ALL[(ix + delta).rem_euclid(len) as usize]
}

pub(crate) fn startup_intro_value_key(mode: StartupIntroMode) -> &'static str {
    match mode {
        StartupIntroMode::VoiceAndChime => "bigpicture.intro.voice_and_chime",
        StartupIntroMode::ChimeOnly => "bigpicture.intro.chime_only",
        StartupIntroMode::VisualOnly => "bigpicture.intro.visual_only",
        StartupIntroMode::Off => "bigpicture.intro.off",
    }
}

pub(crate) fn step_remap_profile(
    current: Option<&str>,
    profiles: &[GameRemapProfile],
    delta: isize,
) -> Option<String> {
    let mut ids: Vec<Option<String>> = Vec::with_capacity(profiles.len() + 1);
    ids.push(None);
    for p in profiles {
        ids.push(Some(p.id.clone()));
    }
    let cur = match current {
        None | Some("") | Some(DEFAULT_GAME_PROFILE_ID) => None,
        Some(id) => Some(id),
    };
    let ix = ids.iter().position(|v| v.as_deref() == cur).unwrap_or(0) as isize;
    let len = ids.len() as isize;
    ids[(ix + delta).rem_euclid(len) as usize].clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_tab_steps_around_in_both_directions() {
        assert_eq!(QuickTab::Menu.step(1), QuickTab::Performance);
        assert_eq!(QuickTab::Menu.step(-1), QuickTab::Controllers);
        assert_eq!(QuickTab::Controllers.step(1), QuickTab::Menu);
    }

    #[test]
    fn performance_enhancers_and_glyph_cycles_wrap_cleanly() {
        assert_eq!(step_bg_fps_cap(0, 1), 10);
        assert_eq!(step_bg_fps_cap(30, 1), 0);
        assert_eq!(
            toggle_hud_mode(irori_core::GlobalHudMode::Off),
            irori_core::GlobalHudMode::IroriProfile
        );
        assert_eq!(step_glyph_style(GlyphStyle::Auto, 1), GlyphStyle::Xbox);
        assert_eq!(step_glyph_style(GlyphStyle::Auto, -1), GlyphStyle::Nintendo);
        assert_eq!(
            step_confirm_button(ConfirmButton::Auto, 1),
            ConfirmButton::South
        );
        assert_eq!(
            step_confirm_button(ConfirmButton::East, 1),
            ConfirmButton::Auto
        );
        let profiles = vec![GameRemapProfile {
            id: "souls".into(),
            name: "Souls".into(),
            remaps: Default::default(),
        }];
        assert_eq!(
            step_remap_profile(None, &profiles, 1).as_deref(),
            Some("souls")
        );
        assert_eq!(step_remap_profile(Some("souls"), &profiles, 1), None);
    }
}
