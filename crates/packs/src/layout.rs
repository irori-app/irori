//! Optional desktop geometry. Legacy layout aliases and v2 keys share one
//! precedence rule. No seed, window or asset discovery required.
use crate::{DiagnosticSeverity, PackDiagnostic, PackManifest, manifest::DesktopPackConfig};
use anyhow::{Result, ensure};
use irori_core::settings::{Density, PackLayoutPrefs};

pub const FEATURES: &[&str] = &[
    "desktop.sidebar.style",
    "desktop.card.density",
    "desktop.card.radius",
    "desktop.card.hover_lift",
];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DesktopLayout {
    pub overlay: Option<crate::drawer::Overlay>,
    pub transitions: Option<crate::drawer::Transitions>,
    pub game_page: Option<crate::regions::Page>,
    pub typography: Option<f32>,
    pub surfaces: SurfaceHints,
    pub density: Option<Density>,
    pub sidebar_rem: Option<f32>,
    pub radius: Option<f32>,
    pub lift: Option<f32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SurfaceHints {
    pub panel: Option<[u8; 4]>,
    pub cover_edge: Option<[u8; 4]>,
    pub border: Option<f32>,
    pub opacity: Option<f32>,
    pub blur: Option<f32>,
    pub tint: Option<[u8; 4]>,
}

const SURFACES: [&str; 7] = [
    "desktop.geometry.typography_scale",
    "desktop.geometry.border_width",
    "desktop.glass.opacity",
    "desktop.glass.blur_px",
    "desktop.glass.tint",
    "desktop.surfaces.panel",
    "desktop.card.border",
];

fn values(d: &DesktopPackConfig) -> [Option<f32>; 4] {
    let geo = d.geometry.as_ref();
    let glass = d.glass.as_ref();
    [
        geo.and_then(|g| g.typography_scale)
            .or_else(|| d.layout.as_ref()?.typography_scale),
        geo.and_then(|g| g.border_width),
        glass.and_then(|g| g.opacity),
        glass.and_then(|g| g.blur_px),
    ]
}
fn rgba(value: &str) -> Option<[u8; 4]> {
    crate::parse_hex_rgba(value)
        .ok()
        .map(|(r, g, b, a)| [r, g, b, a])
}

fn surface_fields(d: &DesktopPackConfig) -> [Option<bool>; 7] {
    let [scale, border, opacity, blur] = values(d);
    [
        scale.map(|v| (0.8..=1.4).contains(&v)),
        border.map(|v| (0.5..=4.).contains(&v)),
        opacity.map(|v| (0.3..=1.).contains(&v)),
        blur.map(|v| (0.0..=48.).contains(&v)),
        d.glass
            .as_ref()
            .and_then(|g| g.tint.as_ref())
            .map(|v| rgba(v).is_some()),
        d.surfaces
            .as_ref()
            .and_then(|s| s.panel.as_deref())
            .map(|v| rgba(v).is_some()),
        d.card
            .as_ref()
            .and_then(|c| c.border.as_deref())
            .map(|v| rgba(v).is_some()),
    ]
}

pub(crate) fn style(d: &DesktopPackConfig) -> Option<&str> {
    d.sidebar
        .as_ref()
        .and_then(|s| s.style.as_deref())
        .or_else(|| d.layout.as_ref()?.sidebar_style.as_deref())
}

pub(crate) fn density(d: &DesktopPackConfig) -> Option<&str> {
    d.card
        .as_ref()
        .and_then(|c| c.density.as_deref())
        .or_else(|| d.layout.as_ref()?.card_density.as_deref())
}

impl DesktopLayout {
    pub fn from_config(d: &DesktopPackConfig) -> Self {
        let card = d.card.as_ref();
        let [scale, border, opacity, blur] = values(d);
        let panel = d
            .colors
            .get("panel.background")
            .map(String::as_str)
            .or_else(|| d.surfaces.as_ref()?.panel.as_deref())
            .and_then(rgba);
        let cover_edge = card.and_then(|c| c.border.as_deref()).and_then(rgba);
        let tint = d
            .glass
            .as_ref()
            .and_then(|g| g.tint.as_deref())
            .and_then(rgba);
        Self {
            overlay: crate::drawer::Overlay::read(d).ok().flatten(),
            transitions: crate::drawer::Transitions::read(d).ok().flatten(),
            game_page: crate::regions::Page::read(d).ok().flatten(),
            typography: scale.map(|v| v.clamp(0.8, 1.4)),
            surfaces: SurfaceHints {
                panel,
                cover_edge,
                border: border.map(|v| v.clamp(0.5, 4.)),
                opacity: opacity.map(|v| v.clamp(0.3, 1.)),
                blur: blur.map(|v| v.clamp(0., 48.)),
                tint,
            },
            density: match density(d) {
                Some("compact") => Some(Density::Compact),
                Some("comfortable") => Some(Density::Comfortable),
                Some("spacious") => Some(Density::Spacious),
                _ => None,
            },
            sidebar_rem: match style(d) {
                Some("compact") => Some(11.75),
                Some("standard" | "comfortable") => Some(13.75),
                Some("wide" | "spacious") => Some(16.0),
                _ => None,
            },
            radius: card.and_then(|c| c.radius).map(|x| x.clamp(0., 24.)),
            lift: card.and_then(|c| c.hover_lift).map(|x| x.clamp(0., 12.)),
        }
    }

    pub fn permitted(mut self, follow: PackLayoutPrefs) -> Self {
        if !follow.overlay_style {
            self.overlay = None;
        }
        if !follow.transitions {
            self.transitions = None;
        }
        if !follow.game_page {
            self.game_page = None;
        }
        if !follow.typography {
            self.typography = None;
        }
        if !follow.surfaces {
            self.surfaces = SurfaceHints::default();
        }
        if !follow.density {
            self.density = None;
        }
        if !follow.sidebar {
            self.sidebar_rem = None;
        }
        if !follow.radius {
            self.radius = None;
        }
        if !follow.lift {
            self.lift = None;
        }
        self
    }

    fn requested(self, d: &DesktopPackConfig) -> [bool; 4] {
        [
            self.sidebar_rem.is_some(),
            self.density.is_some(),
            self.radius.is_some() && self.radius == d.card.as_ref().and_then(|c| c.radius),
            self.lift.is_some() && self.lift == d.card.as_ref().and_then(|c| c.hover_lift),
        ]
    }
}

pub(crate) fn check_requirements(m: &PackManifest) -> Result<()> {
    let Some(raw) = m.extra.get("requires_features") else {
        return Ok(());
    };
    let Some(features) = raw.as_array() else {
        anyhow::bail!("requires_features must be a list of keys")
    };
    ensure!(features.len() <= 64, "too many required features");
    let supported = m
        .desktop
        .as_ref()
        .map(|d| DesktopLayout::from_config(d).requested(d))
        .unwrap_or_default();
    for (index, feature) in features.iter().enumerate() {
        let Some(key) = feature.as_str() else {
            anyhow::bail!("requires_features[{index}] must be a key")
        };
        let Some(valid) =
            FEATURES
                .iter()
                .position(|&s| s == key)
                .map(|i| supported[i])
                .or_else(|| match key {
                    "desktop.overlay" => Some(m.desktop.as_ref().is_some_and(|d| {
                        crate::drawer::Overlay::read(d).is_ok_and(|v| v.is_some())
                    })),
                    "desktop.transitions" => Some(m.desktop.as_ref().is_some_and(|d| {
                        crate::drawer::Transitions::read(d).is_ok_and(|v| v.is_some())
                    })),
                    "desktop.game_page" => {
                        Some(m.desktop.as_ref().is_some_and(|d| {
                            crate::regions::Page::read(d).is_ok_and(|v| v.is_some())
                        }))
                    }
                    "options" => Some(m.options.is_some()),
                    "desktop.font" => Some(
                        m.desktop
                            .as_ref()
                            .and_then(|d| d.font.as_ref())
                            .is_some_and(|f| !f.trim().is_empty()),
                    ),
                    "seed.highlight" | "bigpicture.seed.highlight" => {
                        let seed = if key == "seed.highlight" {
                            m.seed.as_ref()
                        } else {
                            m.bigpicture.as_ref().and_then(|bp| bp.seed.as_ref())
                        };
                        Some(
                            seed.and_then(|s| s.highlight.as_deref())
                                .is_some_and(|color| crate::parse_hex_rgb(color).is_ok()),
                        )
                    }
                    "bigpicture.seed" => {
                        Some(m.bigpicture.as_ref().is_some_and(|bp| bp.seed.is_some()))
                    }
                    "bigpicture.font" => Some(
                        m.bigpicture
                            .as_ref()
                            .and_then(|d| d.font.as_ref())
                            .is_some_and(|f| !f.trim().is_empty()),
                    ),
                    _ => None,
                })
                .or_else(|| crate::scenes::requirement(m, key))
                .or_else(|| crate::home::requirement(m, key))
                .or_else(|| crate::wallpaper::requirement(m, key))
                .or_else(|| {
                    SURFACES.iter().position(|&f| f == key).map(|i| {
                        m.desktop
                            .as_ref()
                            .is_some_and(|d| surface_fields(d)[i] == Some(true))
                    })
                })
        else {
            anyhow::bail!(
                "requires_features[{index}]: {key} is unsupported. Use a compatible Irori release or remove the requirement if optional"
            )
        };
        ensure!(
            valid,
            "requires_features[{index}]: supply a supported value for {key}"
        );
    }
    Ok(())
}

pub(crate) fn diagnose(m: &PackManifest, out: &mut Vec<PackDiagnostic>) {
    crate::scenes::diagnose(m, out);
    let Some(d) = &m.desktop else { return };
    crate::drawer::diagnose(d, out);
    crate::regions::diagnose(d, out);
    for (key, ok) in SURFACES.into_iter().zip(surface_fields(d)) {
        if ok == Some(false) {
            out.push(PackDiagnostic {
                severity: DiagnosticSeverity::Warning,
                code: "desktop.surface".into(),
                field_path: key.into(),
                message: format!("{key}: use a value in the documented range or a valid hex tint"),
                contrast: None,
                fix: None,
            });
        }
    }
    let resolved = DesktopLayout::from_config(d);
    let card = d.card.as_ref();
    let invalid = [
        (
            style(d).is_some() && resolved.sidebar_rem.is_none(),
            "use compact, standard or wide",
        ),
        (
            density(d).is_some() && resolved.density.is_none(),
            "use compact, comfortable or spacious",
        ),
        (
            card.and_then(|c| c.radius) != resolved.radius,
            "clamped to 0..24 px",
        ),
        (
            card.and_then(|c| c.hover_lift) != resolved.lift,
            "clamped to 0..12 px",
        ),
    ];
    for (key, (warn, reason)) in FEATURES.iter().zip(invalid) {
        if warn {
            out.push(PackDiagnostic {
                severity: DiagnosticSeverity::Warning,
                code: "desktop.layout".into(),
                field_path: (*key).into(),
                message: format!("{key}: {reason}"),
                contrast: None,
                fix: None,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn requiring_focus_color_checks_the_requested_seed() {
        let mut pack: PackManifest = serde_json::from_value(serde_json::json!({
            "manifest_version":2, "name":"Glow", "targets":["bigpicture"],
            "id":"demo.glow","version":"1.0.0",
            "seed":{"background":"#171419","surface":"#302432","foreground":"#fffaff",
                "accent":"#ffa155","highlight":"#51eeb5"},
            "requires_features":["seed.highlight"]
        }))
        .unwrap();
        check_requirements(&pack).unwrap();
        pack.extra.insert(
            "requires_features".into(),
            serde_json::json!(["bigpicture.seed.highlight"]),
        );
        assert!(check_requirements(&pack).is_err());
        let mut independent = crate::BigPicturePackConfig {
            seed: pack.seed.take(),
            ..Default::default()
        };
        pack.bigpicture = Some(independent.clone());
        check_requirements(&pack).unwrap();
        independent.seed.as_mut().unwrap().highlight = None;
        pack.bigpicture = Some(independent);
        assert!(check_requirements(&pack).is_err());
    }

    #[test]
    fn required_features_and_optional_unknowns_have_distinct_outcomes() {
        let mut m: PackManifest=serde_json::from_str(r#"{
            "manifest_version":2, "name":"Demo", "targets":["desktop"],"id":"demo.name","version":"1.0.0",
            "desktop":{"card":{"density":"compact","radius":28,"future_style":{"tone":7}},"layout":{"card_density":"spacious","sidebar_style":"wide"}},
            "requires_features":["desktop.card.density"],"future_key":true
        }"#).unwrap();
        check_requirements(&m).unwrap();
        let layout = DesktopLayout::from_config(m.desktop.as_ref().unwrap());
        assert_eq!(layout.density, Some(Density::Compact));
        assert_eq!(layout.radius, Some(24.));
        assert_eq!(layout.sidebar_rem, Some(16.));
        assert_eq!(
            layout.permitted(Default::default()),
            DesktopLayout::default()
        );
        let mut out = vec![];
        diagnose(&m, &mut out);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].field_path, "desktop.card.radius");
        let mut editable = m.clone();
        editable
            .desktop
            .as_mut()
            .unwrap()
            .card
            .as_mut()
            .unwrap()
            .radius = Some(8.);
        let saved = serde_json::to_value(editable).unwrap();
        assert_eq!(saved["desktop"]["card"]["future_style"]["tone"], 7);
        assert_eq!(saved["future_key"], true);
        for value in [
            serde_json::json!(["desktop.card.radius"]),
            serde_json::json!(["unknown"]),
            serde_json::json!(["desktop.card.hover_lift"]),
            serde_json::json!(42),
        ] {
            m.extra.insert("requires_features".into(), value);
            assert!(
                m.validate_for_profile(crate::ValidationProfile::HubStrict)
                    .unwrap_err()
                    .to_string()
                    .contains("requires_features")
            );
        }
    }
}

#[cfg(test)]
mod surface_tests {
    use super::*;

    #[test]
    fn card_and_panel_colors_can_be_required_or_reported_by_path() {
        for (section, field) in [("card", "border"), ("surfaces", "panel")] {
            let path = format!("desktop.{section}.{field}");
            for color in ["bad-value", "#402020", "#aabbcc88"] {
                let mut pack: PackManifest = serde_json::from_value(serde_json::json!({
                    "manifest_version":2,"id":"community.paper","version":"1.0.0","name":"Paper",
                    "targets":["desktop"],"desktop":{(section):{(field):color}},"requires_features":[path]
                })).unwrap();
                assert_eq!(check_requirements(&pack).is_ok(), color.starts_with('#'));
                pack.extra.remove("requires_features");
                let mut notices = Vec::new();
                diagnose(&pack, &mut notices);
                assert_eq!(
                    notices.iter().any(|d| d.field_path == path),
                    !color.starts_with('#')
                );
            }
        }
    }
}
