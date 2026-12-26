//! Event-driven controller hint state shared across desktop views.

use gpui_kit::{App, AppContext as _, Entity, Global};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HintFamily {
    #[default]
    Xbox,
    PlayStation,
    Nintendo,
}

impl HintFamily {
    /// Button labels as `[confirm, back, x, y, lb, rb]`.
    pub const fn glyphs(self) -> [&'static str; 6] {
        match self {
            Self::Xbox => ["A", "B", "X", "Y", "LB", "RB"],
            Self::PlayStation => ["✕", "○", "□", "△", "L1", "R1"],
            Self::Nintendo => ["B", "A", "Y", "X", "L", "R"],
        }
    }

    /// Short right-stick glyph for desktop scroll hints.
    pub const fn right_stick_glyph(self) -> &'static str {
        match self {
            Self::Xbox => "RS",
            Self::PlayStation | Self::Nintendo => "R",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ControllerHintState {
    pub active: bool,
    pub family: HintFamily,
}

struct HintGlobal(Entity<ControllerHintState>);
impl Global for HintGlobal {}

pub fn install(cx: &mut App) {
    if !cx.has_global::<HintGlobal>() {
        let state = cx.new(|_| ControllerHintState::default());
        cx.set_global(HintGlobal(state));
    }
}

pub fn model(cx: &App) -> Option<Entity<ControllerHintState>> {
    cx.try_global::<HintGlobal>().map(|g| g.0.clone())
}

pub fn current(cx: &App) -> ControllerHintState {
    model(cx).map(|m| *m.read(cx)).unwrap_or_default()
}

pub fn set_active(family: HintFamily, cx: &mut App) {
    let Some(e) = model(cx) else { return };
    let next = ControllerHintState {
        active: true,
        family,
    };
    e.update(cx, |s, cx| {
        if *s != next {
            *s = next;
            cx.notify();
        }
    });
}

pub fn clear(cx: &mut App) {
    let Some(e) = model(cx) else { return };
    e.update(cx, |s, cx| {
        if s.active {
            s.active = false;
            cx.notify();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::HintFamily::{Nintendo, PlayStation, Xbox};

    #[test]
    fn glyph_families_return_expected_labels() {
        assert_eq!(Xbox.glyphs(), ["A", "B", "X", "Y", "LB", "RB"]);
        assert_eq!(PlayStation.glyphs(), ["✕", "○", "□", "△", "L1", "R1"]);
        assert_eq!(Nintendo.glyphs(), ["B", "A", "Y", "X", "L", "R"]);
        assert_eq!(Xbox.right_stick_glyph(), "RS");
        assert_eq!(PlayStation.right_stick_glyph(), "R");
        assert_eq!(Nintendo.right_stick_glyph(), "R");
    }
}
