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
    /// Optional order of built-in filters, including disabled ones. Older
    /// profiles omit this field and retain the original execution order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub builtin_order: Vec<String>,
    /// Keysym toggling vkBasalt in-game (default `"Home"`).
    pub toggle_key: String,
    /// Enabled ReShade `.fx` shader stem names (e.g. `["Vibrance", "Curves"]`).
    pub effects: Vec<String>,
}

impl VkBasaltSettings {
    /// Sole ordering rule for the editor, its preview, and the generated
    /// configuration. Ignore unknown/duplicate names and append omitted filters.
    pub fn ordered_builtins(&self) -> [(&'static str, u8); 4] {
        let mut items = [
            ("smaa", self.smaa),
            ("fxaa", self.fxaa),
            ("cas", self.cas),
            ("dls", self.dls),
        ];
        items.sort_by_key(|(name, _)| {
            self.builtin_order
                .iter()
                .position(|n| n == name)
                .unwrap_or(usize::MAX)
        });
        items
    }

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
pub fn vkbasalt_scope_name(id: Option<&irori_core::GameId>) -> String {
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
            builtin_order: Vec::new(),
            toggle_key: "Home".into(),
            effects: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_profiles_keep_order_and_custom_orders_round_trip() {
        let mut settings: VkBasaltSettings =
            serde_json::from_str(r#"{"cas":65,"enabled":true}"#).unwrap();
        assert_eq!(
            settings.ordered_builtins(),
            [("smaa", 0), ("fxaa", 0), ("cas", 65), ("dls", 0)]
        );
        assert!(
            serde_json::to_value(&settings)
                .unwrap()
                .get("builtinOrder")
                .is_none()
        );
        settings.builtin_order = vec!["cas".into(), "bad".into(), "cas".into(), "fxaa".into()];
        let restored: VkBasaltSettings =
            serde_json::from_value(serde_json::to_value(&settings).unwrap()).unwrap();
        assert_eq!(
            restored.ordered_builtins(),
            [("cas", 65), ("fxaa", 0), ("smaa", 0), ("dls", 0)]
        );
    }
}
