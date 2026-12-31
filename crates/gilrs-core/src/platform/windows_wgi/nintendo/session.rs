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
        NintendoModel::from_u8(self.model.load(Ordering::Acquire))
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
mod tests {
    use std::collections::VecDeque;

    use super::super::init::{ACK_TIMEOUT, FORCE_USB_DELAY, PACE_DELAY};
    use super::super::{
        NINTENDO_VENDOR_ID, NSO_GENESIS_PID, NSO_N64_PID, REPORT_IN_FULL, REPORT_IN_SUBCMD_REPLY,
        REPORT_OUT_RUMBLE, REPORT_OUT_SUBCMD, REPORT_OUT_USB_CMD, SPI_FACTORY_CAL_ADDR,
        SPI_USER_CAL_ADDR, SUBCMD_DEVICE_INFO, SUBCMD_PLAYER_LED, SUBCMD_SET_INPUT_MODE,
        SUBCMD_SPI_READ, SWITCH_PRO_PID, USB_CMD_HANDSHAKE,
    };
    use super::*;

    #[derive(Default)]
    struct MockSink {
        writes: Vec<Vec<u8>>,
        fail_all: Option<HidWriteError>,
        results: VecDeque<Result<(), HidWriteError>>,
    }

    impl MockSink {
        fn set_fail_all(&mut self, err: Option<HidWriteError>) {
            self.fail_all = err;
        }
    }

    impl HidReportSink for MockSink {
        fn write_report(&mut self, report: &[u8]) -> Result<(), HidWriteError> {
            if let Some(res) = self.results.pop_front() {
                res?;
                self.writes.push(report.to_vec());
                return Ok(());
            }
            if let Some(err) = self.fail_all {
                return Err(err);
            }
            self.writes.push(report.to_vec());
            Ok(())
        }
    }

    fn pack_12(dst: &mut [u8], x: u16, y: u16) {
        dst[0] = (x & 0xFF) as u8;
        dst[1] = (((x >> 8) & 0x0F) | ((y & 0x0F) << 4)) as u8;
        dst[2] = ((y >> 4) & 0xFF) as u8;
    }

    fn subcmd_reply(subcmd: u8, ack: u8) -> [u8; 49] {
        let mut buf = [0u8; 49];
        buf[0] = REPORT_IN_SUBCMD_REPLY;
        buf[13] = ack;
        buf[14] = subcmd;
        buf
    }

