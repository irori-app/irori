//! Pure headless index of which per-game settings sections and sub-tabs
//! currently contain overrides relative to the user's `GameDefaults`.

use std::collections::HashSet;

use gpui_kit::SharedString;
use irori_settings_schema::GameHudMode;
use irori_settings_schema::settings::{
    FrameGenLayer, GameSettings, GameSettingsOverrides, OptiscalerDefaults,
};
use irori_ui::i18n::{t, t_args};

use crate::value::effective_overrides;
use crate::{self as registry, FieldSection};

use crate::game_sections::GameSection;

/// Summary row describing one panel-managed override on `Game Settings -> Changed`.
pub struct PanelOverrideInfo {
    pub label: SharedString,
    pub summary: SharedString,
    pub target: Option<GameSection>,
}

fn on_off(on: bool) -> SharedString {
    t(if on {
        "settings.common.on"
    } else {
        "settings.framegen.method.none"
    })
}

fn or_default(s: &str) -> SharedString {
    if s.trim().is_empty() {
        t("settings.preview.default")
    } else {
        s.to_string().into()
    }
}

fn panel_info(
    label: SharedString,
    summary: SharedString,
    target: Option<GameSection>,
) -> PanelOverrideInfo {
    PanelOverrideInfo {
        label,
        summary,
        target,
    }
}

/// Concise summary of customized `OptiscalerDefaults` fields.
fn optiscaler_summary(o: &OptiscalerDefaults) -> SharedString {
    let mut parts: Vec<String> = Vec::new();
    match o.low_latency_output.trim().to_ascii_lowercase().as_str() {
        "antilagvk" | "anti_lag_vk" | "5" => parts.push("Anti-Lag Vk".into()),
        "antilag2" | "anti_lag_2" | "3" => parts.push("Anti-Lag 2".into()),
        "latencyflex" | "lfx" | "2" => parts.push("LatencyFlex".into()),
        "xell" | "4" => parts.push("XeLL".into()),
        _ if o.force_latency_flex => parts.push("LatencyFlex".into()),
        _ => {}
    }
    if o.force_reflex == 1 {
        parts.push(format!("Reflex: {}", t("settings.gamescope.off")));
    } else if o.force_reflex == 2 {
        parts.push(format!("Reflex: {}", t("settings.common.on")));
    }
    match o.fsr4_gpu_mode {
        1 => parts.push("FSR 4 FP8".into()),
        2 | 3 => parts.push("FSR 4 INT8".into()),
        4 => parts.push("FSR 4 Lite".into()),
        _ if o.force_fsr4_i8 => parts.push("FSR 4 INT8".into()),
        _ => {}
    }
    if o.force_mlfg_rdna3 {
        parts.push("MLFG RDNA 3".into());
    }
    if parts.is_empty() {
        t("settings.game.changed.custom_panel")
    } else {
        parts.join(", ").into()
    }
}

