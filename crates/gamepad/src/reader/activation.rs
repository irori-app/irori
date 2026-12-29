//! Timestamp before queuing, not when the UI eventually receives the event.
use super::{ControllerKind, GamepadInput, Instant, Message};

impl Message {
    pub(crate) fn button(input: GamepadInput, kind: ControllerKind) -> Self {
        match input {
            GamepadInput::Confirm | GamepadInput::Alt => Self::Activation {
                input,
                kind,
                queued_at: Instant::now(),
            },
            _ => Self::Input { input, kind },
        }
    }
}

#[cfg(test)]
#[path = "activation_tests.rs"]
mod tests;
