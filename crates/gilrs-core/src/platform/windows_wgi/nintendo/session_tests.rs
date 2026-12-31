use std::collections::VecDeque;

use super::super::init::{ACK_TIMEOUT, FORCE_USB_DELAY, PACE_DELAY};
use super::super::{
    CHARGING_GRIP_PID, NINTENDO_VENDOR_ID, NSO_GENESIS_PID, NSO_N64_PID, NSO_SNES_PID,
    REPORT_IN_FULL, REPORT_IN_SUBCMD_REPLY, REPORT_OUT_RUMBLE, REPORT_OUT_SUBCMD,
    REPORT_OUT_USB_CMD, SPI_FACTORY_CAL_ADDR, SPI_USER_CAL_ADDR, SUBCMD_DEVICE_INFO,
    SUBCMD_PLAYER_LED, SUBCMD_SET_INPUT_MODE, SUBCMD_SPI_READ, SWITCH_PRO_PID, USB_CMD_HANDSHAKE,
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
) -> (NintendoInput, NintendoOutput) {
    let info = HidDeviceInfo {
        vendor_id: NINTENDO_VENDOR_ID,
        product_id,
        usage_page: 0x01,
        usage: 0x05,
        input_report_len,
        output_report_len,
    };
    let (_, input, output) = open_session_parts(info, path_lower).expect("session parts");
    (input, output)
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
    let bt_pro = super::super::open_session(bt_info(SWITCH_PRO_PID), r"\\?\hid#bth_vid&0002057e")
        .expect("bt pro");
    assert_eq!(bt_pro.default_name, "Nintendo Switch Pro Controller");
    assert!(!bt_pro.needs_write_for_init);
    assert!(bt_pro.supports_rumble);
    assert_eq!(bt_pro.initial_power, PackedPower::UNKNOWN);
    assert_eq!(bt_pro.input.next_deadline(), None);

    let mut usb_pro = super::super::open_session(
        HidDeviceInfo {
            input_report_len: 64,
            output_report_len: 0,
            ..bt_info(SWITCH_PRO_PID)
        },
        r"\\?\hid#vid_057e&pid_2009",
    )
    .expect("usb pro fallback buf");
    assert_eq!(usb_pro.default_name, "Nintendo Switch Pro Controller");
    assert!(usb_pro.needs_write_for_init);
    assert!(usb_pro.supports_rumble);
    assert_eq!(usb_pro.initial_power, PackedPower::encode(PowerInfo::Wired));
    let mut usb_sink = MockSink::default();
    let t_usb = usb_pro.input.next_deadline().expect("peek");
    usb_pro.input.poll_init(t_usb, &mut usb_sink);
    assert_eq!(usb_sink.writes.len(), 1);
    assert_eq!(usb_sink.writes[0].len(), 64);

    // Motorless NSO SNES and Genesis never advertise rumble or emit writes.
    for pid in [NSO_SNES_PID, NSO_GENESIS_PID] {
        let mut s =
            super::super::open_session(bt_info(pid), r"\\?\hid#bth_vid&0002057e").expect("classic");
        assert!(!s.supports_rumble);
        let mut sink = MockSink::default();
        assert!(s.output.write_rumble(&mut sink, 0x8000, 0x8000));
        assert!(sink.writes.is_empty());
    }

    // Fallback 49-byte BT buffer when output_report_len == 0.
    let mut bt_zero = super::super::open_session(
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

    // Undersized output_report_len gates USB init (< 16) and rumble (< 12) at construction.
    let tiny = super::super::open_session(
        HidDeviceInfo {
            input_report_len: 64,
            output_report_len: 8,
            ..bt_info(SWITCH_PRO_PID)
        },
        r"\\?\hid#vid_057e&pid_2009",
    )
    .expect("tiny");
    assert!(!tiny.needs_write_for_init);
    assert!(!tiny.supports_rumble);
    assert_eq!(tiny.input.next_deadline(), None);

    let len_12 = super::super::open_session(
        HidDeviceInfo {
            input_report_len: 64,
            output_report_len: 12,
            ..bt_info(SWITCH_PRO_PID)
        },
        r"\\?\hid#vid_057e&pid_2009",
    )
    .expect("len 12");
    assert!(!len_12.needs_write_for_init);
    assert!(len_12.supports_rumble);
    assert_eq!(len_12.input.next_deadline(), None);

    // Reject unsupported VID/PID and non-gamepad collections.
    assert!(super::super::open_session(
        HidDeviceInfo {
            vendor_id: 0x054C,
            ..bt_info(SWITCH_PRO_PID)
        },
        ""
    )
    .is_none());
    assert!(super::super::open_session(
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
    let (_, mut output) = open_typed(SWITCH_PRO_PID, 362, 49, r"\\?\hid#bth_vid&0002057e");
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

    // Steady (0, 0) after stop is deduped; immediate restart works.
    assert!(output.write_rumble_at(&mut sink, 0, 0, t0 + Duration::from_millis(26)));
    assert_eq!(sink.writes.len(), 5);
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
    let (mut grip_in, _) = open_typed(CHARGING_GRIP_PID, 64, 64, r"\\?\hid#vid_057e&pid_200e");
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
    let (mut snes_in, mut snes_out) =
        open_typed(NSO_SNES_PID, 362, 49, r"\\?\hid#bth_vid&0002057e");
    let mut gen_info = subcmd_reply(SUBCMD_DEVICE_INFO, 0x82);
    gen_info[17] = 0x0D;
    snes_in.on_packet(&gen_info, t0);
    assert_eq!(snes_in.shared.model(), NintendoModel::NsoGenesis);
    let mut sink = MockSink::default();
    assert!(snes_out.write_rumble_at(&mut sink, 0x8000, 0x8000, t0));
    assert!(sink.writes.is_empty());

    // SPI user calibration updates `self.cal`, affects `0x30` parsing, and skips factory read.
    let (mut pro_in, _) = open_typed(SWITCH_PRO_PID, 64, 64, r"\\?\hid#vid_057e&pid_2009");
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
        (
            sink.writes.last().expect("vib")[0],
            sink.writes.last().expect("vib")[10]
        ),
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
    let (mut abort_in, mut abort_out) =
        open_typed(SWITCH_PRO_PID, 64, 64, r"\\?\hid#vid_057e&pid_2009");
    let t0 = abort_in.next_deadline().expect("peek");
    abort_in.on_packet(&[REPORT_IN_FULL; 49], t0);
    assert_eq!(abort_in.next_deadline(), None);
    assert!(!abort_in.shared.init_in_progress.load(Ordering::Acquire));
    let mut sink = MockSink::default();
    abort_out.teardown(&mut sink);
    assert!(sink.writes.is_empty());

    let (mut fail_in, mut fail_out) =
        open_typed(SWITCH_PRO_PID, 64, 64, r"\\?\hid#vid_057e&pid_2009");
    let t1 = fail_in.next_deadline().expect("peek");
    fail_in.poll_init(t1, &mut sink);
    fail_in.on_packet(&[REPORT_IN_USB_REPLY, USB_CMD_HANDSHAKE], t1);
    sink.set_fail_all(Some(HidWriteError::Io));
    fail_in.poll_init(t1, &mut sink); // FORCE_USB fails -> disables init
    sink.set_fail_all(None);
    assert!(!fail_in.shared.we_forced_usb.load(Ordering::Acquire));
    assert_eq!(fail_in.next_deadline(), None);
    assert!(!fail_in.shared.init_in_progress.load(Ordering::Acquire));
    fail_out.teardown(&mut sink);
    assert!(sink.writes.iter().all(|w| w[1] != USB_CMD_CLEAR_USB));

    // Full USB init on N64: suppresses rumble mid-init, shares pkt_seq (wraps 15 -> 0),
    // uses N64 neutral header, skips lazy 0x48 after ACK, and flushes 2x neutral before 0x80 0x05.
    let (mut n64_in, mut n64_out) = open_typed(NSO_N64_PID, 64, 64, r"\\?\hid#vid_057e&pid_2019");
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
        assert_eq!(
            (pkt[0], pkt[1], pkt[10]),
            (REPORT_OUT_SUBCMD, expected_seq, subcmd)
        );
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
    assert_eq!(
        &sink.writes[before + 3][..2],
        &[REPORT_OUT_USB_CMD, USB_CMD_CLEAR_USB]
    );
    n64_out.teardown(&mut sink);
    assert_eq!(sink.writes.len(), before + 4);

    // Disconnected during neutral flush skips 0x80 0x05.
    let (mut d_in, mut d_out) = open_typed(SWITCH_PRO_PID, 64, 64, r"\\?\hid#vid_057e&pid_2009");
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

    // TimedOut during neutral flush still falls through to send 0x80 0x05.
    let (mut to_in, mut to_out) = open_typed(SWITCH_PRO_PID, 64, 64, r"\\?\hid#vid_057e&pid_2009");
    let tt = to_in.next_deadline().expect("peek");
    sink.writes.clear();
    sink.set_fail_all(None);
    to_in.poll_init(tt, &mut sink);
    to_in.on_packet(&[REPORT_IN_USB_REPLY, USB_CMD_HANDSHAKE], tt);
    to_in.poll_init(tt, &mut sink);
    to_in.disable_init();
    assert!(to_out.write_rumble_at(&mut sink, 0x8000, 0x8000, tt + ACK_TIMEOUT));
    sink.results.push_back(Err(HidWriteError::TimedOut));
    let before_to = sink.writes.len();
    to_out.teardown(&mut sink);
    assert_eq!(sink.writes.len(), before_to + 1);
    assert_eq!(
        &sink.writes[before_to][..2],
        &[REPORT_OUT_USB_CMD, USB_CMD_CLEAR_USB]
    );

    // Handshake timeout exhaustion clears init_in_progress and unblocks rumble.
    let (mut exp_in, mut exp_out) = open_typed(SWITCH_PRO_PID, 64, 64, r"\\?\hid#vid_057e&pid_2009");
    let te = exp_in.next_deadline().expect("peek");
    sink.writes.clear();
    exp_in.poll_init(te, &mut sink);
    exp_in.poll_init(te + ACK_TIMEOUT, &mut sink);
    exp_in.poll_init(te + ACK_TIMEOUT * 2, &mut sink);
    assert_eq!(exp_in.next_deadline(), None);
    assert!(!exp_in.shared.init_in_progress.load(Ordering::Acquire));
    let before_exp = sink.writes.len();
    assert!(exp_out.write_rumble_at(&mut sink, 0x8000, 0x8000, te + ACK_TIMEOUT * 2));
    assert_eq!(sink.writes.len(), before_exp + 2);

    // Disconnected during poll_init disables init immediately without retrying.
    let (mut disc_in, _) = open_typed(SWITCH_PRO_PID, 64, 64, r"\\?\hid#vid_057e&pid_2009");
    let t_disc = disc_in.next_deadline().expect("peek");
    sink.writes.clear();
    sink.set_fail_all(Some(HidWriteError::Disconnected));
    disc_in.poll_init(t_disc, &mut sink);
    assert_eq!(disc_in.next_deadline(), None);
    assert!(!disc_in.shared.init_in_progress.load(Ordering::Acquire));
}
