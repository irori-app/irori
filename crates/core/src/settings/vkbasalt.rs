//! Per-game and global vkBasalt post-processing configuration (`iroriVkBasalt`).

use serde::{Deserialize, Serialize};

/// Linux Vulkan post-processing layer settings (`iroriVkBasalt`).
///
/// Built-in sliders (`cas`, `fxaa`, `smaa`, `dls`) are stored as integer
/// percentages (`0..=100`) where `0` disables that built-in effect and
/// `1..=100` maps to `0.01..=1.00` in `vkBasalt.conf`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct VkBasaltSettings {
    pub enabled: bool,
    /// Contrast Adaptive Sharpening strength (`0` = off, `1..=100` -> `0.01..=1.00`).
    pub cas: u8,
    /// Fast Approximate Anti-Aliasing quality subpix (`0` = off, `1..=100`).
    pub fxaa: u8,
    /// Subpixel Morphological Anti-Aliasing (`0` = off, `1..=100`).
    pub smaa: u8,
    /// Denoised Luma Sharpening (`0` = off, `1..=100`).
    pub dls: u8,
    /// Keysym toggling vkBasalt in-game (default `"Home"`).
    pub toggle_key: String,
    /// Enabled ReShade `.fx` shader stem names (e.g. `["Vibrance", "Curves"]`).
    pub effects: Vec<String>,
}

impl VkBasaltSettings {
    /// Whether vkBasalt has at least one built-in or ReShade `.fx` effect active.
    pub fn has_any_effect(&self) -> bool {
        self.cas > 0
            || self.fxaa > 0
            || self.smaa > 0
            || self.dls > 0
            || self.effects.iter().any(|e| !e.trim().is_empty())
    }

    /// Whether vkBasalt should be injected on Linux launches.
    pub fn is_active(&self) -> bool {
        self.enabled && self.has_any_effect()
    }
}

/// Canonical vkBasalt config scope name for a game (`<runner>_<app>`) or global.
pub fn vkbasalt_scope_name(id: Option<&crate::GameId>) -> String {
    match id {
        Some(id) => format!("{}_{}", id.runner.id(), id.app_name),
        None => "global".to_string(),
    }
}

impl Default for VkBasaltSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            cas: 0,
            fxaa: 0,
            smaa: 0,
            dls: 0,
            toggle_key: "Home".into(),
            effects: Vec::new(),
        }
    }
}
