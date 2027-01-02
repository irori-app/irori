//! Presentation and capture are independent. A game override is a full snapshot.
//! Disabling the native panel never changes a user's MangoHud or RTSS profile.
use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PanelStyle {
    #[default]
    Off,
    Fps,
    Graph,
    Compact,
    Full,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PanelCorner {
    #[default]
    TopLeft,
    TopRight,
    BottomRight,
    BottomLeft,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PanelColor {
    #[default]
    Theme,
    White,
    Green,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct NativeHud {
    pub style: PanelStyle,
    pub corner: PanelCorner,
    pub color: PanelColor,
    pub opacity: u8,
    pub compatibility: bool,
    pub notices: bool,
}
impl Default for NativeHud {
    fn default() -> Self {
        Self {
            style: PanelStyle::Off,
            corner: PanelCorner::TopLeft,
            color: PanelColor::Theme,
            opacity: 80,
            compatibility: false,
            notices: true,
        }
    }
}

impl super::OverlayPrefs {
    pub fn panel_for(&self, key: &str) -> NativeHud {
        self.game_panels.get(key).copied().unwrap_or(self.panel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retired_capture_flags_are_ignored_in_both_hud_scopes() -> serde_json::Result<()> {
        let saved = serde_json::json!({
            "panel": {"style": "graph", "opacity": 60, "legacyCapture": true},
            "gamePanels": {"game": {"style": "full", "compatibility": true, "legacyCapture": false}}
        });
        let prefs: super::super::OverlayPrefs = serde_json::from_value(saved)?;
        assert_eq!(prefs.panel_for("other").style, PanelStyle::Graph);
        assert_eq!(prefs.panel.opacity, 60);
        assert_eq!(prefs.panel_for("game").style, PanelStyle::Full);
        assert!(prefs.panel_for("game").compatibility);
        let updated = serde_json::to_value(&prefs)?;
        assert!(updated["panel"].get("legacyCapture").is_none());
        assert!(updated["gamePanels"]["game"].get("legacyCapture").is_none());
        assert_eq!(prefs, serde_json::from_value(updated)?);
        Ok(())
    }

    #[test]
    fn old_preferences_keep_external_huds_and_overrides_can_be_removed() -> serde_json::Result<()> {
        let mut prefs: super::super::OverlayPrefs = serde_json::from_str(r#"{"enabled":true}"#)?;
        assert_eq!(prefs.panel_for("a").style, PanelStyle::Off);
        prefs.panel.style = PanelStyle::Graph;
        prefs.game_panels.insert(
            "a".into(),
            NativeHud {
                compatibility: true,
                ..Default::default()
            },
        );
        let mut restored: super::super::OverlayPrefs =
            serde_json::from_value(serde_json::to_value(prefs)?)?;
        assert!(restored.panel_for("a").compatibility);
        assert_eq!(restored.panel_for("b").style, PanelStyle::Graph);
        restored.game_panels.remove("a");
        assert_eq!(restored.panel_for("a"), restored.panel);
        Ok(())
    }
}
