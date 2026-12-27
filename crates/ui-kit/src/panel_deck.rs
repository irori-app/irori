//! Stable-identity crossfading deck for embedded side panels.
//!
//! Assigns each mounted view a monotonic slot ID (`panel-slot:{seq}:{key}`) and
//! renders both the entering and leaving layers through [`panel_crossfade_layer`]
//! so GPUI never remounts descendants when a transition starts or settles.

use std::time::Duration;

use gpui_kit::{AnyElement, AnyView, SharedString};

use crate::motion::panel_crossfade_layer;

/// Wait before releasing the leaving view after the spring crossfade settles.
pub const PANEL_LEAVE_SETTLE: Duration = Duration::from_millis(180);

#[derive(Clone)]
struct PanelSlot<K> {
    key: K,
    id_suffix: SharedString,
    view: AnyView,
    seq: usize,
    animate_in: bool,
}

impl<K> PanelSlot<K> {
    fn slot_id(&self) -> SharedString {
        SharedString::from(format!("panel-slot:{}:{}", self.seq, self.id_suffix))
    }
}

/// Pure GPUI state machine tracking the active, leaving, and kept panel views.
pub struct PanelDeck<K, S> {
    kept: Vec<(K, S, AnyView)>,
    shown: Option<PanelSlot<(K, S)>>,
    leaving: Option<(PanelSlot<(K, S)>, usize)>,
    shown_count: usize,
}

impl<K, S> Default for PanelDeck<K, S> {
    fn default() -> Self {
        Self {
            kept: Vec::new(),
            shown: None,
            leaving: None,
            shown_count: 0,
        }
    }
}

impl<K: Eq + Clone, S: Copy + Eq> PanelDeck<K, S> {
    /// Active key, if any.
    pub fn shown_key(&self) -> Option<&K> {
        self.shown.as_ref().map(|slot| &slot.key.0)
    }

    /// Whether `(key, shape)` is already shown.
    pub fn is_showing(&self, key: &K, shape: S) -> bool {
        self.shown
            .as_ref()
            .is_some_and(|slot| slot.key.0 == *key && slot.key.1 == shape)
    }

    /// Take a previously kept view for `(key, shape)`, if present.
    pub fn take_kept(&mut self, key: &K, shape: S) -> Option<AnyView> {
        self.kept
            .iter()
            .position(|(k, s, _)| k == key && *s == shape)
            .map(|ix| self.kept.remove(ix).2)
    }

    /// Clear only the active slot.
    pub fn clear_shown(&mut self) {
        self.shown = None;
    }

    /// Activate `view` for `(key, shape)`, keeping at most `kept_limit` views of
    /// `shape`, and return a transition token when a leaving view must be
    /// cleared after [`PANEL_LEAVE_SETTLE`].
    pub fn activate(
        &mut self,
        key: K,
        shape: S,
        id_suffix: SharedString,
        view: AnyView,
        kept_limit: usize,
        reduce_motion: bool,
    ) -> Option<usize> {
        self.kept.retain(|(_, s, _)| *s == shape);
        self.kept.push((key.clone(), shape, view.clone()));
        while self.kept.len() > kept_limit {
            self.kept.remove(0);
        }
        let crossfade = self
            .shown
            .as_ref()
            .is_some_and(|prev| prev.key.1 == shape && prev.key.0 != key)
            && !reduce_motion;
        self.shown_count += 1;
        let next = PanelSlot {
            key: (key, shape),
            id_suffix,
            view,
            seq: self.shown_count,
            animate_in: crossfade,
        };
        let previous = self.shown.replace(next);
        self.leaving = if crossfade {
            previous.map(|slot| (slot, self.shown_count))
        } else {
            None
        };
        self.leaving.as_ref().map(|(_, token)| *token)
    }

    /// Clear `leaving` if it still matches `token`.
    pub fn finish_leave(&mut self, token: usize) -> bool {
        if self.leaving.as_ref().is_some_and(|(_, n)| *n == token) {
            self.leaving = None;
            return true;
        }
        false
    }

    /// Render `(leaving, entering)` spring-animated layers with stable slot IDs.
    pub fn render_layers(&self, opaque_entering: bool) -> Option<(Option<AnyElement>, AnyElement)> {
        let shown = self.shown.clone()?;
        let leaving = self.leaving.as_ref().map(|(slot, _)| {
            panel_crossfade_layer(
                slot.slot_id(),
                slot.view.clone(),
                if opaque_entering { 1.0 } else { 0.0 },
                1.0,
            )
        });
        let entering = panel_crossfade_layer(
            shown.slot_id(),
            shown.view,
            1.0,
            if shown.animate_in { 0.0 } else { 1.0 },
        );
        Some((leaving, entering))
    }

    /// Clear active, leaving, and all kept views matching `shape`.
    pub fn clear_shape(&mut self, shape: S) {
        self.shown = None;
        self.leaving = None;
        self.kept.retain(|(_, s, _)| *s != shape);
    }

    /// Clear every active, leaving, and kept view.
    pub fn clear_all(&mut self) {
        self.kept.clear();
        self.shown = None;
        self.leaving = None;
    }

    /// Current `(shown, leaving)` slot IDs for regression tests.
    pub fn slot_ids(&self) -> (Option<SharedString>, Option<SharedString>) {
        (
            self.shown.as_ref().map(PanelSlot::slot_id),
            self.leaving.as_ref().map(|(s, _)| s.slot_id()),
        )
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{AppContext as _, Empty, TestAppContext};

    use super::*;

    #[gpui_kit::test]
    fn panel_deck_preserves_slot_ids_across_enter_leave_and_settle(cx: &mut TestAppContext) {
        let view_a: AnyView = cx.update(|cx| cx.new(|_| Empty).into());
        let view_b: AnyView = cx.update(|cx| cx.new(|_| Empty).into());

        let mut deck: PanelDeck<&'static str, u8> = PanelDeck::default();
        assert_eq!(deck.activate("a", 1, "a".into(), view_a, 1, false), None);
        let (slot_a, leaving_initial) = deck.slot_ids();
        assert_eq!(slot_a.as_deref(), Some("panel-slot:1:a"));
        assert!(leaving_initial.is_none());

        let token = deck
            .activate("b", 1, "b".into(), view_b.clone(), 1, false)
            .expect("switching games starts a crossfade");
        let (slot_b, leaving_a) = deck.slot_ids();
        assert_eq!(slot_b.as_deref(), Some("panel-slot:2:b"));
        assert_eq!(
            leaving_a, slot_a,
            "leaving slot must retain its exact original ElementId"
        );

        assert!(!deck.finish_leave(token + 1));
        assert!(deck.finish_leave(token));
        let (slot_b_settled, leaving_after) = deck.slot_ids();
        assert_eq!(slot_b_settled, slot_b);
        assert!(leaving_after.is_none());

        // Under reduce_motion, switching games produces no leaving view.
        let view_c: AnyView = cx.update(|cx| cx.new(|_| Empty).into());
        assert_eq!(deck.activate("c", 1, "c".into(), view_c, 1, true), None);
        assert!(deck.slot_ids().1.is_none());
    }
}
