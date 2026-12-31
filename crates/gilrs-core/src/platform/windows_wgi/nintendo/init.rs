// Copyright 2016-2018 Mateusz Sieczko and other GilRs Developers
//
// Licensed under the Apache License, Version 2.0, <LICENSE-APACHE or
// http://apache.org/licenses/LICENSE-2.0> or the MIT license <LICENSE-MIT or
// http://opensource.org/licenses/MIT>, at your option. This file may not be
// copied, modified, or distributed except according to those terms.

//! Irori patch: non-blocking peek-then-ACK-paced USB init state machine for
//! Nintendo Switch-protocol controllers.

use std::time::{Duration, Instant};

use super::{
    classify_subcmd_reply, SubcmdReply, REPORT_IN_FULL, REPORT_IN_USB_REPLY, SPI_FACTORY_CAL_ADDR,
    SPI_USER_CAL_ADDR, SUBCMD_DEVICE_INFO, SUBCMD_ENABLE_VIBRATION, SUBCMD_PLAYER_LED,
    SUBCMD_SET_INPUT_MODE, SUBCMD_SPI_READ, USB_CMD_HANDSHAKE,
};

pub(super) const PEEK_TIMEOUT: Duration = Duration::from_millis(80);
pub(super) const ACK_TIMEOUT: Duration = Duration::from_millis(150);
pub(super) const PACE_DELAY: Duration = Duration::from_millis(20);
pub(super) const FORCE_USB_DELAY: Duration = Duration::from_millis(25);

/// Ordered subcommand steps issued after USB handshake and `0x80 0x04`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum InitStep {
    DeviceInfo,
    SpiUserCal,
    SpiFactoryCal,
    EnableVibration,
    SetInputMode,
    PlayerLed,
}

impl InitStep {
    #[cfg(test)]
    pub(super) const ALL: [Self; 6] = [
        Self::DeviceInfo,
        Self::SpiUserCal,
        Self::SpiFactoryCal,
        Self::EnableVibration,
        Self::SetInputMode,
        Self::PlayerLed,
    ];

    /// `(subcmd_id, args, max_retries)` for this step.
    pub(super) const fn spec(self) -> (u8, &'static [u8], u8) {
        match self {
            Self::DeviceInfo => (SUBCMD_DEVICE_INFO, &[], 1),
            Self::SpiUserCal => (SUBCMD_SPI_READ, &[0x10, 0x80, 0x00, 0x00, 0x18], 1),
            Self::SpiFactoryCal => (SUBCMD_SPI_READ, &[0x3D, 0x60, 0x00, 0x00, 0x12], 1),
            Self::EnableVibration => (SUBCMD_ENABLE_VIBRATION, &[0x01], 1),
            Self::SetInputMode => (SUBCMD_SET_INPUT_MODE, &[REPORT_IN_FULL], 1),
            Self::PlayerLed => (SUBCMD_PLAYER_LED, &[0x01], 0),
        }
    }

    const fn expected_spi_addr(self) -> Option<u32> {
        match self {
            Self::SpiUserCal => Some(SPI_USER_CAL_ADDR),
            Self::SpiFactoryCal => Some(SPI_FACTORY_CAL_ADDR),
            _ => None,
        }
    }

    const fn next(self) -> Option<Self> {
        match self {
            Self::DeviceInfo => Some(Self::SpiUserCal),
            Self::SpiUserCal => Some(Self::SpiFactoryCal),
            Self::SpiFactoryCal => Some(Self::EnableVibration),
            Self::EnableVibration => Some(Self::SetInputMode),
            Self::SetInputMode => Some(Self::PlayerLed),
            Self::PlayerLed => None,
        }
    }
}

/// Outbound command emitted by [`UsbInitMachine`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum UsbInitAction {
    Handshake,
    ForceUsb,
    Subcmd { subcmd: u8, args: &'static [u8] },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InitPhase {
    Peek {
        deadline: Instant,
    },
    HandshakeAwaitAck {
        retries: u8,
        deadline: Instant,
    },
    ForceUsbPending {
        deadline: Instant,
    },
    ForceUsbDelay {
        deadline: Instant,
    },
    SubcmdPacing {
        step: InitStep,
        deadline: Instant,
    },
    SubcmdAwaitAck {
        step: InitStep,
        retries: u8,
        deadline: Instant,
    },
    Done,
}

/// Non-blocking peek-then-ACK-paced USB init state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct UsbInitMachine {
    phase: InitPhase,
    vibration_enabled: bool,
}

impl UsbInitMachine {
    /// Start a USB init sequence beginning with the 80 ms passive peek window.
    pub(super) fn new_usb(now: Instant) -> Self {
        Self {
            phase: InitPhase::Peek {
                deadline: now + PEEK_TIMEOUT,
            },
            vibration_enabled: false,
        }
    }

    /// Create an already-completed no-op machine (`next_deadline()` is `None`),
    /// used for Bluetooth or when init is disabled.
    pub(super) const fn new_passive() -> Self {
        Self {
            phase: InitPhase::Done,
            vibration_enabled: false,
        }
    }

    /// Whether `SUBCMD_ENABLE_VIBRATION` has been ACKed during init.
    pub(super) const fn vibration_enabled(&self) -> bool {
        self.vibration_enabled
    }

