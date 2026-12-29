use irori_core::StatusKind;

use super::*;
use crate::commands::{GameCommand, GameState, card_primary, menu};

#[test]
fn night_keeps_stop_explicit_and_other_themes_unchanged() {
    let mut state = GameState {
        installed: true,
        ..GameState::default()
    };
    assert_eq!(card_primary(&state, true), Some(GameCommand::Play));
    state.launching = true;
    assert_eq!(card_primary(&state, true), None);
    state.launching = false;
    state.status = Some(StatusKind::Playing);
    assert_eq!(card_primary(&state, true), Some(GameCommand::BackToGame));
    assert_eq!(card_primary(&state, false), Some(GameCommand::Stop));
    assert!(
        menu(&state)
            .iter()
            .flatten()
            .any(|c| *c == GameCommand::Stop)
    );
    state.status = None;
    assert_eq!(card_primary(&state, true), Some(GameCommand::Play));
}

#[test]
fn focus_keeps_the_other_visible_games_and_has_a_stable_inverse() {
    for count in 1..=crate::grid::TOP_CARD_MAX_VISIBLE {
        for lead in 0..count {
            assert_eq!(night_slot(0, lead), lead);
            for at in 0..count {
                let slot = night_slot(at, lead);
                assert!(slot < count);
                assert_eq!(night_slot(slot, lead), at);
            }
        }
    }
}

#[test]
fn emphasis_preserves_slots_and_total_width_at_breakpoints() {
    for available in [12., 24., 38.75, 59., 68., 112., 155.] {
        for count in 1..=5 {
            let (mut widths, _) = crate::grid::top_card_widths_for(count, available, true);
            let before = widths.clone();
            balance_night_cards(&mut widths);
            assert_eq!(before.len(), widths.len());
            assert!((before.iter().sum::<f32>() - widths.iter().sum::<f32>()).abs() < 0.001);
            assert!(widths.iter().skip(1).all(|&w| w >= 11.0 - 0.001));
        }
    }
}
