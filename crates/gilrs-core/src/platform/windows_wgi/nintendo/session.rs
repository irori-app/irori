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
    HidDeviceInfo, HidInput, HidOutput, HidReportSink, HidSession, PackedPower, ParsedReport,
    Transport,
};
use super::{
    classify_transport, default_name, encode_rumble_into, encode_subcommand_into,
    encode_usb_proprietary_into, identify_model, is_gamepad_collection, is_subcmd_ack,
    parse_device_info_reply, parse_input_report, parse_spi_calibration_reply,
    refine_model_from_device_info, NintendoModel, RawStickFilter, StickCalibration, UsbInitAction,
    UsbInitMachine, SUBCMD_ENABLE_VIBRATION, SUBCMD_SPI_READ, USB_CMD_CLEAR_USB, USB_CMD_FORCE_USB,
};
use crate::PowerInfo;

/// Minimum interval between consecutive non-zero Nintendo rumble writes.
const NINTENDO_RUMBLE_COOLDOWN: Duration = Duration::from_millis(25);
/// Number of consecutive neutral stop packets sent when Nintendo rumble stops.
const NINTENDO_STOP_REPEATS: usize = 2;

#[derive(Debug)]
struct NintendoShared {
    model: AtomicU8,
    vibration_enabled: AtomicBool,
    we_forced_usb: AtomicBool,
}

impl NintendoShared {
    fn model(&self) -> NintendoModel {
        NintendoModel::from_u8(self.model.load(Ordering::Acquire))
    }

    fn set_model(&self, model: NintendoModel) {
        self.model.store(model.to_u8(), Ordering::Release);
    }
}

fn next_seq(seq: &mut u8) -> u8 {
    let cur = *seq & 0x0F;
    *seq = (*seq + 1) & 0x0F;
    cur
}

fn write_encoded(sink: &mut dyn HidReportSink, buf: &[u8], len: usize, label: &str) -> bool {
    if len == 0 {
        debug!(
            "Nintendo output buffer ({} bytes) too small for {label}",
            buf.len()
        );
        return false;
    }
    let ok = sink.write_report(&buf[..len.min(buf.len())]);
    if !ok {
        debug!("Failed to write Nintendo {label}");
    }
    ok
}

fn flush_neutral(
    sink: &mut dyn HidReportSink,
    buf: &mut [u8],
    seq: &mut u8,
    model: NintendoModel,
) -> bool {
    for _ in 0..NINTENDO_STOP_REPEATS {
        let s = next_seq(seq);
        let n = encode_rumble_into(buf, model, 0, 0, s);
        if !write_encoded(sink, buf, n, "neutral rumble") {
            return false;
        }
    }
    true
}

struct NintendoInput {
    product_id: u16,
    transport: Transport,
    cal: StickCalibration,
    jitter: RawStickFilter,
    init: UsbInitMachine,
    write_buf: Box<[u8]>,
    pkt_seq: u8,
    shared: Arc<NintendoShared>,
}

impl HidInput for NintendoInput {
    fn on_packet(&mut self, packet: &[u8], now: Instant) -> Option<ParsedReport> {
        let was_vib = self.init.vibration_enabled();
        self.init.on_packet(packet, now);
        if let Some(dev_type) = parse_device_info_reply(packet) {
            let cur = self.shared.model();
            let refined = refine_model_from_device_info(self.product_id, cur, dev_type);
            if refined != cur {
                self.shared.set_model(refined);
            }
        }
        if !parse_spi_calibration_reply(packet, &mut self.cal)
            && is_subcmd_ack(packet, SUBCMD_SPI_READ)
        {
            debug!("Ignoring invalid or rejected Nintendo SPI calibration reply");
        }
        if !was_vib && self.init.vibration_enabled() {
            self.shared.vibration_enabled.store(true, Ordering::Release);
        }
        parse_input_report(
            self.shared.model(),
            self.transport,
            packet,
            &mut self.cal,
            &mut self.jitter,
        )
    }

    fn next_deadline(&self) -> Option<Instant> {
        self.init.next_deadline()
    }

