//! Unified 5-tab Quick Access sidebar types (`QuickTab`, `QuickRow`) and pure
//! choice/label steppers shared across Big Picture core and satellites.

use gpui_kit::SharedString;
use gpui_kit::assets::IconName;
use irori_core::GameId;
use irori_settings_schema::{
    big_picture_prefs::{LaunchSplashLayout, NavSounds, StartupIntroMode},
    controller_prefs::{ConfirmButton, DEFAULT_GAME_PROFILE_ID, GameRemapProfile, GlyphStyle},
};
use irori_ui::i18n::t;

use crate::model::MenuItem;
use crate::row_helpers::{cycle_slice, slice_index};

/// Tabs in the unified Quick Access sidebar, switched with LB / RB.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum QuickTab {
    #[default]
    Menu,
    Performance,
    Audio,
    Controllers,
    System,
}

impl QuickTab {
    pub const ALL: [Self; 5] = [
        Self::Menu,
        Self::Performance,
        Self::Audio,
        Self::Controllers,
        Self::System,
    ];

    pub fn step(self, delta: isize) -> Self {
        cycle_slice(&Self::ALL, self, delta)
    }

    /// Tabs that have at least one supported entry under the compiled Big Picture
    /// satellites (`Performance` is hidden when `feature-bp-tuning` is absent and
    /// no running game requires a restart).
    pub fn visible_tabs(has_bp_tuning: bool, enhancer_restart_needed: bool) -> Vec<Self> {
        Self::ALL
            .into_iter()
            .filter(|tab| *tab != Self::Performance || has_bp_tuning || enhancer_restart_needed)
            .collect()
    }

    /// Step across [`Self::visible_tabs`] so `LB`/`RB` never land on an empty tab.
    pub fn step_visible(
        self,
        delta: isize,
        has_bp_tuning: bool,
        enhancer_restart_needed: bool,
    ) -> Self {
        let tabs = Self::visible_tabs(has_bp_tuning, enhancer_restart_needed);
        cycle_slice(&tabs, self, delta)
    }

    /// Clamp an unavailable tab to [`Self::Menu`].
    pub fn normalize_visible(self, has_bp_tuning: bool, enhancer_restart_needed: bool) -> Self {
        if self == Self::Performance && !has_bp_tuning && !enhancer_restart_needed {
            Self::Menu
        } else {
            self
        }
    }

    pub fn label(self) -> SharedString {
        t(match self {
            Self::Menu => "bigpicture.menu.title",
            Self::Performance => "bigpicture.quick.tab.performance",
            Self::Audio => "bigpicture.quick.tab.audio",
            Self::Controllers => "bigpicture.quick.tab.controllers",
            Self::System => "bigpicture.quick.tab.system",
        })
    }

    pub fn icon(self) -> IconName {
        match self {
            Self::Menu => IconName::LayoutGrid,
            Self::Performance => IconName::Gauge,
            Self::Audio => IconName::Volume2,
            Self::Controllers => IconName::Gamepad2,
            Self::System => IconName::SlidersHorizontal,
        }
    }
}

/// Interactive row inside a [`QuickTab`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuickRow {
    NavHome,
    NavLibrary,
    NavMods,
    NavMediaActivity,
    Customize,
    OpenPower,
    Menu(MenuItem),
    OfflineMode,
    OpenPerfHud,
    OpenPerfFrameGen,
    OpenPerfPostFx,
    OpenPerfUpscaling,
    OpenPerfSystem,
    BackgroundMute,
    BackgroundFps,
    BackgroundPause,
    RestartRunningGame(GameId),
    MediaPlayPause,
    MediaVolume,
    MediaSwitchPlayer,
    LaunchYtmRs,
    AudioOutput,
    SystemVolume,
    AudioNavSounds,
    AudioStartupIntro,
    LaunchSplash,
    AmbientScope,
    AmbientPreviews,
    AmbientDelay,
    AmbientStoreTrailers,
    AmbientPreviewVolume,
    AmbientMusicVolume,
    AmbientCollectionMusic(irori_services::CategoryRef, SharedString),
    AmbientLibraryMusic,
    GlyphStyle,
    ConfirmButton,
    HidePointer,
    GameRemapEnabled,
    GameRemapProfile,
    VirtualXboxPad,
    SteamControllerMode,
    DsuServer,
    ConfigureDsuEmulators,
    DisconnectController(String, String),
    ResumeGame(GameId),
    ConfigureGame(GameId),
    StopGame(GameId),
    CancelEnd,
    ConfirmEnd(GameId, bool),
    /// Open external window discovered on the host desktop/session.
    OpenWindowRow(irori_services::game_window::OpenWindow),
    /// Open the Compose & Send in-game OSK while a game is running.
    OpenGameOsk,
    /// Save a replay clip while a game runs (shown in Steam Game Mode).
    SaveClip,
    /// Mark a moment in the running game (shown in Steam Game Mode).
    MarkMoment,
    /// System tab: unlock deferred OS keyring when logins are unreadable.
    UnlockKeyring,
    /// System tab: adjust built-in panel brightness (Linux backlight only).
    Brightness,
    /// System tab: open 10-foot Wi-Fi sheet.
    OpenWifi,
    /// System tab: open 10-foot Bluetooth sheet.
    OpenBluetooth,
    /// System tab: open 10-foot Display selector sheet.
    OpenDisplay,
    /// Activity tab: pause or resume active downloads.
    ToggleDownloads,
    RefreshLibrary,
    /// System tab: open 10-foot native Linux installed apps importer.
    OpenDesktopApps,
}

