// Copyright 2016-2018 Mateusz Sieczko and other GilRs Developers
//
// Licensed under the Apache License, Version 2.0, <LICENSE-APACHE or
// http://apache.org/licenses/LICENSE-2.0> or the MIT license <LICENSE-MIT or
// http://opensource.org/licenses/MIT>, at your option. This file may not be
// copied, modified, or distributed except according to those terms.

//! Irori patch: transport-independent Nintendo HID session state implementing
//! [`HidInput`] and [`HidOutput`]. Keeps protocol framing, rumble cooldown,
//! lazy vibration enable, and USB teardown out of `hid.rs`.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::super::hid_common::{
    HidDeviceInfo, HidInput, HidOutput, HidReportSink, HidSession, HidWriteError, PackedPower,
    ParsedReport, Transport,
};
use super::init::{UsbInitAction, UsbInitMachine};
use super::{
    classify_transport, default_name, encode_rumble_into, encode_subcommand_into,
    encode_usb_proprietary_into, identify_model, is_gamepad_collection, parse_device_info_reply,
    parse_input_report, parse_spi_calibration_reply, refine_model_from_device_info, NintendoModel,
    RawStickFilter, SpiCalParseResult, StickCalibration, CHARGING_GRIP_PID, NSO_SNES_PID,
    REPORT_IN_USB_REPLY, SUBCMD_ENABLE_VIBRATION, USB_CMD_CLEAR_USB, USB_CMD_FORCE_USB,
};
use crate::PowerInfo;

/// Minimum interval between consecutive non-zero Nintendo rumble writes.
const NINTENDO_RUMBLE_COOLDOWN: Duration = Duration::from_millis(25);
/// Number of consecutive neutral stop packets sent when Nintendo rumble stops.
const NINTENDO_STOP_REPEATS: usize = 2;
/// Minimum buffer size needed to frame a `0x01` subcommand with 5-byte SPI args (`11 + 5`).
const MIN_SUBCMD_BUF_LEN: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SessionWriteError {
    BufferTooSmall,
    Sink(HidWriteError),
}

#[derive(Debug)]
struct NintendoShared {
    model: AtomicU8,
    pkt_seq: AtomicU8,
    init_in_progress: AtomicBool,
    vibration_enabled: AtomicBool,
    we_forced_usb: AtomicBool,
}

impl NintendoShared {
    fn model(&self) -> NintendoModel {
        let raw = self.model.load(Ordering::Acquire);
        if let Some(model) = NintendoModel::from_u8(raw) {
            model
        } else {
            debug_assert!(false, "invalid NintendoModel discriminant {raw}");
            NintendoModel::SwitchPro
        }
    }

    fn set_model(&self, model: NintendoModel) {
        self.model.store(model.to_u8(), Ordering::Release);
    }

    fn next_seq(&self) -> u8 {
        self.pkt_seq.fetch_add(1, Ordering::Relaxed) & 0x0F
    }
}

fn write_encoded(
    sink: &mut dyn HidReportSink,
    buf: &[u8],
    encoded: bool,
    label: &str,
) -> Result<(), SessionWriteError> {
    if !encoded {
        debug!(
            "Nintendo output buffer ({} bytes) too small for {label}",
            buf.len()
        );
        return Err(SessionWriteError::BufferTooSmall);
    }
    sink.write_report(buf).map_err(|err| {
        debug!("Failed to write Nintendo {label}: {err:?}");
        SessionWriteError::Sink(err)
    })
}

fn flush_neutral(
    sink: &mut dyn HidReportSink,
    buf: &mut [u8],
    shared: &NintendoShared,
    model: NintendoModel,
) -> Result<(), SessionWriteError> {
    for _ in 0..NINTENDO_STOP_REPEATS {
        let s = shared.next_seq();
        let encoded = encode_rumble_into(buf, model, 0, 0, s);
        write_encoded(sink, buf, encoded, "neutral rumble")?;
    }
    Ok(())
}

struct NintendoInput {
    product_id: u16,
    transport: Transport,
    cal: StickCalibration,
    jitter: RawStickFilter,
    init: UsbInitMachine,
    write_buf: Box<[u8]>,
    logged_unexpected_report: bool,
    shared: Arc<NintendoShared>,
}

impl NintendoInput {
    fn sync_init_state(&self) {
        if self.init.next_deadline().is_none() {
            self.shared.init_in_progress.store(false, Ordering::Release);
        }
    }
}