    fn open_typed(
        product_id: u16,
        input_report_len: u16,
        output_report_len: u16,
        path_lower: &str,
    ) -> (NintendoInput, NintendoOutput, HidSession) {
        let info = HidDeviceInfo {
            vendor_id: NINTENDO_VENDOR_ID,
            product_id,
            usage_page: 0x01,
            usage: 0x05,
            input_report_len,
            output_report_len,
        };
        let session = open_session(info, path_lower).expect("session");
        // Build direct typed halves for deterministic `write_rumble_at` assertions alongside `session`.
        let model = identify_model(info.vendor_id, info.product_id).expect("model");
        let transport = classify_transport(input_report_len, path_lower);
        let is_usb = transport == Transport::Usb;
        let buf_len = if output_report_len > 0 {
            usize::from(output_report_len)
        } else if is_usb {
            64
        } else {
            49
        };
        let shared = Arc::new(NintendoShared {
            model: AtomicU8::new(model.to_u8()),
            pkt_seq: AtomicU8::new(0),
            init_in_progress: AtomicBool::new(is_usb),
            vibration_enabled: AtomicBool::new(false),
            we_forced_usb: AtomicBool::new(false),
        });
        let input = NintendoInput {
            product_id,
            transport,
            cal: StickCalibration::default(),
            jitter: RawStickFilter::default(),
            init: if is_usb {
                UsbInitMachine::new_usb(Instant::now())
            } else {
                UsbInitMachine::new_passive()
            },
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
        (input, output, session)
    }

    fn bt_info(product_id: u16) -> HidDeviceInfo {
        HidDeviceInfo {
            vendor_id: NINTENDO_VENDOR_ID,
            product_id,
            usage_page: 0x01,
            usage: 0x05,
            input_report_len: 362,
            output_report_len: 49,
        }
    }

    #[test]
    fn open_session_checks_buffers_power_supports_rumble_and_rejections() {
        let bt_pro = open_session(bt_info(SWITCH_PRO_PID), r"\\?\hid#bth_vid&0002057e")
            .expect("bt pro");
        assert!(!bt_pro.needs_write_for_init);
        assert!(bt_pro.supports_rumble);
        assert_eq!(bt_pro.initial_power, PackedPower::UNKNOWN);
        assert_eq!(bt_pro.input.next_deadline(), None);

        let usb_pro = open_session(
            HidDeviceInfo {
                input_report_len: 64,
                output_report_len: 0,
                ..bt_info(SWITCH_PRO_PID)
            },
            r"\\?\hid#vid_057e&pid_2009",
        )
        .expect("usb pro fallback buf");
        assert!(usb_pro.needs_write_for_init);
        assert!(usb_pro.supports_rumble);
        assert_eq!(usb_pro.initial_power, PackedPower::encode(PowerInfo::Wired));

        // Motorless NSO SNES and Genesis never advertise rumble or emit writes.
        for pid in [NSO_SNES_PID, NSO_GENESIS_PID] {
            let mut s = open_session(bt_info(pid), r"\\?\hid#bth_vid&0002057e").expect("classic");
            assert!(!s.supports_rumble);
            let mut sink = MockSink::default();
            assert!(s.output.write_rumble(&mut sink, 0x8000, 0x8000));
            assert!(sink.writes.is_empty());
        }

        // Fallback 49-byte BT buffer when output_report_len == 0.
        let mut bt_zero = open_session(
            HidDeviceInfo {
                output_report_len: 0,
                ..bt_info(SWITCH_PRO_PID)
            },
            r"\\?\hid#bth_vid&0002057e",
        )
        .expect("bt zero buf");
        let mut sink = MockSink::default();
        assert!(bt_zero.output.write_rumble(&mut sink, 0x8000, 0x8000));
        assert_eq!(sink.writes.len(), 2);
        assert_eq!(sink.writes[0].len(), 49);
        assert_eq!(sink.writes[1].len(), 49);

        // Undersized output_report_len disables USB init with zero writes.
        let mut tiny = open_session(
            HidDeviceInfo {
                input_report_len: 64,
                output_report_len: 8,
                ..bt_info(SWITCH_PRO_PID)
            },
            r"\\?\hid#vid_057e&pid_2009",
        )
        .expect("tiny");
        let mut tiny_sink = MockSink::default();
        let t0 = tiny.input.next_deadline().expect("peek");
        tiny.input.poll_init(t0, &mut tiny_sink);
        tiny.input
            .on_packet(&[REPORT_IN_USB_REPLY, USB_CMD_HANDSHAKE], t0);
        tiny.input.poll_init(t0, &mut tiny_sink);
        tiny.input.poll_init(t0 + FORCE_USB_DELAY, &mut tiny_sink);
        // The 2-byte `0x80` USB commands fit in 8 bytes; the first `0x01` subcommand disables init.
        assert_eq!(tiny_sink.writes.len(), 2);
        assert!(tiny_sink.writes.iter().all(|w| w[0] == REPORT_OUT_USB_CMD));
        assert_eq!(tiny.input.next_deadline(), None);

        // Reject unsupported VID/PID and non-gamepad collections.
        assert!(open_session(
            HidDeviceInfo {
                vendor_id: 0x054C,
                ..bt_info(SWITCH_PRO_PID)
            },
            ""
        )
        .is_none());
        assert!(open_session(
            HidDeviceInfo {
                usage: 0x06,
                ..bt_info(SWITCH_PRO_PID)
            },
            ""
        )
        .is_none());
    }

    #[test]
    fn bt_rumble_cooldown_lazy_enable_partial_failure_and_teardown() {
        let (_, mut output, _) =
            open_typed(SWITCH_PRO_PID, 362, 49, r"\\?\hid#bth_vid&0002057e");
        let mut sink = MockSink::default();
        let t0 = Instant::now();

        // Steady (0, 0) while inactive is a no-op (no 0x48 enable or 0x10 stop).
        assert!(output.write_rumble_at(&mut sink, 0, 0, t0));
        assert!(sink.writes.is_empty());

        // Failed lazy enable returns early without sending a rumble write.
        sink.set_fail_all(Some(HidWriteError::Io));
        assert!(!output.write_rumble_at(&mut sink, 0x8000, 0x8000, t0));
        assert!(sink.writes.is_empty());

        // Partial failure: 0x48 succeeds, 0x10 fails -> vibration stays enabled, rumble_active stays false.
        sink.set_fail_all(None);
        sink.results.push_back(Ok(()));
        sink.results.push_back(Err(HidWriteError::Io));
        assert!(!output.write_rumble_at(&mut sink, 0x8000, 0x8000, t0));
        assert_eq!(sink.writes.len(), 1);
        assert_eq!(
            (sink.writes[0][0], sink.writes[0][10]),
            (REPORT_OUT_SUBCMD, SUBCMD_ENABLE_VIBRATION)
        );
        assert!(output.shared.vibration_enabled.load(Ordering::Acquire));

        // Next non-zero sends only 0x10; cooldown suppresses within 25 ms, allows at 25 ms.
        // Note: seq 0 and 2 were consumed by the two failed writes above.
        assert!(output.write_rumble_at(&mut sink, 0x8000, 0x8000, t0));
        assert_eq!(sink.writes.len(), 2);
        assert_eq!((sink.writes[1][0], sink.writes[1][1]), (REPORT_OUT_RUMBLE, 3));
        assert!(output.write_rumble_at(
            &mut sink,
            0xFFFF,
            0xFFFF,
            t0 + Duration::from_millis(24)
        ));
        assert_eq!(sink.writes.len(), 2);
        assert!(output.write_rumble_at(
            &mut sink,
            0xFFFF,
            0xFFFF,
            t0 + Duration::from_millis(25)
        ));
        assert_eq!(sink.writes.len(), 3);
        assert_eq!(sink.writes[2][1], 4);

        // Failed stop keeps rumble_active = true; succeeding stop sends 2x neutral and clears cooldown.
        sink.set_fail_all(Some(HidWriteError::Io));
        assert!(!output.write_rumble_at(&mut sink, 0, 0, t0 + Duration::from_millis(26)));
        assert!(output.rumble_active);
        sink.set_fail_all(None);
        assert!(output.write_rumble_at(&mut sink, 0, 0, t0 + Duration::from_millis(26)));
        assert_eq!(sink.writes.len(), 5);
        assert_eq!(&sink.writes[3][2..6], &[0x00, 0x01, 0x40, 0x40]);
        assert_eq!(&sink.writes[4][2..6], &[0x00, 0x01, 0x40, 0x40]);
        assert_eq!((sink.writes[3][1], sink.writes[4][1]), (6, 7));

        // Immediate restart works; steady (0, 0) after stop is deduped.
        assert!(output.write_rumble_at(&mut sink, 0x4000, 0x4000, t0 + Duration::from_millis(27)));
        assert_eq!(sink.writes.len(), 6);

        // BT teardown flushes 2x neutral and never sends USB 0x80 0x05; second teardown is a no-op.
        output.teardown(&mut sink);
        assert_eq!(sink.writes.len(), 8);
        assert_eq!(&sink.writes[6][2..6], &[0x00, 0x01, 0x40, 0x40]);
        assert_eq!(&sink.writes[7][2..6], &[0x00, 0x01, 0x40, 0x40]);
        assert!(sink.writes.iter().all(|w| w[0] != REPORT_OUT_USB_CMD));
        output.teardown(&mut sink);
        assert_eq!(sink.writes.len(), 8);
    }

    #[test]
    fn on_packet_refines_model_loads_spi_and_skips_factory_read() {
        // Charging Grip (0x200E) refines to JoyConLeft on 0x21 DeviceInfo and parses immediately.
        let (mut grip_in, _, _) =
            open_typed(CHARGING_GRIP_PID, 64, 64, r"\\?\hid#vid_057e&pid_200e");
        let t0 = Instant::now();
        let mut dev_info = subcmd_reply(SUBCMD_DEVICE_INFO, 0x82);
        dev_info[17] = 0x01; // Joy-Con (L)
        dev_info[5] = 0x08; // JC-L South button
        let parsed = grip_in.on_packet(&dev_info, t0).expect("refined parse");
        assert_eq!(grip_in.shared.model(), NintendoModel::JoyConLeft);
        assert_eq!(
            parsed.state.buttons,
            super::super::super::hid_common::BTN_BIT_SOUTH
        );

        // BT 0x2017 refines to NsoGenesis and blocks subsequent rumble writes.
        let (mut snes_in, mut snes_out, _) =
            open_typed(NSO_SNES_PID, 362, 49, r"\\?\hid#bth_vid&0002057e");
        let mut gen_info = subcmd_reply(SUBCMD_DEVICE_INFO, 0x82);
        gen_info[17] = 0x0D;
        snes_in.on_packet(&gen_info, t0);
        assert_eq!(snes_in.shared.model(), NintendoModel::NsoGenesis);
        let mut sink = MockSink::default();
        assert!(snes_out.write_rumble_at(&mut sink, 0x8000, 0x8000, t0));
        assert!(sink.writes.is_empty());

        // SPI user calibration updates `self.cal`, affects `0x30` parsing, and skips factory read.
        let (mut pro_in, _, _) = open_typed(SWITCH_PRO_PID, 64, 64, r"\\?\hid#vid_057e&pid_2009");
        let t1 = pro_in.next_deadline().expect("peek");
        pro_in.poll_init(t1, &mut sink); // HANDSHAKE
        pro_in.on_packet(&[REPORT_IN_USB_REPLY, USB_CMD_HANDSHAKE], t1);
        pro_in.poll_init(t1, &mut sink); // FORCE_USB
        let t2 = t1 + FORCE_USB_DELAY;
        pro_in.poll_init(t2, &mut sink); // DEVICE_INFO
        pro_in.on_packet(&subcmd_reply(SUBCMD_DEVICE_INFO, 0x82), t2);
        let t3 = t2 + PACE_DELAY;
        pro_in.poll_init(t3, &mut sink); // SPI_USER_CAL
        let mut user = subcmd_reply(SUBCMD_SPI_READ, 0x90);
        user[15..19].copy_from_slice(&SPI_USER_CAL_ADDR.to_le_bytes());
        user[19] = 0x18;
        // Left stick: max=(1500,1500), center=(2200,2000), min=(1500,1500)
        user[20..22].copy_from_slice(&[0xB2, 0xA1]);
        pack_12(&mut user[22..25], 1500, 1500);
        pack_12(&mut user[25..28], 2200, 2000);
        pack_12(&mut user[28..31], 1500, 1500);
        // Right stick: center=(2048,2048), min=(1500,1500), max=(1500,1500)
        user[31..33].copy_from_slice(&[0xB2, 0xA1]);
        pack_12(&mut user[33..36], 2048, 2048);
        pack_12(&mut user[36..39], 1500, 1500);
        pack_12(&mut user[39..42], 1500, 1500);
        pro_in.on_packet(&user, t3);
        assert!(pro_in.cal.both_user_loaded());

        // Factory SPI read must be skipped straight to ENABLE_VIBRATION.
        let t4 = t3 + PACE_DELAY;
        pro_in.poll_init(t4, &mut sink);
        assert_eq!(
            (sink.writes.last().expect("vib")[0], sink.writes.last().expect("vib")[10]),
            (REPORT_OUT_SUBCMD, SUBCMD_ENABLE_VIBRATION)
        );
        // Stick reading exactly at calibrated center 2200 normalizes to 0.
        let mut full = [0u8; 64];
        full[0] = REPORT_IN_FULL;
        pack_12(&mut full[6..9], 2200, 2000);
        let p = pro_in.on_packet(&full, t4).expect("0x30");
        assert_eq!((p.state.left_x, p.state.left_y), (0, 0));
    }

    #[test]
    fn usb_init_syncs_vibration_seq_and_teardown_guards() {
        // Failed FORCE_USB and peek-abort both keep we_forced_usb == false.
        let (mut abort_in, mut abort_out, _) =
            open_typed(SWITCH_PRO_PID, 64, 64, r"\\?\hid#vid_057e&pid_2009");
        let t0 = abort_in.next_deadline().expect("peek");
        abort_in.on_packet(&[REPORT_IN_FULL; 49], t0);
        assert_eq!(abort_in.next_deadline(), None);
        assert!(!abort_in.shared.init_in_progress.load(Ordering::Acquire));
        let mut sink = MockSink::default();
        abort_out.teardown(&mut sink);
        assert!(sink.writes.is_empty());

        let (mut fail_in, mut fail_out, _) =
            open_typed(SWITCH_PRO_PID, 64, 64, r"\\?\hid#vid_057e&pid_2009");
        let t1 = fail_in.next_deadline().expect("peek");
        fail_in.poll_init(t1, &mut sink);
        fail_in.on_packet(&[REPORT_IN_USB_REPLY, USB_CMD_HANDSHAKE], t1);
        sink.set_fail_all(Some(HidWriteError::Io));
        fail_in.poll_init(t1, &mut sink); // FORCE_USB fails
        sink.set_fail_all(None);
        assert!(!fail_in.shared.we_forced_usb.load(Ordering::Acquire));
        fail_out.teardown(&mut sink);
        assert!(sink.writes.iter().all(|w| w[1] != USB_CMD_CLEAR_USB));

        // Full USB init on N64: suppresses rumble mid-init, shares pkt_seq (wraps 15 -> 0),
        // uses N64 neutral header, skips lazy 0x48 after ACK, and flushes 2x neutral before 0x80 0x05.
        let (mut n64_in, mut n64_out, _) =
            open_typed(NSO_N64_PID, 64, 64, r"\\?\hid#vid_057e&pid_2019");
        n64_in.shared.pkt_seq.store(14, Ordering::Release);
        sink.writes.clear();
        let ta = n64_in.next_deadline().expect("peek");
        n64_in.poll_init(ta, &mut sink); // HANDSHAKE
        n64_in.on_packet(&[REPORT_IN_USB_REPLY, USB_CMD_HANDSHAKE], ta);
        assert!(n64_out.write_rumble_at(&mut sink, 0x8000, 0x8000, ta));
        assert_eq!(sink.writes.len(), 1); // Suppressed during init.
        n64_in.poll_init(ta, &mut sink); // FORCE_USB
        let mut t = ta + FORCE_USB_DELAY;
        for (subcmd, expected_seq, addr) in [
            (SUBCMD_DEVICE_INFO, 14u8, None),
            (SUBCMD_SPI_READ, 15, Some(SPI_USER_CAL_ADDR)),
            (SUBCMD_SPI_READ, 0, Some(SPI_FACTORY_CAL_ADDR)),
            (SUBCMD_ENABLE_VIBRATION, 1, None),
            (SUBCMD_SET_INPUT_MODE, 2, None),
            (SUBCMD_PLAYER_LED, 3, None),
        ] {
            n64_in.poll_init(t, &mut sink);
            let pkt = sink.writes.last().expect("subcmd");
            assert_eq!((pkt[0], pkt[1], pkt[10]), (REPORT_OUT_SUBCMD, expected_seq, subcmd));
            assert_eq!(&pkt[2..6], &[0x00, 0x00, 0x01, 0x40]);
            let mut ack = subcmd_reply(subcmd, 0x80);
            if let Some(a) = addr {
                ack[15..19].copy_from_slice(&a.to_le_bytes());
            }
            n64_in.on_packet(&ack, t);
            t += PACE_DELAY;
        }
        assert_eq!(n64_in.next_deadline(), None);
        assert!(!n64_in.shared.init_in_progress.load(Ordering::Acquire));

        let before = sink.writes.len();
        assert!(n64_out.write_rumble_at(&mut sink, 0x8000, 0x8000, t));
        assert_eq!(sink.writes.len(), before + 1); // No duplicate 0x48 enable!
        assert_eq!(
            (sink.writes[before][0], sink.writes[before][1]),
            (REPORT_OUT_RUMBLE, 4)
        );

        // USB teardown sends 2x N64 neutral followed by 0x80 0x05; second teardown is a no-op.
        n64_out.teardown(&mut sink);
        assert_eq!(sink.writes.len(), before + 4);
        assert_eq!(&sink.writes[before + 1][2..6], &[0x00, 0x00, 0x01, 0x40]);
        assert_eq!(&sink.writes[before + 2][2..6], &[0x00, 0x00, 0x01, 0x40]);
        assert_eq!(&sink.writes[before + 3][..2], &[REPORT_OUT_USB_CMD, USB_CMD_CLEAR_USB]);
        n64_out.teardown(&mut sink);
        assert_eq!(sink.writes.len(), before + 4);

        // Disconnected during neutral flush skips 0x80 0x05.
        let (mut d_in, mut d_out, _) =
            open_typed(SWITCH_PRO_PID, 64, 64, r"\\?\hid#vid_057e&pid_2009");
        let td = d_in.next_deadline().expect("peek");
        sink.writes.clear();
        d_in.poll_init(td, &mut sink);
        d_in.on_packet(&[REPORT_IN_USB_REPLY, USB_CMD_HANDSHAKE], td);
        d_in.poll_init(td, &mut sink);
        d_in.disable_init();
        assert!(d_out.write_rumble_at(&mut sink, 0x8000, 0x8000, td + ACK_TIMEOUT));
        let prev = sink.writes.len();
        sink.set_fail_all(Some(HidWriteError::Disconnected));
        d_out.teardown(&mut sink);
        assert_eq!(sink.writes.len(), prev);
        assert!(!d_out.shared.we_forced_usb.load(Ordering::Acquire));
    }
}
