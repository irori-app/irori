//! Shared contracts for fixed navigation rails. The native chrome owns the
//! available space and recovery affordances even with an extreme legacy pack.
use super::{Anchor, Kind, Node, Style, Template};

/// Limits in rem, applied only to the resolved value. Older documents may
/// legitimately contain a larger value, which stays intact until an edit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MetricRange {
    pub default: f32,
    pub min: f32,
    pub max: f32,
    pub step: f32,
}

impl MetricRange {
    const fn new(default: f32, min: f32, max: f32, step: f32) -> Self {
        Self {
            default,
            min,
            max,
            step,
        }
    }
    pub fn resolve(self, request: Option<f32>) -> f32 {
        request
            .filter(|v| v.is_finite())
            .unwrap_or(self.default)
            .clamp(self.min, self.max)
    }
    pub fn adjust(self, current: f32, increase: bool) -> f32 {
        // Include a possible final partial step (0.625 → 0.65 → 0.625).
        // Always move to the next tick, even for off-grid imported values.
        let tick = (self.resolve(Some(current)) - self.min) / self.step;
        let next = if increase {
            tick.floor() + 1.
        } else {
            tick.ceil() - 1.
        };
        self.resolve(Some(self.min + next * self.step))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spacing {
    pub owner: Kind,
    pub gap: f32,
    pub padding: f32,
}

impl Spacing {
    pub fn sample_height(self, kind: Kind, row: f32) -> f32 {
        let count = Self::sample_rows(kind);
        count as f32 * row + count.saturating_sub(1) as f32 * self.gap
    }
    pub fn sample_rows(kind: Kind) -> usize {
        match kind {
            Kind::Groups => 4,
            Kind::Links | Kind::Shortcuts => 3,
            _ => 0,
        }
    }
}

impl Node {
    pub fn first_of_kind(&self, kind: Kind) -> Option<&Self> {
        if self.kind == kind {
            Some(self)
        } else {
            self.children.iter().find_map(|c| c.first_of_kind(kind))
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rail {
    pub block: Kind,
    pub default: f32,
    pub min: f32,
    pub max: f32,
    pub gap: MetricRange,
    /// Without independent padding, the owner's inset overrides the row gap.
    pub padding: Option<MetricRange>,
    margin: f32,
}

/// Two document fields can either control separate dimensions (menu and
/// notification), or select one dimension by priority (desktop and drawer).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpacingSpec {
    pub block: Kind,
    pub gap: MetricRange,
    pub padding: Option<MetricRange>,
}

impl From<Rail> for SpacingSpec {
    fn from(rail: Rail) -> Self {
        Self {
            block: rail.block,
            gap: rail.gap,
            padding: rail.padding,
        }
    }
}

impl SpacingSpec {
    pub const NOTICE_PX: f32 = 380.;
    pub const ICON_REM: f32 = 3.;
    pub const NOTICE: Self = Self {
        block: Kind::Notice,
        gap: MetricRange::new(0.75, 0.25, 1.5, 0.125),
        padding: Some(MetricRange::new(1., 0.5, 1.5, 0.125)),
    };
    // Legacy drawer documents store the row radius in inset or root gap.
    // A missing radius lets the native overlay style take precedence.
    pub const DRAWER: Self = Self {
        block: Kind::Rows,
        gap: MetricRange::new(0.82, 0., 0.9, 0.0625),
        padding: None,
    };

    pub fn resolve(self, gap: Option<f32>, inset: Option<f32>) -> Spacing {
        match self.padding {
            Some(padding) => Spacing {
                owner: self.block,
                gap: self.gap.resolve(gap),
                padding: padding.resolve(inset),
            },
            None => Spacing {
                owner: self.block,
                gap: self.gap.resolve(inset.or(gap)),
                padding: 0.,
            },
        }
    }
}

impl Template {
    pub fn fixed_spacing(self) -> Option<SpacingSpec> {
        match self {
            Self::QuickAccess => Some(SpacingSpec::DRAWER),
            Self::Achievement => Some(SpacingSpec::NOTICE),
            _ => self.rail().map(Into::into),
        }
    }
}

impl Rail {
    pub const NAVIGATION: Self = Self {
        block: Kind::Links,
        default: 13.75,
        min: 11.,
        max: 20.,
        gap: MetricRange::new(0.25, 0., 0.65, 0.125),
        padding: None,
        margin: 0.,
    };
    pub const SETTINGS: Self = Self {
        block: Kind::Groups,
        default: 17.5,
        min: 15.,
        max: 23.,
        gap: MetricRange::new(0.125, 0., 0.75, 0.125),
        padding: None,
        margin: 0.,
    };
    pub const MENU: Self = Self {
        block: Kind::Links,
        default: 28.125,
        min: 24.,
        max: 36.,
        gap: MetricRange::new(0.375, 0., 1., 0.125),
        padding: Some(MetricRange::new(1.0625, 0.5, 1.5, 0.0625)),
        margin: 1.,
    };

    pub fn spacing(self, gap: Option<f32>, inset: Option<f32>) -> Spacing {
        SpacingSpec::from(self).resolve(gap, inset)
    }

    /// Settings keeps Preferences and System in fixed positions.
    pub fn order_groups<T>(self, groups: &mut [T], align: Option<Anchor>) {
        if self.block == Kind::Groups && align == Some(Anchor::End) && groups.len() >= 4 {
            groups.swap(1, 2);
        }
    }

    pub fn width(self, style: Style, available: f32) -> f32 {
        style
            .rail_width(available, self.default, self.min, self.max)
            .min((available - 2. * self.margin).max(0.))
    }

    /// A direct edit replaces legacy relative and min/max requests atomically.
    /// An absent width lets a base variant or local preference take over.
    pub fn edit(self, style: Style, value: Option<f32>) -> Style {
        Style {
            width_percent: None,
            min_width: None,
            max_width: value.map(|v| v.clamp(self.min, self.max)),
            ..style
        }
    }
}
/// Which width is owned by this block? Native lists keep their full viewport.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WidthControl {
    Fixed,
    Relative,
    Rail(Rail),
}

impl Template {
    pub fn width_control(self, kind: Kind) -> WidthControl {
        if self == Self::Game {
            WidthControl::Relative
        } else if let Some(rail) = self.rail()
            && rail.block == kind
        {
            WidthControl::Rail(rail)
        } else {
            WidthControl::Fixed
        }
    }

    pub const fn rail(self) -> Option<Rail> {
        match self {
            Self::Navigation => Some(Rail::NAVIGATION),
            Self::Settings => Some(Rail::SETTINGS),
            Self::Menu => Some(Rail::MENU),
            Self::Game
            | Self::Home
            | Self::Library
            | Self::QuickAccess
            | Self::Dashboard
            | Self::Launch
            | Self::Achievement => None,
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod spacing_tests;