/// Describe one panel-managed override key for `Game Settings -> Changed`.
pub fn describe_panel_override(
    key: &str,
    settings: &GameSettings,
    defaults: Option<&GameSettings>,
) -> PanelOverrideInfo {
    let mut out = match key {
        "iroriLsfg" => {
            let lsfg = &settings.lsfg;
            let summary: SharedString = match lsfg.active_layer() {
                Some(FrameGenLayer::Mako) if lsfg.adaptive_mode => format!(
                    "MAKO · {} ({} FPS)",
                    t("settings.framegen.mako.mode_adaptive"),
                    lsfg.target_fps
                )
                .into(),
                Some(FrameGenLayer::Mako) => {
                    format!("MAKO · {}×", lsfg.multiplier.clamp(2, 5)).into()
                }
                Some(FrameGenLayer::LsfgVk) => {
                    format!("LSFG-VK · {}×", lsfg.multiplier.clamp(2, 20)).into()
                }
                None => t("settings.framegen.method.none"),
            };
            panel_info(
                t("settings.framegen.title"),
                summary,
                Some(GameSection::FrameGen),
            )
        }
        "iroriAfmf" => {
            let a = &settings.afmf;
            let summary: SharedString = if !a.enabled {
                t("settings.framegen.method.none")
            } else {
                let mut parts: Vec<String> = Vec::new();
                match a.performance_mode.trim().to_ascii_lowercase().as_str() {
                    "quality" => parts.push(t("settings.framegen.afmf.mode_quality").to_string()),
                    "performance" => {
                        parts.push(t("settings.framegen.afmf.mode_performance").to_string())
                    }
                    _ => {}
                }
                if a.gamescope_compat {
                    parts.push("Gamescope".into());
                }
                if parts.is_empty() {
                    t("settings.common.on")
                } else {
                    parts.join(", ").into()
                }
            };
            panel_info(
                SharedString::new_static("AFMF (afmf-linux)"),
                summary,
                Some(GameSection::FrameGen),
            )
        }
        "iroriSmoothMotion" => panel_info(
            SharedString::new_static("NVIDIA Smooth Motion"),
            on_off(settings.smooth_motion),
            Some(GameSection::FrameGen),
        ),
        "iroriSmoothMotionGraphicsQueue" => panel_info(
            t("settings.framegen.smooth_motion.graphics_queue"),
            on_off(settings.smooth_motion_graphics_queue),
            Some(GameSection::FrameGen),
        ),
        "iroriVkBasalt" => {
            let v = &settings.vkbasalt;
            let summary: SharedString = if !v.enabled {
                t("settings.framegen.method.none")
            } else {
                let mut parts: Vec<String> = [
                    ("CAS", v.cas),
                    ("FXAA", v.fxaa),
                    ("SMAA", v.smaa),
                    ("DLS", v.dls),
                ]
                .into_iter()
                .filter(|(_, pct)| *pct > 0)
                .map(|(name, pct)| format!("{name} {pct}%"))
                .collect();
                if !v.effects.is_empty() {
                    let k = if v.effects.len() == 1 {
                        "settings.game.changed.vkbasalt_fx_one"
                    } else {
                        "settings.game.changed.vkbasalt_fx_other"
                    };
                    parts.push(t_args(k, &[("count", &v.effects.len().to_string())]).to_string());
                }
                if parts.is_empty() {
                    t("settings.common.on")
                } else {
                    parts.join(", ").into()
                }
            };
            panel_info(
                SharedString::new_static("vkBasalt"),
                summary,
                Some(GameSection::ShadersHdr),
            )
        }
        "showFps" if cfg!(target_os = "linux") => panel_info(
            t("settings.field.show_fps.label"),
            on_off(settings.show_fps),
            Some(GameSection::PerformanceHud),
        ),
        "iroriGameHud" => panel_info(
            t("settings.page.performance_hud"),
            match settings.game_hud.mode {
                GameHudMode::InheritGlobal => t("settings.hud.mode.inherit_global"),
                GameHudMode::Disabled => t("settings.hud.mode.disabled"),
                GameHudMode::Custom => t("settings.hud.mode.custom"),
                GameHudMode::MangoHudUserConfig => t("settings.hud.mode.user_config"),
            },
            Some(GameSection::PerformanceHud),
        ),
        "iroriOptiscaler" => panel_info(
            SharedString::new_static("OptiScaler"),
            optiscaler_summary(&settings.optiscaler),
            Some(GameSection::OptiScaler),
        ),
        "iroriReplay" => panel_info(
            t("settings.game.section.clips"),
            on_off(settings.replay.enabled),
            Some(GameSection::Replay),
        ),
        "iroriEngine" => panel_info(
            t("settings.game.changed.emulator"),
            or_default(&settings.engine),
            None,
        ),
        "iroriEngineVersion" => panel_info(
            t("settings.game.changed.emulator_version"),
            or_default(&settings.engine_version),
            None,
        ),
        "iroriEngineOptions" => panel_info(
            t("settings.game.changed.emulator_options"),
            match settings.engine_options.len() {
                0 => t("settings.preview.default"),
                1 => t("settings.game.overridden_one"),
                n => t_args(
                    "settings.game.overridden_other",
                    &[("count", &n.to_string())],
                ),
            },
            None,
        ),
        "iroriEngineOwnSettings" => panel_info(
            t("settings.game.changed.emulator_own_settings"),
            on_off(settings.engine_own_settings),
            None,
        ),
        "iroriExoUseNativeScript" => panel_info(
            t("settings.game.changed.exo_native_script"),
            on_off(settings.exo_use_native_script),
            None,
        ),
        other => {
            let label = registry::FIELDS
                .iter()
                .find(|f| f.override_key() == other || f.path == other)
                .map(|f| f.label_text())
                .unwrap_or_else(|| SharedString::from(other.to_string()));
            panel_info(label, t("settings.game.changed.custom_panel"), None)
        }
    };
    if let Some(defaults) = defaults
        && (out.summary == t("settings.framegen.method.none")
            || out.summary == t("settings.hud.mode.disabled"))
    {
        let def = describe_panel_override(key, defaults, None).summary;
        if def != out.summary {
            let hint = t_args(
                "settings.game.changed.default_val",
                &[("value", def.as_ref())],
            );
            out.summary = format!("{} · {hint}", out.summary).into();
        }
    }
    out
}

