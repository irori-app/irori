//! Native `irori-ui-kit` renderer for validated declarative extension UI slots
//! (`docs/EXTENSIONS.md` Section 3.3).
//!
//! Extensions never touch GPUI directly: validated `irori_extensions::UiSlotNode`
//! trees map onto [`ExtSlotWidget`] and render using Irori's native `Pill`,
//! `SectionCard`, `CapsuleBtn`, and `cx.theme()` primitives.

use std::rc::Rc;

use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, ElementId, IntoElement as _, ParentElement as _, SharedString, Styled as _,
    Window, div, px,
};

use super::action_button::{CapsuleBtnVariant, cap_btn_xs};
use super::layout::{heading_xs, muted_xs, row_between};
use super::pill::{Pill, PillTone};
use super::section_card::SectionCard;

/// Callback invoked when a user clicks an interactive declarative `Button` or `Link`.
pub type ExtSlotActionFn = Rc<dyn Fn(String, &mut Window, &mut App)>;

/// Pure UI-kit representation of a validated declarative slot widget.
#[derive(Clone, Debug, PartialEq)]
pub enum ExtSlotWidget {
    Badge {
        label: SharedString,
        tone: PillTone,
    },
    Heading {
        text: SharedString,
    },
    Text {
        text: SharedString,
        muted: bool,
    },
    Metric {
        label: SharedString,
        value: SharedString,
    },
    Progress {
        label: Option<SharedString>,
        value: f32,
    },
    Button {
        label: SharedString,
        action_id: String,
    },
    Link {
        label: SharedString,
        href: String,
    },
    Card {
        title: Option<SharedString>,
        children: Vec<ExtSlotWidget>,
    },
    Row {
        children: Vec<ExtSlotWidget>,
    },
    Column {
        children: Vec<ExtSlotWidget>,
    },
}

/// Resolve a declarative tone string (`accent`, `info`, `success`, `warning`,
/// `danger`) onto Irori's [`PillTone`].
pub fn slot_pill_tone(tone: Option<&str>) -> PillTone {
    match tone.unwrap_or_default() {
        "primary" | "accent" => PillTone::Primary,
        "info" => PillTone::Info,
        "success" => PillTone::Success,
        "warning" => PillTone::Warning,
        "danger" => PillTone::Danger,
        _ => PillTone::Neutral,
    }
}