impl HidInput for NintendoInput {
    fn on_packet(&mut self, packet: &[u8], now: Instant) -> Option<ParsedReport> {
        let was_vib = self.init.vibration_enabled();
        self.init.on_packet(packet, now);
        self.sync_init_state();
        if let Some(dev_type) = parse_device_info_reply(packet) {
            let cur = self.shared.model();
            let refined = refine_model_from_device_info(self.product_id, cur, dev_type);
            if refined != cur {
                self.shared.set_model(refined);
            } else if matches!(
                (self.product_id, dev_type),
                (CHARGING_GRIP_PID, d) if !matches!(d, 0x01..=0x03)
            ) || matches!(
                (self.product_id, dev_type),
                (NSO_SNES_PID, d) if !matches!(d, 0x0B | 0x0D)
            ) {
                debug!(
                    "Unrecognized Nintendo DeviceInfo dev_type 0x{dev_type:02X} for PID 0x{:04X}",
                    self.product_id
                );
            }
        }
        match parse_spi_calibration_reply(packet, &mut self.cal) {
            SpiCalParseResult::NotSpiReply | SpiCalParseResult::UserAbsent => {}
            SpiCalParseResult::Loaded {
                any_rejected: false,
                ..
            } => {}
            SpiCalParseResult::Loaded {
                left,
                right,
                any_rejected: true,
            } => {
                debug!(
                    "Partially rejected Nintendo SPI calibration reply (loaded left={left}, right={right})"
                );
            }
            SpiCalParseResult::Nack => {
                debug!("Nintendo SPI calibration read NACKed");
            }
            SpiCalParseResult::Malformed => {
                debug!("Ignoring malformed or invalid Nintendo SPI calibration reply");
            }
        }
        if !was_vib && self.init.vibration_enabled() {
            self.shared.vibration_enabled.store(true, Ordering::Release);
        }
        let parsed = parse_input_report(
            self.shared.model(),
            self.transport,
            packet,
            &mut self.cal,
            &mut self.jitter,
        );
        if parsed.is_none()
            && packet.first().copied() != Some(REPORT_IN_USB_REPLY)
            && !self.logged_unexpected_report
        {
            self.logged_unexpected_report = true;
            debug!(
                "Ignoring unexpected or truncated Nintendo HID report (id={:?}, len={})",
                packet.first(),
                packet.len()
            );
        }
        parsed
    }

    fn next_deadline(&self) -> Option<Instant> {
        self.init.next_deadline()
    }

    fn poll_init(&mut self, now: Instant, sink: &mut dyn HidReportSink) {
        let Some(action) = self.init.poll_due(now, self.cal.both_user_loaded()) else {
            self.sync_init_state();
            return;
        };
        let model = self.shared.model();
        match action {
            UsbInitAction::UsbCmd(cmd) => {
                if self.transport != Transport::Usb {
                    self.sync_init_state();
                    return;
                }
                let encoded = encode_usb_proprietary_into(&mut self.write_buf, cmd);
                match write_encoded(sink, &self.write_buf, encoded, "USB init command") {
                    Ok(()) if cmd == USB_CMD_FORCE_USB => {
                        self.shared.we_forced_usb.store(true, Ordering::Release);
                    }
                    Ok(()) => {}
                    Err(SessionWriteError::BufferTooSmall) => {
                        warn!(
                            "Nintendo output buffer ({} bytes) too small for USB init command 0x{cmd:02X}; disabling init",
                            self.write_buf.len()
                        );
                        self.disable_init();
                        return;
                    }
                    Err(SessionWriteError::Sink(err)) if cmd == USB_CMD_FORCE_USB => {
                        warn!(
                            "Failed to send Nintendo USB 0x80 0x04 force-USB command: {err:?}"
                        );
                    }
                    Err(SessionWriteError::Sink(_)) => {}
                }
            }
            UsbInitAction::Subcmd { subcmd, args } => {
                let s = self.shared.next_seq();
                let encoded =
                    encode_subcommand_into(&mut self.write_buf, model, subcmd, args, s);
                if matches!(
                    write_encoded(sink, &self.write_buf, encoded, "init subcommand"),
                    Err(SessionWriteError::BufferTooSmall)
                ) {
                    warn!(
                        "Nintendo output buffer ({} bytes) too small for init subcommand 0x{subcmd:02X}; disabling init",
                        self.write_buf.len()
                    );
                    self.disable_init();
                    return;
                }
            }
        }
        self.sync_init_state();
    }

    fn disable_init(&mut self) {
        self.init = UsbInitMachine::new_passive();
        self.sync_init_state();
    }
}

#[derive(Debug)]
struct NintendoOutput {
    transport: Transport,
    write_buf: Box<[u8]>,
    rumble_active: bool,
    last_non_zero_write: Option<Instant>,
    shared: Arc<NintendoShared>,
}

