// Copyright 2016-2018 Mateusz Sieczko and other GilRs Developers
//
// Licensed under the Apache License, Version 2.0, <LICENSE-APACHE or
// http://apache.org/licenses/LICENSE-2.0> or the MIT license <LICENSE-MIT or
// http://opensource.org/licenses/MIT>, at your option. This file may not be
// copied, modified, or distributed except according to those terms.
use std::sync::Arc;
use std::time::Duration;
use windows::Gaming::Input::Gamepad as WgiGamepad;
use windows::Gaming::Input::GamepadVibration;

use super::hid::HidRumbleSlot;

#[derive(Debug)]
enum FfBackend {
    Wgi(Option<WgiGamepad>),
    Hid(Arc<HidRumbleSlot>),
}

#[derive(Debug)]
pub struct Device {
    id: u32,
    backend: FfBackend,
}

impl Device {
    pub(crate) fn new(id: u32, wgi_gamepad: Option<WgiGamepad>) -> Self {
        Device {
            id,
            backend: FfBackend::Wgi(wgi_gamepad),
        }
    }

    pub(crate) fn new_hid(id: u32, rumble: Arc<HidRumbleSlot>) -> Self {
        Device {
            id,
            backend: FfBackend::Hid(rumble),
        }
    }

    pub fn set_ff_state(&mut self, strong: u16, weak: u16, _min_duration: Duration) {
        match &self.backend {
            FfBackend::Wgi(Some(wgi_gamepad)) => {
                if let Err(err) = wgi_gamepad.SetVibration(GamepadVibration {
                    LeftMotor: (strong as f64) / (u16::MAX as f64),
                    RightMotor: (weak as f64) / (u16::MAX as f64),
                    LeftTrigger: 0.0,
                    RightTrigger: 0.0,
                }) {
                    error!(
                        "Failed to change FF state – unknown error. ID = {}, error = {:?}.",
                        self.id, err
                    );
                }
            }
            FfBackend::Wgi(None) => {}
            FfBackend::Hid(rumble) => rumble.set_ff_state(strong, weak),
        }
    }
}