/// Normalize a progress ratio into `[0.0, 1.0]`, clamping non-finite values to `0.0`.
pub fn normalized_progress(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Render a validated declarative [`ExtSlotWidget`] tree into native GPUI elements.
pub fn render_ext_slot_widget(
    ext_id: &str,
    widget: &ExtSlotWidget,
    on_action: Option<ExtSlotActionFn>,
    cx: &App,
) -> AnyElement {
    let mut next_id = 0usize;
    render_node(ext_id, widget, &mut next_id, &on_action, cx)
}

fn next_node_id(counter: &mut usize) -> usize {
    let id = *counter;
    *counter = counter.wrapping_add(1);
    id
}

fn render_node(
    ext_id: &str,
    widget: &ExtSlotWidget,
    counter: &mut usize,
    on_action: &Option<ExtSlotActionFn>,
    cx: &App,
) -> AnyElement {
    let index = next_node_id(counter);
    let theme = cx.theme();
    match widget {
        ExtSlotWidget::Badge { label, tone } => {
            Pill::tonal(label.clone(), *tone).into_any_element()
        }
        ExtSlotWidget::Heading { text } => heading_xs(text.clone(), cx).into_any_element(),
        ExtSlotWidget::Text { text, muted } => {
            if *muted {
                muted_xs(text.clone(), cx).into_any_element()
            } else {
                div()
                    .text_sm()
                    .text_color(theme.foreground)
                    .child(text.clone())
                    .into_any_element()
            }
        }
        ExtSlotWidget::Metric { label, value } => row_between()
            .child(muted_xs(label.clone(), cx))
            .child(
                div()
                    .text_sm()
                    .text_color(theme.foreground)
                    .child(value.clone()),
            )
            .into_any_element(),
        ExtSlotWidget::Progress { label, value } => {
            let pct = normalized_progress(*value);
            let mut col = v_flex().w_full().gap(px(4.));
            if let Some(l) = label {
                col = col.child(muted_xs(l.clone(), cx));
            }
            let track = div()
                .w_full()
                .h(px(6.))
                .rounded_full()
                .bg(theme.muted)
                .overflow_hidden()
                .child(
                    div()
                        .h_full()
                        .w(gpui_kit::relative(pct))
                        .rounded_full()
                        .bg(theme.primary),
                );
            col.child(track).into_any_element()
        }
        ExtSlotWidget::Button { label, action_id } => {
            let id = ElementId::Name(format!("ext-slot-{ext_id}-btn-{index}").into());
            let cb = on_action.clone();
            let action_id = action_id.clone();
            cap_btn_xs(
                id,
                CapsuleBtnVariant::Outline,
                None,
                label.clone(),
                move |_, window, cx| {
                    if let Some(cb) = &cb {
                        cb(action_id.clone(), window, cx);
                    }
                },
            )
            .into_any_element()
        }
        ExtSlotWidget::Link { label, href } => {
            let id = ElementId::Name(format!("ext-slot-{ext_id}-link-{index}").into());
            let cb = on_action.clone();
            let href = href.clone();
            cap_btn_xs(
                id,
                CapsuleBtnVariant::Ghost,
                None,
                label.clone(),
                move |_, window, cx| {
                    if let Some(cb) = &cb {
                        cb(href.clone(), window, cx);
                    }
                },
            )
            .into_any_element()
        }
        ExtSlotWidget::Card { title, children } => {
            let mut card = SectionCard::new();
            if let Some(t) = title {
                card = card.title(t.clone());
            }
            let rows = children
                .iter()
                .map(|child| render_node(ext_id, child, counter, on_action, cx))
                .collect();
            card.rows(rows).into_any_element()
        }
        ExtSlotWidget::Row { children } => h_flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .children(
                children
                    .iter()
                    .map(|child| render_node(ext_id, child, counter, on_action, cx)),
            )
            .into_any_element(),
        ExtSlotWidget::Column { children } => v_flex()
            .w_full()
            .gap(px(6.))
            .children(
                children
                    .iter()
                    .map(|child| render_node(ext_id, child, counter, on_action, cx)),
            )
            .into_any_element(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_declared_tones_to_pill_tones() {
        assert_eq!(slot_pill_tone(Some("accent")), PillTone::Primary);
        assert_eq!(slot_pill_tone(Some("success")), PillTone::Success);
        assert_eq!(slot_pill_tone(Some("danger")), PillTone::Danger);
        assert_eq!(slot_pill_tone(None), PillTone::Neutral);
    }

    #[test]
    fn normalized_progress_guards_non_finite_and_out_of_bounds_values() {
        assert_eq!(normalized_progress(f32::NAN), 0.0);
        assert_eq!(normalized_progress(f32::INFINITY), 0.0);
        assert_eq!(normalized_progress(f32::NEG_INFINITY), 0.0);
        assert_eq!(normalized_progress(-0.25), 0.0);
        assert_eq!(normalized_progress(1.75), 1.0);
        assert_eq!(normalized_progress(0.4), 0.4);
    }

    #[test]
    fn node_ids_are_monotonic_and_overflow_safe() {
        let mut counter = 0usize;
        let ids: Vec<usize> = (0..128).map(|_| next_node_id(&mut counter)).collect();
        let unique: std::collections::HashSet<usize> = ids.iter().copied().collect();
        assert_eq!(unique.len(), 128);
        let mut near_max = usize::MAX;
        assert_eq!(next_node_id(&mut near_max), usize::MAX);
        assert_eq!(next_node_id(&mut near_max), 0);
    }
}
