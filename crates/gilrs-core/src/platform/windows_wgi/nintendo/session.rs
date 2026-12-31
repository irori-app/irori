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
    parse_input_report, refine_model_from_device_info, ModelRefinement, NintendoModel,
    RawStickFilter, SpiCalParseResult, StickCalibration, REPORT_IN_USB_REPLY,
    SUBCMD_ENABLE_VIBRATION, USB_CMD_CLEAR_USB, USB_CMD_FORCE_USB, USB_CMD_HANDSHAKE,
};
use crate::PowerInfo;

/// Minimum interval between consecutive non-zero Nintendo rumble writes.
const NINTENDO_RUMBLE_COOLDOWN: Duration = Duration::from_millis(25);
/// Number of consecutive neutral stop packets sent when Nintendo rumble stops.
const NINTENDO_STOP_REPEATS: usize = 2;
/// Minimum buffer size needed to frame a `0x01` subcommand with 5-byte SPI args (`11 + 5`).
const MIN_SUBCMD_BUF_LEN: usize = 16;
/// Minimum buffer size needed to frame the lazy `0x48` enable-vibration subcommand (`11 + 1`).
const MIN_VIBRATION_ENABLE_BUF_LEN: usize = 12;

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

    fn handle_device_info(&self, packet: &[u8]) {
        let Some(dev_type) = parse_device_info_reply(packet) else {
            return;
        };
        match refine_model_from_device_info(self.product_id, dev_type) {
            ModelRefinement::Matched(refined) if refined != self.shared.model() => {
                debug_assert_eq!(
                    refined.supports_rumble(),
                    self.shared.model().supports_rumble(),
                    "model refinement must not change supports_rumble capability"
                );
                self.shared.set_model(refined);
            }
            ModelRefinement::UnrecognizedDevType => {
                debug!(
                    "Unrecognized Nintendo DeviceInfo dev_type 0x{dev_type:02X} for PID 0x{:04X}",
                    self.product_id
                );
            }
            ModelRefinement::Matched(_) | ModelRefinement::Unchanged => {}
        }
    }

    fn handle_spi_reply(&mut self, packet: &[u8]) {
        match self.cal.apply_spi_reply(packet) {
            SpiCalParseResult::NotSpiReply
            | SpiCalParseResult::UserAbsent
            | SpiCalParseResult::Loaded {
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
            SpiCalParseResult::Nack => debug!("Nintendo SPI calibration read NACKed"),
            SpiCalParseResult::Malformed => {
                debug!("Ignoring malformed or invalid Nintendo SPI calibration reply");
            }
        }
    }
}