    fn poll_init(&mut self, now: Instant, sink: &mut dyn HidReportSink) {
        let Some(action) = self.init.poll_due(now, self.cal.both_user_loaded()) else {
            if self.init.next_deadline().is_none() {
                debug!("Nintendo USB init completed or exhausted retries");
            }
            return;
        };
        let model = self.shared.model();
        match action {
            UsbInitAction::UsbCmd(cmd) => {
                if self.transport != Transport::Usb {
                    return;
                }
                let n = encode_usb_proprietary_into(&mut self.write_buf, cmd);
                if write_encoded(sink, &self.write_buf, n, "USB init command")
                    && cmd == USB_CMD_FORCE_USB
                {
                    self.shared.we_forced_usb.store(true, Ordering::Release);
                }
            }
            UsbInitAction::Subcmd { subcmd, args } => {
                let s = next_seq(&mut self.pkt_seq);
                let n = encode_subcommand_into(&mut self.write_buf, model, subcmd, args, s);
                let _ = write_encoded(sink, &self.write_buf, n, "init subcommand");
            }
        }
    }

    fn disable_init(&mut self) {
        self.init = UsbInitMachine::new_passive();
    }
}

#[derive(Debug)]
struct NintendoOutput {
    transport: Transport,
    write_buf: Box<[u8]>,
    pkt_seq: u8,
    rumble_active: bool,
    last_non_zero_write: Option<Instant>,
    shared: Arc<NintendoShared>,
}

impl HidOutput for NintendoOutput {
    fn write_rumble(&mut self, sink: &mut dyn HidReportSink, strong: u16, weak: u16) -> bool {
        let model = self.shared.model();
        if strong == 0 && weak == 0 {
            if !self.rumble_active {
                return true;
            }
            self.last_non_zero_write = None;
            let ok = flush_neutral(sink, &mut self.write_buf, &mut self.pkt_seq, model);
            if ok {
                self.rumble_active = false;
            }
            return ok;
        }
        if !self.shared.vibration_enabled.load(Ordering::Acquire) {
            let s = next_seq(&mut self.pkt_seq);
            let n = encode_subcommand_into(
                &mut self.write_buf,
                model,
                SUBCMD_ENABLE_VIBRATION,
                &[0x01],
                s,
            );
            if !write_encoded(sink, &self.write_buf, n, "vibration enable subcommand") {
                return false;
            }
            self.shared.vibration_enabled.store(true, Ordering::Release);
        }
        let now = Instant::now();
        if self
            .last_non_zero_write
            .is_some_and(|t| now.saturating_duration_since(t) < NINTENDO_RUMBLE_COOLDOWN)
        {
            return true;
        }
        let s = next_seq(&mut self.pkt_seq);
        let n = encode_rumble_into(&mut self.write_buf, model, strong, weak, s);
        let ok = write_encoded(sink, &self.write_buf, n, "rumble report");
        if ok {
            self.rumble_active = true;
            self.last_non_zero_write = Some(now);
        }
        ok
    }

    fn teardown(&mut self, sink: &mut dyn HidReportSink) {
        let model = self.shared.model();
        if self.rumble_active {
            let _ = flush_neutral(sink, &mut self.write_buf, &mut self.pkt_seq, model);
            self.rumble_active = false;
        }
        if self.transport == Transport::Usb && self.shared.we_forced_usb.load(Ordering::Acquire) {
            let n = encode_usb_proprietary_into(&mut self.write_buf, USB_CMD_CLEAR_USB);
            if !write_encoded(sink, &self.write_buf, n, "USB clear-mode command") {
                warn!("Failed to send Nintendo USB 0x80 0x05 teardown command");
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
        usize::from(info.output_report_len)
    } else if transport == Transport::Usb {
        64
    } else {
        49
    };
    let shared = Arc::new(NintendoShared {
        model: AtomicU8::new(model.to_u8()),
        vibration_enabled: AtomicBool::new(false),
        we_forced_usb: AtomicBool::new(false),
    });
    let init = if transport == Transport::Usb {
        UsbInitMachine::new_usb(Instant::now())
    } else {
        UsbInitMachine::new_passive()
    };
    let initial_power = if transport == Transport::Usb {
        PackedPower::encode(PowerInfo::Wired)
    } else {
        PackedPower::UNKNOWN
    };
    Some(HidSession {
        default_name: default_name(info.product_id),
        initial_power,
        needs_write_for_init: transport == Transport::Usb,
        input: Box::new(NintendoInput {
            product_id: info.product_id,
            transport,
            cal: StickCalibration::default(),
            jitter: RawStickFilter::default(),
            init,
            write_buf: vec![0u8; buf_len].into_boxed_slice(),
            pkt_seq: 0,
            shared: Arc::clone(&shared),
        }),
        output: Box::new(NintendoOutput {
            transport,
            write_buf: vec![0u8; buf_len].into_boxed_slice(),
            pkt_seq: 0,
            rumble_active: false,
            last_non_zero_write: None,
            shared,
        }),
    })
}
