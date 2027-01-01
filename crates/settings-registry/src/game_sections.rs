//! Section definitions, route aliases, and search page metadata for
//! `GameSettingsView`.

use gpui_kit::SharedString;
use gpui_kit::assets::IconName;
use irori_ui::i18n::t;

/// Sections of a game's settings page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GameSection {
    /// What the game changes from the defaults, from every section.
    Changed,
    Wine,
    Launch,
    /// Display & GPU, Frame Rate & Sync, and Gamescope sub-tabs.
    DisplayPerformance,
    PerformanceHud,
    /// OptiScaler upscaling, OptiFG, and low latency settings.
    OptiScaler,
    /// Per-game Linux frame generation (LSFG-VK, MAKO, AFMF, Smooth Motion).
    FrameGen,
    Upscaling,
    /// ReShade & RenoDX HDR and vkBasalt sub-tabs.
    ShadersHdr,
    Replay,
    Mods,
    HexPatches,
    Cheats,
    Textures,
    CloudSaves,
    Artwork,
    Log,
}

irori_ui::theme_destinations! {
    GameSection {
        Self::Changed => "game-settings.changed": Inherit;
        Self::Wine => "game-settings.wine": Inherit;
        Self::Launch => "game-settings.launch": Protected(Permission);
        Self::DisplayPerformance => "game-settings.display-performance": Inherit;
        Self::PerformanceHud => "game-settings.performance-hud": Inherit;
        Self::OptiScaler => "game-settings.opti-scaler": Inherit;
        Self::FrameGen => "game-settings.frame-gen": Inherit;
        Self::Upscaling => "game-settings.upscaling": Inherit;
        Self::ShadersHdr => "game-settings.shaders-hdr": Inherit;
        Self::Replay => "game-settings.replay": Inherit;
        Self::Mods => "game-settings.mods": Protected(Permission);
        Self::HexPatches => "game-settings.hex-patches": Protected(Confirmation);
        Self::Cheats => "game-settings.cheats": Inherit;
        Self::Textures => "game-settings.textures": Inherit;
        Self::CloudSaves => "game-settings.cloud-saves": Protected(Confirmation);
        Self::Artwork => "game-settings.artwork": Inherit;
        Self::Log => "game-settings.log": Protected(Account);
    }
}

impl GameSection {
    pub const ALL: [GameSection; 17] = [
        GameSection::Changed,
        GameSection::Wine,
        GameSection::Launch,
        GameSection::DisplayPerformance,
        GameSection::PerformanceHud,
        GameSection::OptiScaler,
        GameSection::FrameGen,
        GameSection::Upscaling,
        GameSection::ShadersHdr,
        GameSection::Replay,
        GameSection::Mods,
        GameSection::HexPatches,
        GameSection::Cheats,
        GameSection::Textures,
        GameSection::CloudSaves,
        GameSection::Artwork,
        GameSection::Log,
    ];

