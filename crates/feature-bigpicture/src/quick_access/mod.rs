//! Unified 4-tab Left Irori Sidebar model (Menu, Performance, Audio, Controllers).

pub(crate) mod actions;
pub(crate) mod media;
pub(crate) mod rows;
pub(crate) mod view;

use gpui_kit::SharedString;
use gpui_kit::assets::IconName;
use irori_core::GameId;
use irori_core::big_picture_prefs::{LaunchSplashLayout, NavSounds, StartupIntroMode};
use irori_core::controller_prefs::{
    ConfirmButton, DEFAULT_GAME_PROFILE_ID, GameRemapProfile, GlyphStyle,
};
use irori_ui::i18n::t;

use crate::model::MenuItem;
use crate::view::row_helpers::{cycle_slice, slice_index};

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
    pub(crate) const ALL: [Self; 4] = [
        Self::Menu,
        Self::Performance,
        Self::Audio,
        Self::Controllers,
    ];

    pub(crate) fn step(self, delta: isize) -> Self {
        cycle_slice(&Self::ALL, self, delta)
    }

    pub(crate) fn label(self) -> SharedString {
        t(match self {
            Self::Menu => "bigpicture.menu.title",
            Self::Performance => "bigpicture.quick.tab.performance",
            Self::Audio => "bigpicture.quick.tab.audio",
            Self::Controllers => "bigpicture.quick.tab.controllers",
        })
    }

    pub(crate) fn icon(self) -> IconName {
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
    NavHome,
    NavLibrary,
    NavMods,
    NavMediaActivity,
    OpenPower,
    Menu(MenuItem),
    OfflineMode,
    OpenPerfHud,
    OpenPerfFrameGen,
    OpenPerfPostFx,
    OpenPerfUpscaling,
    OpenPerfSystem,
    RestartRunningGame(GameId),
    MediaPlayPause,
    MediaVolume,
    MediaSwitchPlayer,
    LaunchYtmRs,
    AudioOutput,
    AudioNavSounds,
    AudioStartupIntro,
    AudioLaunchSplash,
    GlyphStyle,
    ConfirmButton,
    HidePointer,
    GameRemapEnabled,
    GameRemapProfile,
    DisconnectController(String, String),
    ResumeGame(GameId),
    StopGame(GameId),
    ToggleDownloads,
    RefreshLibrary,
}

pub(crate) const BG_FPS_CAPS: [u32; 4] = [0, 10, 15, 30];
pub(crate) const NAV_SOUNDS_ALL: [NavSounds; 3] =
    [NavSounds::Off, NavSounds::Soft, NavSounds::Classic];
pub(crate) const STARTUP_INTRO_ALL: [StartupIntroMode; 4] = [
    StartupIntroMode::VoiceAndChime,
    StartupIntroMode::ChimeOnly,
    StartupIntroMode::VisualOnly,
    StartupIntroMode::Off,
];
pub(crate) const LAUNCH_SPLASH_ALL: [LaunchSplashLayout; 3] = [
    LaunchSplashLayout::Centred,
    LaunchSplashLayout::Cinema,
    LaunchSplashLayout::Off,
];
pub(crate) const GLYPH_STYLE_ALL: [GlyphStyle; 4] = [
    GlyphStyle::Auto,
    GlyphStyle::Xbox,
    GlyphStyle::PlayStation,
    GlyphStyle::Nintendo,
];
pub(crate) const CONFIRM_BUTTON_ALL: [ConfirmButton; 3] = [
    ConfirmButton::Auto,
    ConfirmButton::South,
    ConfirmButton::East,
];

pub(crate) fn step_bg_fps_cap(current: u32, delta: isize) -> u32 {
    let ix = BG_FPS_CAPS.iter().position(|v| *v == current).unwrap_or(1) as isize;
    let next = (ix + delta).rem_euclid(BG_FPS_CAPS.len() as isize) as usize;
    BG_FPS_CAPS.get(next).copied().unwrap_or(current)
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
    cycle_slice(&GLYPH_STYLE_ALL, current, delta)
}

pub(crate) fn step_confirm_button(current: ConfirmButton, delta: isize) -> ConfirmButton {
    cycle_slice(&CONFIRM_BUTTON_ALL, current, delta)
}

pub(crate) fn step_startup_intro(current: StartupIntroMode, delta: isize) -> StartupIntroMode {
    cycle_slice(&STARTUP_INTRO_ALL, current, delta)
}

pub(crate) fn step_launch_splash(current: LaunchSplashLayout, delta: isize) -> LaunchSplashLayout {
    cycle_slice(&LAUNCH_SPLASH_ALL, current, delta)
}

pub(crate) fn nav_sounds_label(sounds: NavSounds) -> SharedString {
    t(match sounds {
        NavSounds::Off => "bigpicture.sounds.off",
        NavSounds::Soft => "bigpicture.sounds.soft",
        NavSounds::Classic => "bigpicture.sounds.classic",
    })
}

pub(crate) fn glyph_style_label(style: GlyphStyle) -> SharedString {
    match style {
        GlyphStyle::Auto => t("bigpicture.quick.glyph_auto"),
        GlyphStyle::Xbox => SharedString::new_static("Xbox"),
        GlyphStyle::PlayStation => SharedString::new_static("PlayStation"),
        GlyphStyle::Nintendo => SharedString::new_static("Nintendo"),
    }
}

pub(crate) fn confirm_button_label(button: ConfirmButton) -> SharedString {
    t(match button {
        ConfirmButton::Auto => "bigpicture.perf.auto",
        ConfirmButton::South => "bigpicture.quick.confirm_south",
        ConfirmButton::East => "bigpicture.quick.confirm_east",
    })
}

pub(crate) fn startup_intro_value_key(mode: StartupIntroMode) -> &'static str {
    match mode {
        StartupIntroMode::VoiceAndChime => "bigpicture.intro.voice_and_chime",
        StartupIntroMode::ChimeOnly => "bigpicture.intro.chime_only",
        StartupIntroMode::VisualOnly => "bigpicture.intro.visual_only",
        StartupIntroMode::Off => "bigpicture.intro.off",
    }
}

pub(crate) fn launch_splash_value_key(layout: LaunchSplashLayout) -> &'static str {
    match layout {
        LaunchSplashLayout::Centred => "bigpicture.launch_splash.centred",
        LaunchSplashLayout::Cinema => "bigpicture.launch_splash.cinema",
        LaunchSplashLayout::Off => "bigpicture.launch_splash.off",
    }
}

pub(crate) fn step_remap_profile(
    current: Option<&str>,
    profiles: &[GameRemapProfile],
    delta: isize,
) -> Option<String> {
    let mut ids: Vec<Option<String>> = Vec::with_capacity(profiles.len() + 1);
    ids.push(None);
    ids.extend(profiles.iter().map(|p| Some(p.id.clone())));
    let cur = match current {
        None | Some("") | Some(DEFAULT_GAME_PROFILE_ID) => None,
        Some(id) => Some(id.to_string()),
    };
    let ix = slice_index(&ids, &cur) as isize;
    let next = (ix + delta).rem_euclid(ids.len() as isize) as usize;
    ids.get(next).cloned().flatten()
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