/// Cached summary of which `GameSettingsView` sections and sub-tabs currently
/// contain at least one effective per-game override.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct GameChangedIndex {
    sections: HashSet<GameSection>,
    subtabs: HashSet<(GameSection, &'static str)>,
    total_count: usize,
}

pub fn preference_count<'a>(keys: impl Iterator<Item = &'a str>) -> usize {
    let mut seen = false;
    keys.filter(|k| {
        !matches!(*k, "enableDXVKFpsLimit" | "DXVKFpsCap") || !std::mem::replace(&mut seen, true)
    })
    .count()
}

impl GameChangedIndex {
    /// Compute changed sections, sub-tabs, and total override count from
    /// `defaults` and `overrides`.
    ///
    /// Uses `effective_overrides` so `total_count()` always matches
    /// `SettingsForm::overridden_count()` and `Changed · N`. On-disk state
    /// panels (`ReShade`, `Mods`, `HexPatches`, `Artwork` files) do not write
    /// override keys and stay excluded.
    pub fn compute(defaults: &GameSettings, overrides: &GameSettingsOverrides) -> Self {
        let keys = effective_overrides(defaults, overrides);
        Self::from_override_keys(&keys)
    }

    pub fn from_override_keys(keys: &[String]) -> Self {
        let mut index = Self {
            sections: HashSet::new(),
            subtabs: HashSet::new(),
            total_count: preference_count(keys.iter().map(String::as_str)),
        };
        for key in keys {
            if let Some((section, subtab)) = section_and_subtab_for_key(key) {
                index.sections.insert(section);
                if let Some(tab) = subtab {
                    index.subtabs.insert((section, tab));
                }
            }
        }
        index
    }

    pub fn has_section(&self, section: GameSection) -> bool {
        self.sections.contains(&section)
    }

    pub fn has_subtab(&self, section: GameSection, tab: &str) -> bool {
        self.subtabs.contains(&(section, tab))
    }

    pub fn total_count(&self) -> usize {
        self.total_count
    }
}

fn section_and_subtab_for_key(key: &str) -> Option<(GameSection, Option<&'static str>)> {
    match key {
        "iroriGameHud" | "showFps" => Some((GameSection::PerformanceHud, None)),
        "iroriLsfg" | "iroriAfmf" | "iroriSmoothMotion" | "iroriSmoothMotionGraphicsQueue" => {
            Some((GameSection::FrameGen, None))
        }
        "iroriOptiscaler" => Some((GameSection::OptiScaler, None)),
        "iroriVkBasalt" => Some((GameSection::ShadersHdr, None)),
        "iroriReplay" => Some((GameSection::Replay, None)),
        "iroriLaunchPrograms" => Some((GameSection::Launch, None)),
        "gamescope" => Some((GameSection::DisplayPerformance, Some("gamescope"))),
        other => {
            let spec = registry::FIELDS
                .iter()
                .find(|f| f.override_key() == other || f.path == other)?;
            Some(home_for_spec(spec))
        }
    }
}

pub fn home_for_spec(spec: &registry::FieldSpec) -> (GameSection, Option<&'static str>) {
    match spec.section {
        FieldSection::Wine => (GameSection::Wine, Some("compatibility")),
        FieldSection::Launch => (GameSection::Launch, None),
        FieldSection::Gpu if crate::layout::game_subtab_of(spec) == Some("upscalers") => {
            (GameSection::Upscaling, None)
        }
        FieldSection::Gpu => (GameSection::DisplayPerformance, Some("display-gpu")),
        FieldSection::Performance => match crate::layout::game_subtab_of(spec) {
            Some("gamescope") => (GameSection::DisplayPerformance, Some("gamescope")),
            Some("hud") => (GameSection::PerformanceHud, None),
            Some("optiscaler") => (GameSection::OptiScaler, None),
            Some("replay") => (GameSection::Replay, None),
            _ if matches!(spec.path, "enableDXVKFpsLimit" | "DXVKFpsCap") => {
                (GameSection::PerformanceHud, None)
            }
            _ => (GameSection::DisplayPerformance, Some("display-gpu")),
        },
        FieldSection::CloudSaves => (GameSection::CloudSaves, None),
        FieldSection::Artwork => (GameSection::Artwork, None),
        _ => (GameSection::Launch, None),
    }
}

#[cfg(test)]
mod tests;