    /// Route id of the section.
    pub fn id(self) -> &'static str {
        match self {
            GameSection::Changed => "changed",
            GameSection::Wine => "wine",
            GameSection::Launch => "launch",
            GameSection::DisplayPerformance => "display-performance",
            GameSection::PerformanceHud => "hud",
            GameSection::OptiScaler => "optiscaler",
            GameSection::FrameGen => "frame-gen",
            GameSection::Upscaling => "upscalers",
            GameSection::ShadersHdr => "shaders",
            GameSection::Replay => "replay",
            GameSection::Mods => "mods",
            GameSection::HexPatches => "hex-patches",
            GameSection::Cheats => "cheats",
            GameSection::Textures => "textures",
            GameSection::CloudSaves => "saves",
            GameSection::Artwork => "art",
            GameSection::Log => "log",
        }
    }

    /// Parse a route id into `(section, optional_subtab)`. Unknown ids return `None`.
    pub fn parse_route(id: &str) -> Option<(Self, Option<&'static str>)> {
        Some(match id {
            "changed" | "overrides" => (GameSection::Changed, None),
            "wine" | "proton" | "compatibility" => (GameSection::Wine, Some("compatibility")),
            "prefix-backups" => (GameSection::Wine, Some("prefix-backups")),
            "components" | "tools" | "winetricks" | "prefix-tools" => {
                (GameSection::Wine, Some("tools"))
            }
            "launch" | "advanced" | "actions" => (GameSection::Launch, None),
            "display-performance" | "display" => (GameSection::DisplayPerformance, None),
            "gpu" | "graphics" | "display-gpu" => {
                (GameSection::DisplayPerformance, Some("display-gpu"))
            }
            "performance" | "other" | "frame-rate" => {
                (GameSection::DisplayPerformance, Some("frame-rate"))
            }
            "gamescope" => (GameSection::DisplayPerformance, Some("gamescope")),
            "hud" | "in-game-stats" | "fps-overlay" | "mangohud" => {
                (GameSection::PerformanceHud, None)
            }
            "optiscaler" | "upscaling" | "upscaling-frame-gen" | "anr" | "apex" => {
                (GameSection::OptiScaler, None)
            }
            "upscalers" => (GameSection::Upscaling, None),
            "frame-gen" | "frame-generation" | "frame-interpolation" | "mako" | "lsfg" | "afmf" => {
                (GameSection::FrameGen, None)
            }
            "shaders" | "shaders-hdr" | "reshade" | "renodx" | "hdr" | "post-processing"
            | "vkbasalt" => (GameSection::ShadersHdr, None),
            "replay" | "clips" => (GameSection::Replay, None),
            "mods" | "mod-store" | "profiles" => (GameSection::Mods, None),
            "hex-patches" | "hex" | "hex-editor" | "ultrawide" => (GameSection::HexPatches, None),
            "cheats" | "patches" | "enhancements" | "60fps" | "widescreen" => {
                (GameSection::Cheats, None)
            }
            "textures" | "texture-packs" | "hd-textures" => (GameSection::Textures, None),
            "saves" | "sync" | "cloud" => (GameSection::CloudSaves, None),
            "art" | "artwork" | "metadata" => (GameSection::Artwork, None),
            "log" | "logs" => (GameSection::Log, None),
            _ => return None,
        })
    }

    /// Parse a route id. Unknown ids open the first section that applies.
    pub fn from_id(id: &str) -> Option<Self> {
        Self::parse_route(id).map(|(section, _)| section)
    }

    pub fn label_key(self) -> &'static str {
        match self {
            GameSection::Changed => "settings.game.section.changed",
            GameSection::Wine => "settings.game.section.wine",
            GameSection::Launch => "settings.game.section.launch",
            GameSection::DisplayPerformance => {
                if cfg!(windows) {
                    "settings.game.section.display_gpu"
                } else {
                    "settings.game.section.display_perf"
                }
            }
            GameSection::PerformanceHud => "settings.page.performance_hud",
            GameSection::OptiScaler => "settings.group.optiscaler",
            GameSection::FrameGen => "settings.game.section.frame_gen",
            GameSection::Upscaling => "settings.field.gamescope_enable_upscaling.label",
            GameSection::ShadersHdr => "settings.game.section.shaders_hdr",
            GameSection::Replay => "settings.game.section.clips",
            GameSection::Mods => "settings.game.section.mods",
            GameSection::HexPatches => "settings.game.section.hex_patches",
            GameSection::Cheats => "settings.game.section.cheats",
            GameSection::Textures => "settings.game.section.textures",
            GameSection::CloudSaves => "settings.game.section.saves",
            GameSection::Artwork => "settings.game.section.artwork",
            GameSection::Log => "settings.game.section.log",
        }
    }

    /// Name of the section in the interface language.
    pub fn label(self) -> SharedString {
        t(self.label_key())
    }

    pub fn icon(self) -> IconName {
        match self {
            GameSection::Changed => IconName::RotateCcw,
            GameSection::Wine => IconName::Wine,
            GameSection::Launch => IconName::Rocket,
            GameSection::DisplayPerformance => IconName::Monitor,
            GameSection::PerformanceHud => IconName::Activity,
            GameSection::OptiScaler => IconName::Scaling,
            GameSection::FrameGen => IconName::FastForward,
            GameSection::Upscaling => IconName::Scaling,
            GameSection::ShadersHdr => IconName::Sparkles,
            GameSection::Replay => IconName::Video,
            GameSection::Mods => IconName::Puzzle,
            GameSection::HexPatches => IconName::FileBraces,
            GameSection::Cheats => IconName::Zap,
            GameSection::Textures => IconName::Layers,
            GameSection::CloudSaves => IconName::Cloud,
            GameSection::Artwork => IconName::Images,
            GameSection::Log => IconName::Stethoscope,
        }
    }
}

/// One matching game settings page or sub-tab surfaced in search results.
pub struct PageMatch {
    pub id: &'static str,
    pub section: GameSection,
    pub subtab: Option<&'static str>,
    pub highlight: Option<&'static str>,
    pub icon: IconName,
    pub label: SharedString,
}