impl NintendoOutput {
    fn write_rumble_at(
        &mut self,
        sink: &mut dyn HidReportSink,
        strong: u16,
        weak: u16,
        now: Instant,
    ) -> bool {
        let model = self.shared.model();
        if !model.supports_rumble() || self.shared.init_in_progress.load(Ordering::Acquire) {
            return true;
        }
        if strong == 0 && weak == 0 {
            if !self.rumble_active {
                return true;
            }
            self.last_non_zero_write = None;
            let ok = flush_neutral(sink, &mut self.write_buf, &self.shared, model).is_ok();
            if ok {
                self.rumble_active = false;
            }
            return ok;
        }
        if !self.shared.vibration_enabled.load(Ordering::Acquire) {
            let s = self.shared.next_seq();
            let encoded = encode_subcommand_into(
                &mut self.write_buf,
                model,
                SUBCMD_ENABLE_VIBRATION,
                &[0x01],
                s,
            );
            if write_encoded(sink, &self.write_buf, encoded, "vibration enable subcommand").is_err()
            {
                return false;
            }
            self.shared.vibration_enabled.store(true, Ordering::Release);
        }
        if self
            .last_non_zero_write
            .is_some_and(|t| now.saturating_duration_since(t) < NINTENDO_RUMBLE_COOLDOWN)
        {
            return true;
        }
        let s = self.shared.next_seq();
        let encoded = encode_rumble_into(&mut self.write_buf, model, strong, weak, s);
        let ok = write_encoded(sink, &self.write_buf, encoded, "rumble report").is_ok();
        if ok {
            self.rumble_active = true;
            self.last_non_zero_write = Some(now);
        }
        ok
    }
}

impl HidOutput for NintendoOutput {
    fn write_rumble(&mut self, sink: &mut dyn HidReportSink, strong: u16, weak: u16) -> bool {
        self.write_rumble_at(sink, strong, weak, Instant::now())
    }

    fn teardown(&mut self, sink: &mut dyn HidReportSink) {
        let model = self.shared.model();
        if self.rumble_active {
            let flush_res = flush_neutral(sink, &mut self.write_buf, &self.shared, model);
            self.rumble_active = false;
            if matches!(
                flush_res,
                Err(SessionWriteError::Sink(HidWriteError::Disconnected))
            ) {
                self.shared.we_forced_usb.swap(false, Ordering::AcqRel);
                return;
            }
        }
        if self.transport == Transport::Usb && self.shared.we_forced_usb.swap(false, Ordering::AcqRel)
        {
            let encoded = encode_usb_proprietary_into(&mut self.write_buf, USB_CMD_CLEAR_USB);
            match write_encoded(sink, &self.write_buf, encoded, "USB clear-mode command") {
                Ok(()) => {}
                Err(SessionWriteError::Sink(HidWriteError::Disconnected)) => {
                    debug!("Nintendo USB controller already disconnected during 0x80 0x05 teardown");
                }
                Err(err) => {
                    warn!("Failed to send Nintendo USB 0x80 0x05 teardown command: {err:?}");
                }
            }
        }
    }
}

/// Open a Nintendo protocol session if `info` matches a supported gamepad collection.
pub(crate) fn open_session(info: HidDeviceInfo, path_lower: &str) -> Option<HidSession> {
    let model = identify_model(info.vendor_id, info.product_id)?;
    if !is_gamepad_collection(info.usage_page, info.usage, info.input_report_len) {
        return None;
    }
    let transport = classify_transport(info.input_report_len, path_lower);
    let buf_len = if info.output_report_len > 0 {
        if usize::from(info.output_report_len) < MIN_SUBCMD_BUF_LEN {
            warn!(
                "Nintendo {:04X}:{:04X} reports undersized OutputReportByteLength={}",
                info.vendor_id, info.product_id, info.output_report_len
            );
        }
        usize::from(info.output_report_len)
    } else if transport == Transport::Usb {
        64
    } else {
        49
    };
    let is_usb = transport == Transport::Usb;
    let shared = Arc::new(NintendoShared {
        model: AtomicU8::new(model.to_u8()),
        pkt_seq: AtomicU8::new(0),
        init_in_progress: AtomicBool::new(is_usb),
        vibration_enabled: AtomicBool::new(false),
        we_forced_usb: AtomicBool::new(false),
    });
    let init = if is_usb {
        UsbInitMachine::new_usb(Instant::now())
    } else {
        UsbInitMachine::new_passive()
    };
    let initial_power = if is_usb {
        PackedPower::encode(PowerInfo::Wired)
    } else {
        PackedPower::UNKNOWN
    };
    Some(HidSession {
        default_name: default_name(info.product_id),
        initial_power,
        needs_write_for_init: is_usb,
        supports_rumble: model.supports_rumble(),
        input: Box::new(NintendoInput {
            product_id: info.product_id,
            transport,
            cal: StickCalibration::default(),
            jitter: RawStickFilter::default(),
            init,
            write_buf: vec![0u8; buf_len].into_boxed_slice(),
            logged_unexpected_report: false,
            shared: Arc::clone(&shared),
        }),
        output: Box::new(NintendoOutput {
            transport,
            write_buf: vec![0u8; buf_len].into_boxed_slice(),
            rumble_active: false,
            last_non_zero_write: None,
            shared,
        }),
    })
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;
