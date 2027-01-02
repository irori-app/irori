//! Author-controlled defaults. The host owns labels, bounds and fallbacks.
//! Only a control present in this pack can consume the profile's override.
use super::*;
use irori_settings_schema::settings::{CoverCaption, Density, ListRowSize, SceneChoice};

/// The native page keeps ownership of input, intrinsic heights and alerts.
/// Resolve both roles from a single borrowed profile for each render.
pub struct Dashboard {
    pub rows_first: bool,
    /// None leaves the host's native breakpoint intact.
    pub split: Option<bool>,
    pub gap: f32,
    pub rows: Option<motion::Playback>,
    pub summary: Option<motion::Playback>,
}

impl Dashboard {
    pub const MIN_SPLIT: u16 = 84;
    pub fn resolve(
        active: Option<(&Prepared, &SceneChoice)>,
        facts: Facts,
        safety: motion::Safety,
        rows_first: bool,
        gap: f32,
    ) -> Self {
        let mut result = Self {
            rows_first,
            split: None,
            gap,
            rows: None,
            summary: None,
        };
        let Some((scene, choice)) = active else {
            return result;
        };
        if let Some(plan) = scene.layout(choice, facts) {
            if let Some(first) = plan
                .nodes
                .iter()
                .find(|n| matches!(n.kind, Kind::Rows | Kind::Information))
            {
                result.rows_first = first.kind == Kind::Rows;
            }
            result.split = Some(plan.nodes.first().is_some_and(|root| {
                root.kind == Kind::Row
                    && !root.stacked
                    && facts.usable_rem >= f32::from(Self::MIN_SPLIT)
            }));
            result.gap = plan
                .nodes
                .first()
                .and_then(|n| n.style.gap)
                .unwrap_or(gap)
                .clamp(0., 3.);
        }
        let entry = |kind| scene.playback(choice, Some(kind), motion::Event::Page, facts, safety);
        result.rows = entry(Kind::Rows);
        result.summary = entry(Kind::Information);
        result
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Options {
    /// Opt in to the bounded native Home wheel, including a flat variant.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub carousel_depth: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cover_right: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filter_label: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub caption: Option<CoverCaption>,
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "row_size")]
    pub row_size: Option<ListRowSize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub density: Option<Density>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub intensity: Option<u8>,
}
// Local settings tolerate unknown future row sizes. Pack manifests instead
// have to match the offline schema exactly.
fn row_size<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<ListRowSize>, D::Error> {
    match String::deserialize(d)?.as_str() {
        "compact" => Ok(Some(ListRowSize::Compact)),
        "medium" => Ok(Some(ListRowSize::Medium)),
        "large" => Ok(Some(ListRowSize::Large)),
        _ => Err(serde::de::Error::custom("invalid library row size")),
    }
}

impl Options {
    pub const FILTER_LABEL_MIN_REM: f32 = 86.;
    /// Never displace the search, account and layout controls in a narrow toolbar.
    pub fn filter_text(self, available: f32) -> bool {
        self.filter_label == Some(true) && available >= Self::FILTER_LABEL_MIN_REM
    }

    pub fn check(self, template: Template) -> Result<()> {
        ensure!(
            self.carousel_depth
                .is_none_or(|n| template == Template::Home && n <= 100),
            "carousel depth requires Home and 0 to 100 percent"
        );
        ensure!(
            template == Template::Library
                || (self.details.is_none()
                    && self.filter_label.is_none()
                    && self.caption.is_none()
                    && self.row_size.is_none()),
            "display controls need a library"
        );
        ensure!(
            self.cover_right.is_none() || template == Template::Game,
            "only the game page has a cover side"
        );
        ensure!(
            self.density.is_none()
                || matches!(
                    template,
                    Template::Game | Template::Home | Template::Library
                ),
            "density needs a game, home or library"
        );
        ensure!(
            self.intensity.is_none_or(|n| n <= 100),
            "choose an intensity between 0 and 100"
        );
        Ok(())
    }
    /// The root gap imposed by an exposed density. Keep it visible to the
    /// editor even when the underlying per-block spacing is temporarily masked.
    pub fn density_gap(self) -> Option<f32> {
        self.density.map(|density| match density {
            Density::Compact => 0.25,
            Density::Comfortable => 0.75,
            Density::Spacious => 1.25,
        })
    }

    pub fn resolve(self, profile: &SceneChoice) -> Self {
        Self {
            carousel_depth: self.carousel_depth,
            cover_right: self.cover_right.map(|v| profile.cover_right.unwrap_or(v)),
            details: self.details.map(|v| profile.details.unwrap_or(v)),
            filter_label: self.filter_label.map(|v| profile.filter_label.unwrap_or(v)),
            caption: self.caption.map(|v| profile.caption.unwrap_or(v)),
            row_size: self.row_size.map(|v| profile.row_size.unwrap_or(v)),
            density: self.density.map(|v| profile.density.unwrap_or(v)),
            intensity: self
                .intensity
                .map(|v| profile.intensity.unwrap_or(v).min(100)),
        }
    }
}

impl Prepared {
    pub fn shared_duration(&self, choice: &SceneChoice, safety: motion::Safety) -> Option<u16> {
        if !choice.layout
            || !choice.motion
            || safety.immediate()
            || self.options.resolve(choice).intensity == Some(0)
        {
            return None;
        }
        self.motion.as_ref()?.shared_duration()
    }