impl QuickRow {
    pub fn has_value(&self) -> bool {
        matches!(
            self,
            Self::Brightness
                | Self::MediaPlayPause
                | Self::MediaVolume
                | Self::MediaSwitchPlayer
                | Self::SystemVolume
                | Self::BackgroundFps
                | Self::AudioNavSounds
                | Self::AudioStartupIntro
                | Self::Menu(MenuItem::InterfaceSize(_))
                | Self::LaunchSplash
                | Self::AmbientScope
                | Self::AmbientDelay
                | Self::AmbientPreviewVolume
                | Self::AmbientMusicVolume
                | Self::GlyphStyle
                | Self::ConfirmButton
                | Self::GameRemapProfile
        )
    }
}

pub const BG_FPS_CAPS: [u32; 4] = [0, 10, 15, 30];
pub const NAV_SOUNDS_ALL: [NavSounds; 3] = [NavSounds::Off, NavSounds::Soft, NavSounds::Classic];
pub const STARTUP_INTRO_ALL: [StartupIntroMode; 4] = [
    StartupIntroMode::VoiceAndChime,
    StartupIntroMode::ChimeOnly,
    StartupIntroMode::VisualOnly,
    StartupIntroMode::Off,
];
pub const LAUNCH_SPLASH_ALL: [LaunchSplashLayout; 3] = [
    LaunchSplashLayout::Centred,
    LaunchSplashLayout::Cinema,
    LaunchSplashLayout::Off,
];
pub const GLYPH_STYLE_ALL: [GlyphStyle; 4] = [
    GlyphStyle::Auto,
    GlyphStyle::Xbox,
    GlyphStyle::PlayStation,
    GlyphStyle::Nintendo,
];
pub const CONFIRM_BUTTON_ALL: [ConfirmButton; 3] = [
    ConfirmButton::Auto,
    ConfirmButton::South,
    ConfirmButton::East,
];

pub fn step_bg_fps_cap(current: u32, delta: isize) -> u32 {
    let ix = BG_FPS_CAPS.iter().position(|v| *v == current).unwrap_or(1) as isize;
    let next = (ix + delta).rem_euclid(BG_FPS_CAPS.len() as isize) as usize;
    BG_FPS_CAPS.get(next).copied().unwrap_or(current)
}

pub fn toggle_hud_mode(
    current: irori_settings_schema::GlobalHudMode,
) -> irori_settings_schema::GlobalHudMode {
    match current {
        irori_settings_schema::GlobalHudMode::Off => {
            irori_settings_schema::GlobalHudMode::IroriProfile
        }
        irori_settings_schema::GlobalHudMode::IroriProfile
        | irori_settings_schema::GlobalHudMode::MangoHudUserConfig => {
            irori_settings_schema::GlobalHudMode::Off
        }
    }
}

pub fn step_glyph_style(current: GlyphStyle, delta: isize) -> GlyphStyle {
    cycle_slice(&GLYPH_STYLE_ALL, current, delta)
}

pub fn step_confirm_button(current: ConfirmButton, delta: isize) -> ConfirmButton {
    cycle_slice(&CONFIRM_BUTTON_ALL, current, delta)
}

pub fn step_startup_intro(current: StartupIntroMode, delta: isize) -> StartupIntroMode {
    cycle_slice(&STARTUP_INTRO_ALL, current, delta)
}

pub fn step_launch_splash(current: LaunchSplashLayout, delta: isize) -> LaunchSplashLayout {
    cycle_slice(&LAUNCH_SPLASH_ALL, current, delta)
}

pub fn nav_sounds_label(sounds: NavSounds) -> SharedString {
    t(match sounds {
        NavSounds::Off => "bigpicture.sounds.off",
        NavSounds::Soft => "bigpicture.sounds.soft",
        NavSounds::Classic => "bigpicture.sounds.classic",
    })
}

pub fn glyph_style_label(style: GlyphStyle) -> SharedString {
    match style {
        GlyphStyle::Auto => t("bigpicture.quick.glyph_auto"),
        GlyphStyle::Xbox => SharedString::new_static("Xbox"),
        GlyphStyle::PlayStation => SharedString::new_static("PlayStation"),
        GlyphStyle::Nintendo => SharedString::new_static("Nintendo"),
    }
}

