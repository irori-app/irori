//! Optional desktop composition. Coordinates are percentages of the usable
//! library area. Toolbar and recovery controls stay outside the canvas.
use super::*;
use std::collections::BTreeMap;

choices!(Rail, Native, Top, Bottom, Floating, Compact);
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Presentation {
    #[default]
    Native,
    #[serde(rename = "console")]
    ConsoleGrid,
    Cinema,
    Minimal,
    Arcade,
    Dashboard,
}

impl Presentation {
    pub const ALL: [Self; 6] = [
        Self::Native,
        Self::ConsoleGrid,
        Self::Cinema,
        Self::Minimal,
        Self::Arcade,
        Self::Dashboard,
    ];

    pub fn games_first(self) -> bool {
        self == Self::ConsoleGrid
    }
}

impl Desk {
    pub fn presentation(&self) -> Presentation {
        self.stage
            .as_deref()
            .map(|s| s.presentation)
            .unwrap_or_default()
    }
}
choices!(
    Material, Native, Solid, Glass, Frost, Acrylic, Raised, Gradient, Metal, Pixel, Custom
);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PaneFinish {
    pub material: Material,
    pub opacity: u8,
    pub corners: [u8; 4],
    pub inset: u8,
    pub depth: u8,
    pub angle: u16,
    pub border: bool,
    pub accent: bool,
    pub inner: bool,
}
impl Default for PaneFinish {
    fn default() -> Self {
        Self {
            material: Material::Native,
            opacity: 85,
            corners: [4; 4],
            inset: 1,
            depth: 2,
            angle: 135,
            border: true,
            accent: false,
            inner: false,
        }
    }
}
impl PaneFinish {
    fn valid(self) -> bool {
        self.opacity <= 100
            && self.corners.iter().all(|v| *v <= 12)
            && self.inset <= 8
            && self.depth <= 8
            && self.angle < 360
    }
}
choices!(TransitionCurve, Linear, EaseOut, Smooth, Spring);
choices!(TransitionAxis, Auto, Fade, Left, Right, Up, Down, Zoom);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Transition {
    pub duration: u16,
    pub delay: u16,
    pub intensity: u8,
    pub curve: TransitionCurve,
    pub axis: TransitionAxis,
    pub repeat: u8,
}
impl Default for Transition {
    fn default() -> Self {
        Self {
            duration: 300,
            delay: 0,
            intensity: 100,
            curve: TransitionCurve::Linear,
            axis: TransitionAxis::Auto,
            repeat: 1,
        }
    }
}
impl Transition {
    pub(super) fn valid(self) -> bool {
        (100..=1200).contains(&self.duration)
            && self.delay <= 500
            && self.intensity <= 150
            && (1..=3).contains(&self.repeat)
    }
    pub fn progress(self, t: f32) -> f32 {
        let t = t.clamp(0., 1.);
        if t >= 1. {
            return 1.;
        }
        let x = (t * f32::from(self.repeat)).fract();
        match self.curve {
            TransitionCurve::Linear => x,
            TransitionCurve::EaseOut => 1. - (1. - x).powi(3),
            TransitionCurve::Smooth => x * x * (3. - 2. * x),
            TransitionCurve::Spring => 1. - (1. - x).powi(3) * (x * 10.).cos(),
        }
    }
}
choices!(Entrance, Native, Cascade, Panorama, Curtain);
choices!(Mask, Native, Round, Arch, Cut);
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pane {
    Collection,
    Banner,
    Top,
    Left,
    Right,
    Bottom,
}
impl Pane {
    pub fn zone(self) -> Option<Zone> {
        Some(match self {
            Self::Collection => return None,
            Self::Banner => Zone::Banner,
            Self::Top => Zone::Top,
            Self::Left => Zone::Left,
            Self::Right => Zone::Right,
            Self::Bottom => Zone::Bottom,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Stage {
    #[serde(skip_serializing_if = "is_default")]
    pub transitions: BTreeMap<Pane, Transition>,
    #[serde(skip_serializing_if = "is_default")]
    pub finishes: BTreeMap<Pane, PaneFinish>,
    #[serde(skip_serializing_if = "is_default")]
    pub layers: Vec<Pane>,
    #[serde(skip_serializing_if = "is_default")]
    pub overlap: bool,
    pub panes: BTreeMap<Pane, [u8; 4]>,
    #[serde(skip_serializing_if = "is_default")]
    pub presentation: Presentation,
    pub rail: Rail,
    pub entrance: Entrance,
    pub mask: Mask,
    pub shadow: bool,
    pub gradient: bool,
    pub follow_orbit: bool,
    pub links: BTreeMap<String, String>,
    pub timing: BTreeMap<Pane, u16>,
}
impl Stage {
    pub fn ordered(&self) -> Vec<Pane> {
        let mut keys = self.panes.keys().copied().collect::<Vec<_>>();
        keys.sort_by_key(|k| self.layers.iter().position(|x| x == k).map_or(0, |i| i + 1));
        keys
    }
    pub(super) fn valid(&self) -> bool {
        if self.transitions.values().any(|t| !t.valid()) {
            return false;
        }
        if self.finishes.values().any(|f| !f.valid()) {
            return false;
        }
        if self.layers.len() > 6
            || self
                .layers
                .iter()
                .enumerate()
                .any(|(i, k)| self.layers[..i].contains(k))
        {
            return false;
        }
        if self.links.len() > LIMIT
            || self.links.iter().any(|(to, from)| {
                !identifier(to) || !identifier(from) || self.links.contains_key(from)
            })
            || self.timing.values().any(|v| *v > 350)
        {
            return false;
        }
        if self.panes.is_empty() {
            return true;
        }
        if !self.panes.contains_key(&Pane::Collection) {
            return false;
        }
        for (key, &[x, y, w, h]) in &self.panes {
            let min = if *key == Pane::Collection { 40 } else { 15 };
            if w < min || h < min || x.saturating_add(w) > 100 || y.saturating_add(h) > 100 {
                return false;
            }
            if self.overlap {
                continue;
            }
            for (_, &[a, b, c, d]) in self.panes.range(..key) {
                if x < a + c && y < b + d && a < x + w && b < y + h {
                    return false;
                }
            }
        }
        true
    }
    /// Hide a custom layout at small sizes or when edits add an unmapped zone.
    pub fn fits(&self, panel: &Panel, width: f32, height: f32) -> bool {
        !self.panes.is_empty()
            && self.panes.iter().all(|(key, [_, _, w, h])| {
                let (min_w, min_h) = if *key == Pane::Collection {
                    (28., 15.)
                } else {
                    (11., 5.)
                };
                width * f32::from(*w) >= min_w * 100. && height * f32::from(*h) >= min_h * 100.
            })
            && panel
                .tiles
                .iter()
                .filter(|t| t.mount().is_empty())
                .all(|tile| {
                    let zone = tile.layout.zone;
                    matches!(zone, Zone::Sidebar | Zone::Game | Zone::Home)
                        || self.panes.keys().any(|k| k.zone() == Some(zone))
                })
    }
}

impl Panel {
    /// A linked tile keeps its placement, finish and fallback contents. No
    /// recursion, command dispatch or mutation of the author's document.
    pub fn expand_links(&mut self) {
        let Some(stage) = self.desk.stage.as_deref() else {
            return;
        };
        for (to, from) in &stage.links {
            let Some(source) = self
                .tiles
                .iter()
                .find(|t| &t.id == from && t.mount().is_empty())
            else {
                continue;
            };
            let parts = source.parts.clone();
            if let Some(dest) = self
                .tiles
                .iter_mut()
                .find(|t| &t.id == to && t.mount().is_empty())
            {
                dest.parts = parts;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn presentation_is_optional_and_closed() {
        let legacy: Stage = serde_json::from_str(r#"{"rail":"top"}"#).unwrap();
        assert_eq!(legacy.presentation, Presentation::Native);
        assert!(
            !serde_json::to_string(&legacy)
                .unwrap()
                .contains("presentation")
        );
        for presentation in Presentation::ALL {
            let stage = Stage {
                presentation,
                rail: Rail::Compact,
                ..Default::default()
            };
            let raw = serde_json::to_string(&stage).unwrap();
            assert_eq!(serde_json::from_str::<Stage>(&raw).unwrap(), stage);
        }
        assert!(serde_json::from_str::<Stage>(r#"{"presentation":"unsupported"}"#).is_err());
    }

    #[test]
    fn bounded_non_overlapping_regions_and_responsive_fallback() {
        let mut p = Stage::default();
        p.panes.insert(Pane::Collection, [25, 0, 75, 100]);
        p.panes.insert(Pane::Left, [0, 0, 25, 100]);
        assert!(p.valid());
        assert!(p.fits(&Panel::default(), 64., 32.));
        assert!(!p.fits(&Panel::default(), 30., 18.));
        for rect in [
            [0, 0, 26, 90],
            [255, 1, 99, 88],
            [0, 0, 0, 0],
            [0, 0, 16, 255],
        ] {
            p.panes.insert(Pane::Left, rect);
            assert!(!p.valid());
        }
    }
    #[test]
    fn old_documents_omit_stage_and_links_never_recurse() {
        let mut p = Panel::default();
        assert!(!serde_json::to_string(&p).unwrap().contains("stage"));
        for (id, source) in [("a", Source::Clock), ("b", Source::News)] {
            let mut tile = Tile::new(source);
            tile.id = id.into();
            p.tiles.push(tile);
        }
        let stage = p.desk.stage.get_or_insert_with(Default::default);
        stage.links.insert("b".into(), "a".into());
        let raw = serde_json::to_string(&p).unwrap();
        let mut applied: Panel = serde_json::from_str(&raw).unwrap();
        applied.expand_links();
        assert_eq!(applied.tiles[1].parts, p.tiles[0].parts);
        assert_ne!(p.tiles[1].parts, p.tiles[0].parts);
        p.desk
            .stage
            .as_mut()
            .unwrap()
            .links
            .insert("a".into(), "b".into());
        assert!(serde_json::from_str::<Panel>(&serde_json::to_string(&p).unwrap()).is_err());
    }
}