    pub fn layout<'a>(
        &'a self,
        choice: &SceneChoice,
        mut facts: Facts,
    ) -> Option<geometry::Plan<'a>> {
        if !choice.layout {
            return None;
        }
        let viewport = geometry::Viewport::content(facts.usable_rem, 1.);
        facts.usable_rem = viewport.usable_rem();
        let choices = self.choices(choice)?;
        geometry::resolve(self, viewport, facts, &choices, geometry::intrinsic)
    }
    pub fn choices(&self, choice: &SceneChoice) -> Option<geometry::Choices> {
        let root = self.root.as_ref()?;
        let options = self.options.resolve(choice);
        let mut choices = geometry::Choices {
            selected: choice.variant.clone(),
            display: Some(options),
            ..Default::default()
        };
        if let Some(right) = options.cover_right
            && let Some(branch) = root.cover_branch()
        {
            choices
                .overrides
                .entry(branch.id.clone())
                .or_default()
                .order = Some(if right { 127 } else { -128 });
        }
        if let Some(gap) = options.density_gap() {
            choices.overrides.entry(root.id.clone()).or_default().gap = Some(gap);
        }
        Some(choices)
    }

    pub fn playback(
        &self,
        choice: &SceneChoice,
        kind: Option<Kind>,
        event: motion::Event,
        facts: Facts,
        safety: motion::Safety,
    ) -> Option<motion::Playback> {
        if !choice.motion
            || safety.immediate()
            || (choice.layout
                && kind == Some(Kind::Information)
                && self.options.resolve(choice).details == Some(false))
        {
            return None;
        }
        let motion = self.motion.as_ref()?;
        let fallback = motion.rule("surface", event);
        let rule = if let (Some(root), Some(kind)) = (&self.root, kind) {
            let mut rule = fallback;
            // A host renders the default role when layout is disabled. In that
            // case hiding a block in an unused layout must not hide the role.
            if let Some(found) = root.project(kind, facts, choice, Some((motion, event)), fallback)
            {
                rule = found.1;
            } else if choice.layout {
                return None;
            }
            rule?
        } else {
            fallback?
        };
        let intensity = self.options.resolve(choice).intensity.unwrap_or(100);
        if rule.stagger_ms > 0
            && choice.layout
            && let Some(kind) = kind
        {
            let plan = self.layout(choice, facts)?;
            let item = plan.nodes.iter().find(|n| n.kind == kind)?;
            return plan.playback(item, self, facts, Some(event), intensity, safety);
        }
        rule.start(facts, 0, safety)?.at_intensity(intensity)
    }

    pub fn native_style(&self, choice: &SceneChoice, kind: Kind, facts: Facts) -> Option<Style> {
        if !choice.layout
            || (kind == Kind::Information && self.options.resolve(choice).details == Some(false))
        {
            return None;
        }
        self.root
            .as_ref()?
            .project(kind, facts, choice, None, None)
            .map(|v| v.0)
    }
}

impl Node {
    /// On the expanded tree, move the whole branch at the nearest horizontal
    /// split. A one-child wrapper cannot change the side of its contents.
    pub fn cover_branch(&self) -> Option<&Self> {
        fn find<'a>(node: &'a Node, branch: Option<&'a Node>) -> Option<&'a Node> {
            if node.kind == Kind::Cover {
                return branch;
            }
            let split = matches!(node.kind, Kind::Row | Kind::Grid) && node.children.len() > 1;
            node.children
                .iter()
                .find_map(|child| find(child, if split { Some(child) } else { branch }))
        }
        find(self, None)
    }

    fn project<'a>(
        &self,
        kind: Kind,
        facts: Facts,
        choice: &SceneChoice,
        event: Option<(&'a motion::Motion, motion::Event)>,
        inherited: Option<&'a motion::Rule>,
    ) -> Option<(Style, Option<&'a motion::Rule>)> {
        let style = if choice.layout {
            self.responsive(facts, choice.variant.as_deref())?.0
        } else {
            self.style
        };
        let rule = event.and_then(|(m, e)| m.rule(&self.id, e)).or(inherited);
        if self.kind == kind {
            return Some((style, rule));
        }
        self.children
            .iter()
            .find_map(|c| c.project(kind, facts, choice, event, rule))
    }
}

/// Density and gaps share the same responsive and per-profile resolution
/// path on both kinds of virtual library. No list is materialized here.
impl Prepared {
    pub fn native_gap(&self, choice: &SceneChoice, facts: Facts) -> Option<f32> {
        if !choice.layout {
            return None;
        }
        let style = self
            .root
            .as_ref()?
            .responsive(facts, choice.variant.as_deref())?
            .0;
        self.options.resolve(choice).density_gap().or(style.gap)
    }
}

impl Style {
    /// Constrain an interactive rail after evaluating relative units. A
    /// maximum by itself requests that width for compatibility with v1 rails.
    pub fn rail_width(self, available: f32, default: f32, min: f32, max: f32) -> f32 {
        let width = self
            .width_percent
            .map(|v| f32::from(v) * 0.01 * available)
            .or(self.max_width)
            .unwrap_or(default);
        width
            .max(self.min_width.unwrap_or(min))
            .min(self.max_width.unwrap_or(max))
            .clamp(min, max)
    }
}

/// Per-game visual roles. The title, live status, actions and focus ring
/// remain native even when the optional metadata or badges are absent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LibraryDetails {
    pub information: bool,
    pub badges: bool,
}

impl Default for LibraryDetails {
    fn default() -> Self {
        Self {
            information: true,
            badges: true,
        }
    }
}

impl Prepared {
    pub fn library_details(&self, choice: &SceneChoice, facts: Facts) -> LibraryDetails {
        if !choice.layout || self.root.is_none() || self.template != Template::Library {
            return LibraryDetails::default();
        }
        LibraryDetails {
            information: self
                .native_style(choice, Kind::Information, facts)
                .is_some(),
            badges: self.native_style(choice, Kind::Badges, facts).is_some(),
        }
    }
}
