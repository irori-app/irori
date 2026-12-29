//! The small labels naming where a game comes from: its store (its mark
//! where Irori has one, see [`StoreLogo`]), or for a ROM the emulator that
//! plays it, and a "+N" past the first few.

use gpui_kit::assets::IconName;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::{
    App, IntoElement, ParentElement as _, RenderOnce, SharedString, Styled as _, Window, rems,
};
use irori_core::Runner;

use super::StoreLogo;

/// Badges a cover shows before the rest become "+N".
pub const MAX_BADGES: usize = 3;

/// What one badge names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BadgeMark {
    Store(Runner),
    /// A third-party launcher's game, by the launcher's id (`battlenet`,
    /// `ea`, `ubisoft`, `rockstar`, `taptap`, `xbox`).
    Launcher(SharedString),
    /// A ROM's emulator (`engine`, its id, when one is known), or its system.
    Emulator {
        name: SharedString,
        engine: Option<SharedString>,
    },
}

/// The badges a cover shows and how many more there are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BadgeRow {
    pub shown: Vec<BadgeMark>,
    pub more: usize,
}

/// The first `max` of `marks` and the count of the rest.
pub fn badge_row(mut marks: Vec<BadgeMark>, max: usize) -> BadgeRow {
    if marks.len() <= max {
        return BadgeRow {
            shown: marks,
            more: 0,
        };
    }
    let more = marks.len() - max;
    marks.truncate(max);
    BadgeRow { shown: marks, more }
}

/// The name of a third-party launcher's games' badge, never translated.
fn launcher_label(id: &str) -> &'static str {
    match id {
        "battlenet" => "Battle.net",
        "ea" => "EA",
        "ubisoft" => "Ubisoft",
        "rockstar" => "Rockstar",
        "taptap" => "TapTap",
        "xbox" => "Xbox",
        _ => Runner::Launchers.short_name(),
    }
}

/// What a badge draws before (or instead of) its label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BadgeIcon {
    /// A brand's mark, which names the store on its own.
    Logo(StoreLogo),
    Joystick,
}

/// Visual scale of a [`StoreBadge`]. Compact keeps covers uncluttered; medium
/// and large match row titles and hero headers in Downloads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum BadgeSize {
    #[default]
    Compact,
    Medium,
    Large,
}

/// Small neutral label naming a game's store, a ROM's emulator, or how
/// many more stores there are.
#[derive(IntoElement)]
pub struct StoreBadge {
    label: Option<SharedString>,
    icon: Option<BadgeIcon>,
    size: BadgeSize,
}

impl StoreBadge {
    pub fn new(runner: &Runner) -> Self {
        match StoreLogo::of_runner(runner) {
            Some(logo) => Self::logo(logo),
            None => Self::text(runner.short_name()),
        }
    }

    fn text(label: impl Into<SharedString>) -> Self {
        Self {
            label: Some(label.into()),
            icon: None,
            size: BadgeSize::Compact,
        }
    }

    fn logo(logo: StoreLogo) -> Self {
        Self {
            label: None,
            icon: Some(BadgeIcon::Logo(logo)),
            size: BadgeSize::Compact,
        }
    }

    /// Medium badge (`16 px` store mark) for list rows.
    pub fn medium(mut self) -> Self {
        self.size = BadgeSize::Medium;
        self
    }

    /// Large badge (`20 px` store mark) for hero headers.
    pub fn large(mut self) -> Self {
        self.size = BadgeSize::Large;
        self
    }

    /// The badge of `mark`.
    pub fn mark(mark: BadgeMark) -> Self {
        match mark {
            BadgeMark::Store(runner) => Self::new(&runner),
            BadgeMark::Launcher(id) => match StoreLogo::of_launcher(&id) {
                Some(logo) => Self::logo(logo),
                None => Self::text(launcher_label(&id)),
            },
            // The emulator's name stays beside its mark: it also names the
            // core RetroArch plays the game with.
            BadgeMark::Emulator { name, engine } => Self {
                label: Some(name),
                icon: Some(match engine.as_deref().and_then(StoreLogo::of_engine) {
                    Some(logo) => BadgeIcon::Logo(logo),
                    None => BadgeIcon::Joystick,
                }),
                size: BadgeSize::Compact,
            },
        }
    }

    /// "+2": the stores the row leaves out.
    pub fn more(count: usize) -> Self {
        Self::text(format!("+{count}"))
    }
}

impl RenderOnce for StoreBadge {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let size_icon = |glyph: Icon| match self.size {
            BadgeSize::Compact => glyph.xsmall(),
            BadgeSize::Medium => glyph.small(),
            BadgeSize::Large => glyph.size(rems(1.25)),
        };
        let icon = self.icon.map(|icon| match icon {
            BadgeIcon::Logo(logo) => size_icon(logo.icon()),
            BadgeIcon::Joystick => size_icon(Icon::new(IconName::Joystick)),
        });
        match self.size {
            BadgeSize::Compact => Tag::secondary().xsmall().outline().font_medium().child(
                h_flex()
                    .gap_0p5()
                    // A mark alone keeps the height a line of text gives.
                    .min_h(rems(1.))
                    .children(icon)
                    .children(self.label),
            ),
            BadgeSize::Medium => Tag::secondary().small().outline().font_medium().child(
                h_flex()
                    .gap_1()
                    .px_1()
                    .min_h(rems(1.25))
                    .items_center()
                    .children(icon)
                    .children(self.label),
            ),
            BadgeSize::Large => Tag::secondary().outline().font_medium().child(
                h_flex()
                    .gap_1p5()
                    .px_1()
                    .py_0p5()
                    .min_h(rems(1.5))
                    .items_center()
                    .children(icon)
                    .children(self.label),
            ),
        }
    }
}

#[cfg(test)]
#[path = "store_badge_tests.rs"]
mod tests;
