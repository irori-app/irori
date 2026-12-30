//! Navigation sizing and transitions for the desktop shell.
use super::*;
pub(super) fn navigation_layout(window: &Window, cx: &App) -> (bool, f32, bool) {
    use irori_ui::pack_theme::{scene, scenes::Kind};
    let requested = scene::desktop("desktop.navigation", cx);
    let motion = requested.is_some_and(|(s, p)| p.motion && s.motion.is_some());
    let links = requested.and_then(|(s, p)| s.native_style(p, Kind::Links, scene::facts(window)));
    let nav_gap = irori_ui::pack_theme::scenes::Rail::NAVIGATION
        .spacing(
            requested.and_then(|(s, p)| s.native_gap(p, scene::facts(window))),
            links.and_then(|s| s.inset),
        )
        .gap;
    let show_recent = requested.is_none_or(|(s, p)| {
        !p.layout
            || s.root.is_none()
            || s.native_style(p, Kind::Shortcuts, scene::facts(window))
                .is_some()
    });
    (motion, nav_gap, show_recent)
}

pub(super) fn nav_effect(
    row: AnyElement,
    cue: irori_ui::motion::RowCue,
    window: &Window,
    cx: &App,
) -> (AnyElement, bool) {
    use irori_ui::{
        motion::RowCue,
        pack_theme::{
            scene,
            scenes::{Kind, motion::Event},
        },
    };
    let (event, key) = match cue {
        RowCue::Enter => (Event::Page, "nav-page"),
        RowCue::Move => (Event::Move, "nav-move"),
        RowCue::Select => (Event::Select, "nav-select"),
    };
    let effect = scene::effect("desktop.navigation", Kind::Links, event, window, cx);
    (
        scene::animate(row, key, effect, cx.theme().primary, true),
        effect.is_some(),
    )
}