impl HidInput for NintendoInput {
    fn on_packet(&mut self, packet: &[u8], now: Instant) -> Option<ParsedReport> {
        let was_vib = self.init.vibration_enabled();
        self.init.on_packet(packet, now);
        if !was_vib && self.init.vibration_enabled() {
            self.shared.vibration_enabled.store(true, Ordering::Release);
        }
        self.sync_init_state();
        self.handle_device_info(packet);
        self.handle_spi_reply(packet);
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
        let (label, opcode, res) = match action {
            UsbInitAction::Handshake | UsbInitAction::ForceUsb
                if self.transport != Transport::Usb =>
            {
                self.sync_init_state();
                return;
            }
            UsbInitAction::Handshake => {
                let encoded = encode_usb_proprietary_into(&mut self.write_buf, USB_CMD_HANDSHAKE);
                let res = write_encoded(sink, &self.write_buf, encoded, "USB handshake command");
                ("USB handshake command", USB_CMD_HANDSHAKE, res)
            }
            UsbInitAction::ForceUsb => {
                let encoded = encode_usb_proprietary_into(&mut self.write_buf, USB_CMD_FORCE_USB);
                let res = write_encoded(sink, &self.write_buf, encoded, "USB force-USB command");
                match res {
                    Ok(()) => self.shared.we_forced_usb.store(true, Ordering::Release),
                    Err(SessionWriteError::Sink(err)) => {
                        warn!(
                            "Failed to send Nintendo USB 0x80 0x04 force-USB command: {err:?}; disabling init"
                        );
                        self.disable_init();
                        return;
                    }
                    Err(SessionWriteError::BufferTooSmall) => {}
                }
                ("USB force-USB command", USB_CMD_FORCE_USB, res)
            }
            UsbInitAction::Subcmd { subcmd, args } => {
                let s = self.shared.next_seq();
                let model = self.shared.model();
                let encoded = encode_subcommand_into(&mut self.write_buf, model, subcmd, args, s);
                let res = write_encoded(sink, &self.write_buf, encoded, "init subcommand");
                ("init subcommand", subcmd, res)
            }
        };
        match res {
            Err(SessionWriteError::BufferTooSmall) => {
                warn!(
                    "Nintendo output buffer ({} bytes) too small for {label} 0x{opcode:02X}; disabling init",
                    self.write_buf.len()
                );
                self.disable_init();
                return;
            }
            Err(SessionWriteError::Sink(HidWriteError::Disconnected)) => {
                debug!("Nintendo disconnected during {label} 0x{opcode:02X}; disabling init");
                self.disable_init();
                return;
            }
            Ok(()) | Err(SessionWriteError::Sink(_)) => {}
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
            match flush_res {
                Ok(()) => {}
                Err(SessionWriteError::Sink(HidWriteError::Disconnected)) => {
                    self.shared.we_forced_usb.swap(false, Ordering::AcqRel);
                    return;
                }
                Err(err) => {
                    warn!("Failed to flush neutral Nintendo rumble during teardown: {err:?}");
                }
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

struct HidSessionMeta {
    default_name: &'static str,
    initial_power: u8,
    needs_write_for_init: bool,
    supports_rumble: bool,
}

fn open_session_parts(
    info: HidDeviceInfo,
    path_lower: &str,
) -> Option<(HidSessionMeta, NintendoInput, NintendoOutput)> {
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
    let can_init = is_usb && buf_len >= MIN_SUBCMD_BUF_LEN;
    let supports_rumble = model.supports_rumble() && buf_len >= MIN_VIBRATION_ENABLE_BUF_LEN;
    let shared = Arc::new(NintendoShared {
        model: AtomicU8::new(model.to_u8()),
        pkt_seq: AtomicU8::new(0),
        init_in_progress: AtomicBool::new(can_init),
        vibration_enabled: AtomicBool::new(false),
        we_forced_usb: AtomicBool::new(false),
    });
    let init = if can_init {
        UsbInitMachine::new_usb(Instant::now())
    } else {
        UsbInitMachine::new_passive()
    };
    let initial_power = if is_usb {
        PackedPower::encode(PowerInfo::Wired)
    } else {
        PackedPower::UNKNOWN
    };
    let meta = HidSessionMeta {
        default_name: default_name(info.product_id),
        initial_power,
        needs_write_for_init: can_init,
        supports_rumble,
    };
    let input = NintendoInput {
        product_id: info.product_id,
        transport,
        cal: StickCalibration::default(),
        jitter: RawStickFilter::default(),
        init,
        write_buf: vec![0u8; buf_len].into_boxed_slice(),
        logged_unexpected_report: false,
        shared: Arc::clone(&shared),
    };
    let output = NintendoOutput {
        transport,
        write_buf: vec![0u8; buf_len].into_boxed_slice(),
        rumble_active: false,
        last_non_zero_write: None,
        shared,
    };
    Some((meta, input, output))
}

/// Open a Nintendo protocol session if `info` matches a supported gamepad collection.
pub(crate) fn open_session(info: HidDeviceInfo, path_lower: &str) -> Option<HidSession> {
    let (meta, input, output) = open_session_parts(info, path_lower)?;
    Some(HidSession {
        default_name: meta.default_name,
        initial_power: meta.initial_power,
        needs_write_for_init: meta.needs_write_for_init,
        supports_rumble: meta.supports_rumble,
        input: Box::new(input),
        output: Box::new(output),
    })
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;