    /// Next instant [`Self::poll_due`] must be called, or `None` once init completes or gives up.
    pub(super) const fn next_deadline(&self) -> Option<Instant> {
        match self.phase {
            InitPhase::Peek { deadline }
            | InitPhase::HandshakeAwaitAck { deadline, .. }
            | InitPhase::ForceUsbPending { deadline }
            | InitPhase::ForceUsbDelay { deadline }
            | InitPhase::SubcmdPacing { deadline, .. }
            | InitPhase::SubcmdAwaitAck { deadline, .. } => Some(deadline),
            InitPhase::Done => None,
        }
    }

    /// Advance timer-driven transitions at `now` and return the next command to send
    /// (skipping [`InitStep::SpiFactoryCal`] when `both_user_cal` is `true`).
    pub(super) fn poll_due(&mut self, now: Instant, both_user_cal: bool) -> Option<UsbInitAction> {
        match self.phase {
            InitPhase::Peek { deadline } if now >= deadline => {
                self.phase = InitPhase::HandshakeAwaitAck {
                    retries: 0,
                    deadline: now + ACK_TIMEOUT,
                };
                Some(UsbInitAction::Handshake)
            }
            InitPhase::HandshakeAwaitAck { retries, deadline } if now >= deadline => {
                if retries < 1 {
                    debug!("Retrying Nintendo USB handshake (0x80 0x02)");
                    self.phase = InitPhase::HandshakeAwaitAck {
                        retries: retries + 1,
                        deadline: now + ACK_TIMEOUT,
                    };
                    Some(UsbInitAction::Handshake)
                } else {
                    warn!("Nintendo USB handshake (0x80 0x02) timed out after retry; aborting init");
                    self.phase = InitPhase::Done;
                    None
                }
            }
            InitPhase::ForceUsbPending { deadline } if now >= deadline => {
                self.phase = InitPhase::ForceUsbDelay {
                    deadline: now + FORCE_USB_DELAY,
                };
                Some(UsbInitAction::ForceUsb)
            }
            InitPhase::ForceUsbDelay { deadline } if now >= deadline => {
                Some(self.send_step(InitStep::DeviceInfo, 0, now))
            }
            InitPhase::SubcmdPacing { step, deadline } if now >= deadline => {
                let target = if step == InitStep::SpiFactoryCal && both_user_cal {
                    InitStep::EnableVibration
                } else {
                    step
                };
                Some(self.send_step(target, 0, now))
            }
            InitPhase::SubcmdAwaitAck {
                step,
                retries,
                deadline,
            } if now >= deadline => {
                let (subcmd, _, max_retries) = step.spec();
                if retries < max_retries {
                    debug!("Retrying Nintendo init subcommand {step:?} (0x{subcmd:02X})");
                    Some(self.send_step(step, retries + 1, now))
                } else {
                    if step == InitStep::SetInputMode {
                        warn!(
                            "Nintendo init subcommand {step:?} (0x{subcmd:02X}) timed out after {retries} retries"
                        );
                    } else {
                        debug!(
                            "Nintendo init subcommand {step:?} (0x{subcmd:02X}) timed out after {retries} retries; continuing"
                        );
                    }
                    self.advance_step(step, now);
                    None
                }
            }
            _ => None,
        }
    }

    /// Feed an inbound packet at `now` to abort init on `0x30` during peek or advance on matching ACKs.
    pub(super) fn on_packet(&mut self, buf: &[u8], now: Instant) {
        let Some(&id) = buf.first() else { return };
        match self.phase {
            InitPhase::Peek { .. } if id == REPORT_IN_FULL => {
                debug!("Detected active Nintendo 0x30 stream during peek; skipping USB init");
                self.phase = InitPhase::Done;
            }
            InitPhase::HandshakeAwaitAck { .. }
                if id == REPORT_IN_USB_REPLY && buf.get(1) == Some(&USB_CMD_HANDSHAKE) =>
            {
                self.phase = InitPhase::ForceUsbPending { deadline: now };
            }
            InitPhase::SubcmdAwaitAck { step, .. } => {
                let (subcmd, _, _) = step.spec();
                match classify_subcmd_reply(buf, subcmd) {
                    SubcmdReply::Other => return,
                    SubcmdReply::Nack => {
                        debug!("Nintendo init subcommand {step:?} (0x{subcmd:02X}) NACKed");
                        return;
                    }
                    SubcmdReply::Ack => {}
                }
                if let Some(addr) = step.expected_spi_addr() {
                    if buf.get(15..19) != Some(&addr.to_le_bytes()[..]) {
                        return;
                    }
                }
                if step == InitStep::EnableVibration {
                    self.vibration_enabled = true;
                }
                self.advance_step(step, now);
            }
            _ => {}
        }
    }

    fn send_step(&mut self, step: InitStep, retries: u8, now: Instant) -> UsbInitAction {
        let (subcmd, args, _) = step.spec();
        self.phase = InitPhase::SubcmdAwaitAck {
            step,
            retries,
            deadline: now + ACK_TIMEOUT,
        };
        UsbInitAction::Subcmd { subcmd, args }
    }

    fn advance_step(&mut self, step: InitStep, now: Instant) {
        match step.next() {
            Some(next) => {
                self.phase = InitPhase::SubcmdPacing {
                    step: next,
                    deadline: now + PACE_DELAY,
                };
            }
            None => {
                debug!("Nintendo USB init sequence finished");
                self.phase = InitPhase::Done;
            }
        }
    }
}
