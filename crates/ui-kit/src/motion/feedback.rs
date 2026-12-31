//! Observe the native control without adding a tab stop or changing its hit box.
//! Mounted only by rails with an enabled motion document.
use gpui_kit::{
    AnyElement, App, FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _,
    RenderOnce, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
};
use std::cell::Cell;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RowCue {
    Enter,
    Move,
    Select,
}

#[derive(Clone, Copy, Debug, Default)]
struct State {
    initialized: bool,
    selected: bool,
    inside: bool,
    cue: Option<RowCue>,
}

impl State {
    // Keep the same animation element across redraws. Only transitions start a
    // new cue. A suppressed selection can never fall through to hover motion.
    fn update(&mut self, selected: bool, inside: bool) -> Option<RowCue> {
        self.cue = if !self.initialized {
            selected.then_some(RowCue::Enter)
        } else if self.selected != selected {
            selected.then_some(RowCue::Select)
        } else if self.inside != inside {
            inside.then_some(RowCue::Move)
        } else {
            self.cue
        };
        self.initialized = true;
        self.selected = selected;
        self.inside = inside;
        self.cue
    }
}

struct Marker {
    focus: FocusHandle,
    hovered: Cell<bool>,
    state: Cell<State>,
}

#[derive(IntoElement)]
pub struct RowFeedback {
    pub id: SharedString,
    pub selected: bool,
    pub content: AnyElement,
    /// The host reports whether a rule actually played. Clear a skipped cue
    /// so resuming motion or changing a theme cannot replay it.
    pub paint: fn(AnyElement, RowCue, &Window, &App) -> (AnyElement, bool),
}

impl RenderOnce for RowFeedback {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let marker = window.use_keyed_state(self.id.clone(), cx, |_, cx| Marker {
            focus: cx.focus_handle(),
            hovered: Cell::default(),
            state: Cell::default(),
        });
        let activity = marker.read(cx);
        let inside = activity.hovered.get() || activity.focus.contains_focused(window, cx);
        let mut state = activity.state.get();
        let cue = state.update(self.selected, inside);
        let row = if let Some(cue) = cue {
            let (content, playing) = (self.paint)(self.content, cue, window, cx);
            if !playing {
                state.cue = None;
            }
            content
        } else {
            self.content
        };
        activity.state.set(state);
        div()
            .id(self.id)
            .min_w_0()
            .w_full()
            .flex_shrink_0()
            .track_focus(&activity.focus)
            .on_hover(move |over, window, cx| {
                if marker.read(cx).hovered.replace(*over) != *over {
                    window.refresh();
                }
            })
            .child(row)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mounting_focus_and_selection_have_distinct_edges() {
        let mut state = State::default();
        assert_eq!(state.update(true, false), Some(RowCue::Enter));
        assert_eq!(state.update(false, false), None);
        assert_eq!(state.update(false, true), Some(RowCue::Move));
        assert_eq!(state.update(true, true), Some(RowCue::Select));
        assert_eq!(state.update(true, true), Some(RowCue::Select));
        assert_eq!(state.update(false, true), None);
        assert_eq!(state.update(false, false), None);
        assert_eq!(state.update(true, true), Some(RowCue::Select));
        assert_eq!(state.update(true, false), None);
        assert_eq!(state.update(true, true), Some(RowCue::Move));
    }
}