pub fn confirm_button_label(button: ConfirmButton) -> SharedString {
    t(match button {
        ConfirmButton::Auto => "bigpicture.perf.auto",
        ConfirmButton::South => "bigpicture.quick.confirm_south",
        ConfirmButton::East => "bigpicture.quick.confirm_east",
    })
}

pub fn startup_intro_value_key(mode: StartupIntroMode) -> &'static str {
    match mode {
        StartupIntroMode::VoiceAndChime => "bigpicture.intro.voice_and_chime",
        StartupIntroMode::ChimeOnly => "bigpicture.intro.chime_only",
        StartupIntroMode::VisualOnly => "bigpicture.intro.visual_only",
        StartupIntroMode::Off => "bigpicture.intro.off",
    }
}

pub fn launch_splash_value_key(layout: LaunchSplashLayout) -> &'static str {
    match layout {
        LaunchSplashLayout::Centred => "bigpicture.launch_splash.centred",
        LaunchSplashLayout::Cinema => "bigpicture.launch_splash.cinema",
        LaunchSplashLayout::Off => "bigpicture.launch_splash.off",
    }
}

pub fn step_remap_profile(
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

impl QuickRow {
    /// Whether this row's backing Big Picture satellite is compiled and mounted.
    pub fn is_supported(
        &self,
        has_bp_tuning: bool,
        has_bp_store: bool,
        has_mod_store: bool,
    ) -> bool {
        match self {
            Self::OpenGameOsk
            | Self::OpenPerfHud
            | Self::OpenPerfFrameGen
            | Self::OpenPerfPostFx
            | Self::OpenPerfUpscaling
            | Self::OpenPerfSystem
            | Self::BackgroundMute
            | Self::BackgroundFps
            | Self::BackgroundPause
            | Self::ConfigureDsuEmulators
            | Self::UnlockKeyring
            | Self::Brightness
            | Self::OpenWifi
            | Self::OpenBluetooth
            | Self::OpenDisplay => has_bp_tuning,
            Self::NavMediaActivity => has_bp_store,
            Self::NavMods => has_mod_store,
            _ => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_tab_steps_around_in_both_directions() {
        assert_eq!(QuickTab::Menu.step(1), QuickTab::Performance);
        assert_eq!(QuickTab::Performance.step(1), QuickTab::Audio);
        assert_eq!(QuickTab::Audio.step(1), QuickTab::Controllers);
        assert_eq!(QuickTab::Controllers.step(1), QuickTab::System);
        assert_eq!(QuickTab::System.step(1), QuickTab::Menu);
        assert_eq!(QuickTab::Menu.step(-1), QuickTab::System);
        assert_eq!(QuickTab::System.step(-1), QuickTab::Controllers);
        assert_eq!(
            QuickTab::visible_tabs(false, false),
            vec![
                QuickTab::Menu,
                QuickTab::Audio,
                QuickTab::Controllers,
                QuickTab::System
            ]
        );
        assert_eq!(
            QuickTab::Menu.step_visible(1, false, false),
            QuickTab::Audio
        );
        assert_eq!(
            QuickTab::Audio.step_visible(-1, false, false),
            QuickTab::Menu
        );
        assert_eq!(
            QuickTab::Performance.normalize_visible(false, false),
            QuickTab::Menu
        );
        assert_eq!(
            QuickTab::Performance.normalize_visible(false, true),
            QuickTab::Performance
        );
    }

    #[test]
    fn performance_enhancers_and_glyph_cycles_wrap_cleanly() {
        assert_eq!(step_bg_fps_cap(0, 1), 10);
        assert_eq!(step_bg_fps_cap(30, 1), 0);
        assert_eq!(step_bg_fps_cap(10, -1), 0);
        assert_eq!(
            toggle_hud_mode(irori_settings_schema::GlobalHudMode::Off),
            irori_settings_schema::GlobalHudMode::IroriProfile
        );
        assert_eq!(
            toggle_hud_mode(irori_settings_schema::GlobalHudMode::IroriProfile),
            irori_settings_schema::GlobalHudMode::Off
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

    #[test]
    fn quick_row_hides_disabled_satellite_entries() {
        assert!(QuickRow::NavHome.is_supported(false, false, false));
        assert!(QuickRow::OfflineMode.is_supported(false, false, false));
        assert!(!QuickRow::OpenPerfHud.is_supported(false, true, true));
        assert!(QuickRow::OpenPerfHud.is_supported(true, false, false));
        assert!(!QuickRow::OpenWifi.is_supported(false, true, true));
        assert!(!QuickRow::OpenGameOsk.is_supported(false, true, true));
        assert!(!QuickRow::NavMediaActivity.is_supported(true, false, false));
        assert!(QuickRow::NavMediaActivity.is_supported(false, true, false));
        assert!(!QuickRow::NavMods.is_supported(true, true, false));
        assert!(QuickRow::NavMods.is_supported(false, false, true));
    }
}
