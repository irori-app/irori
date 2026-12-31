use super::super::hid_common::{HidDeviceInfo, HidReportSink};
use super::*;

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

fn advance_to_subcmd(m: &mut UsbInitMachine, t0: Instant, target_idx: usize) -> Instant {
    let t1 = t0 + PEEK_TIMEOUT;
    assert_eq!(
        m.poll_due(t1, false),
        Some(UsbInitAction::UsbCmd(USB_CMD_HANDSHAKE))
    );
    m.on_packet(&[REPORT_IN_USB_REPLY, USB_CMD_HANDSHAKE], t1);
    assert_eq!(
        m.poll_due(t1, false),
        Some(UsbInitAction::UsbCmd(USB_CMD_FORCE_USB))
    );
    let mut t = t1 + FORCE_USB_DELAY;
    for &(subcmd, args, _) in &INIT_SUBCMDS[..target_idx] {
        assert_eq!(
            m.poll_due(t, false),
            Some(UsbInitAction::Subcmd { subcmd, args })
        );
        let mut ack = subcmd_reply(subcmd, 0x80);
        if subcmd == SUBCMD_SPI_READ {
            ack[15..19].copy_from_slice(&args[0..4]);
        }
        m.on_packet(&ack, t);
        t += PACE_DELAY;
    }
    t
}

#[derive(Default)]
struct MockSink {
    writes: Vec<Vec<u8>>,
    fail_next: Option<bool>,
}

impl MockSink {
    fn set_fail_all(&mut self, fail: bool) {
        self.fail_next = Some(fail);
    }
}

impl HidReportSink for MockSink {
    fn write_report(&mut self, report: &[u8]) -> bool {
        if self.fail_next == Some(true) {
            return false;
        }
        self.writes.push(report.to_vec());
        true
    }
}

#[test]
fn identifies_refines_collections_and_transport() {
    for (pid, expected) in [
        (SWITCH_PRO_PID, NintendoModel::SwitchPro),
        (CHARGING_GRIP_PID, NintendoModel::SwitchPro),
        (JOYCON_LEFT_PID, NintendoModel::JoyConLeft),
        (JOYCON_RIGHT_PID, NintendoModel::JoyConRight),
        (NSO_SNES_PID, NintendoModel::NsoSnes),
        (NSO_N64_PID, NintendoModel::NsoN64),
        (NSO_GENESIS_PID, NintendoModel::NsoGenesis),
    ] {
        assert_eq!(identify_model(NINTENDO_VENDOR_ID, pid), Some(expected));
        assert!(is_nintendo_vid_pid(NINTENDO_VENDOR_ID, pid));
        assert!(!default_name(pid).is_empty());
    }
    assert_eq!(identify_model(NINTENDO_VENDOR_ID, 0x2069), None);
    assert_eq!(identify_model(0x054C, SWITCH_PRO_PID), None);
    assert!(!is_nintendo_vid_pid(NINTENDO_VENDOR_ID, 0x2069));
    assert!(!is_nintendo_vid_pid(0x054C, SWITCH_PRO_PID));
    assert_eq!(default_name(0x2069), "Nintendo Controller");

    assert_eq!(
        refine_model_from_device_info(CHARGING_GRIP_PID, NintendoModel::SwitchPro, 0x01),
        NintendoModel::JoyConLeft
    );
    assert_eq!(
        refine_model_from_device_info(CHARGING_GRIP_PID, NintendoModel::SwitchPro, 0x02),
        NintendoModel::JoyConRight
    );
    assert_eq!(
        refine_model_from_device_info(CHARGING_GRIP_PID, NintendoModel::JoyConLeft, 0x03),
        NintendoModel::SwitchPro
    );
    assert_eq!(
        refine_model_from_device_info(NSO_SNES_PID, NintendoModel::NsoGenesis, 0x0B),
        NintendoModel::NsoSnes
    );
    assert_eq!(
        refine_model_from_device_info(NSO_SNES_PID, NintendoModel::NsoSnes, 0x0D),
        NintendoModel::NsoGenesis
    );
    assert_eq!(
        refine_model_from_device_info(NSO_N64_PID, NintendoModel::SwitchPro, 0x03),
        NintendoModel::NsoN64
    );
    assert_eq!(
        refine_model_from_device_info(SWITCH_PRO_PID, NintendoModel::SwitchPro, 0x01),
        NintendoModel::SwitchPro
    );

    assert!(is_gamepad_collection(0x01, 0x04, 12));
    assert!(is_gamepad_collection(0x01, 0x05, 362));
    assert!(!is_gamepad_collection(0x01, 0x04, 11));
    assert!(!is_gamepad_collection(0x01, 0x06, 64));
    assert!(!is_gamepad_collection(0x0C, 0x01, 64));

    assert_eq!(
        classify_transport(64, r"\\?\hid#vid_057e&pid_2009"),
        Transport::Usb
    );
    assert_eq!(
        classify_transport(362, r"\\?\hid#vid_057e&pid_2009"),
        Transport::Bluetooth
    );
    assert_eq!(
        classify_transport(64, r"\\?\hid#bth_vid&0002057e"),
        Transport::Bluetooth
    );
    assert_eq!(
        classify_transport(64, r"\\?\hid#{00001124-0000-1000-8000-00805f9b34fb}"),
        Transport::Bluetooth
    );
}

#[test]
fn parses_switch_pro_and_battery_reports() {
    let (mut cal, mut jitter) = (StickCalibration::default(), RawStickFilter::default());
    let mut full = [0u8; 49];
    full[0] = REPORT_IN_FULL;
    full[2] = 0x70; // charging + level 6 = 75%
    full[3] = 0x01 | 0x04 | 0x40;
    full[4] = 0x01 | 0x02 | 0x10;
    full[5] = 0x02 | 0x04 | 0x40 | 0x80; // LT2 only (not RT2)
    pack_12(&mut full[6..9], 2048, 3500);
    pack_12(&mut full[9..12], 500, 500);
    let p = parse_input_report(
        NintendoModel::SwitchPro,
        Transport::Bluetooth,
        &full,
        &mut cal,
        &mut jitter,
    )
    .expect("0x30");
    assert_eq!(p.power, Some(PowerInfo::Charging(75)));
    assert!(
        p.state.left_x == 0 && p.state.left_y < 0 && p.state.right_x < 0 && p.state.right_y > 0
    );
    assert_eq!((p.state.left_trigger, p.state.right_trigger), (i32::MAX, 0));
    assert_eq!(
        p.state.buttons,
        BTN_BIT_WEST
            | BTN_BIT_SOUTH
            | BTN_BIT_RT
            | BTN_BIT_SELECT
            | BTN_BIT_START
            | BTN_BIT_MODE
            | BTN_BIT_DPAD_UP
            | BTN_BIT_DPAD_RIGHT
            | BTN_BIT_LT
    );

    // Subcommand reply `0x21` also parses full input state, while `0x81` and `< 12` return None.
    full[0] = REPORT_IN_SUBCMD_REPLY;
    full[3] = 0x80; // RT2 only
    full[5] = 0x00;
    let p21 = parse_input_report(
        NintendoModel::SwitchPro,
        Transport::Usb,
        &full,
        &mut cal,
        &mut jitter,
    )
    .expect("0x21");
    assert_eq!(
        (p21.state.left_trigger, p21.state.right_trigger),
        (0, i32::MAX)
    );
    assert!(parse_input_report(
        NintendoModel::SwitchPro,
        Transport::Usb,
        &[REPORT_IN_USB_REPLY; 12],
        &mut cal,
        &mut jitter,
    )
    .is_none());
    assert!(parse_input_report(
        NintendoModel::SwitchPro,
        Transport::Usb,
        &[REPORT_IN_FULL; 11],
        &mut cal,
        &mut jitter,
    )
    .is_none());

    full[0] = REPORT_IN_FULL;
    for (bat, transport, expected) in [
        (0x90u8, Transport::Bluetooth, PowerInfo::Charged),
        (0x81, Transport::Usb, PowerInfo::Charged),
        (0x81, Transport::Bluetooth, PowerInfo::Charged),
        (0x80, Transport::Bluetooth, PowerInfo::Discharging(100)),
        (0xE0, Transport::Bluetooth, PowerInfo::Discharging(100)),
        (0x01, Transport::Usb, PowerInfo::Wired),
        (0x01, Transport::Bluetooth, PowerInfo::Wired),
    ] {
        full[2] = bat;
        assert_eq!(
            parse_input_report(
                NintendoModel::SwitchPro,
                transport,
                &full,
                &mut cal,
                &mut jitter
            )
            .expect("battery")
            .power,
            Some(expected)
        );
    }

    // `0x3F` simple report: primary & alternate ZR bits, LT, right stick, and Y polarity.
    let mut simple = [0u8; 12];
    simple[0] = REPORT_IN_SIMPLE;
    simple[1] = 0x02 | 0x40;
    simple[2] = 0x10 | 0x80; // alternate ZR bit
    simple[3] = 5;
    simple[4..6].copy_from_slice(&0x8000u16.to_le_bytes());
    simple[6..8].copy_from_slice(&0x2000u16.to_le_bytes());
    simple[8..10].copy_from_slice(&0xA000u16.to_le_bytes());
    simple[10..12].copy_from_slice(&0x6000u16.to_le_bytes());
    let ps = parse_input_report(
        NintendoModel::SwitchPro,
        Transport::Bluetooth,
        &simple,
        &mut cal,
        &mut jitter,
    )
    .expect("0x3F");
    assert!(
        ps.power.is_none() && ps.state.left_y < 0 && ps.state.right_x > 0 && ps.state.right_y < 0
    );
    assert_eq!(
        (ps.state.left_trigger, ps.state.right_trigger),
        (i32::MAX, i32::MAX)
    );
    assert_eq!(
        ps.state.buttons,
        BTN_BIT_EAST | BTN_BIT_MODE | BTN_BIT_DPAD_DOWN | BTN_BIT_DPAD_LEFT
    );
    simple[1] = 0x80; // primary ZR bit
    simple[2] = 0x00;
    let ps2 = parse_input_report(
        NintendoModel::SwitchPro,
        Transport::Bluetooth,
        &simple,
        &mut cal,
        &mut jitter,
    )
    .expect("0x3F primary ZR");
    assert_eq!(
        (ps2.state.left_trigger, ps2.state.right_trigger),
        (0, i32::MAX)
    );
}

#[test]
fn parses_joycon_and_classic_reports() {
    // Joy-Con Left `0x30`: non-neutral (x > center, y > center) -> (-ny, -nx) = (-, -)
    let mut jcl = [0u8; 49];
    jcl[0] = REPORT_IN_FULL;
    jcl[5] = 0x08 | 0x20;
    pack_12(&mut jcl[6..9], 3000, 2600);
    let pj = parse_input_report(
        NintendoModel::JoyConLeft,
        Transport::Bluetooth,
        &jcl,
        &mut StickCalibration::default(),
        &mut RawStickFilter::default(),
    )
    .expect("JC-L full");
    assert!(pj.state.left_x < 0 && pj.state.left_y < 0);
    assert_eq!(pj.state.buttons, BTN_BIT_SOUTH | BTN_BIT_LT);

    // Joy-Con Right `0x30`: non-neutral (x < center, y > center) -> (ny, nx) = (+, -)
    let mut jcr = [0u8; 49];
    jcr[0] = REPORT_IN_FULL;
    jcr[3] = 0x08 | 0x10;
    jcr[4] = 0x02 | 0x04 | 0x10;
    pack_12(&mut jcr[9..12], 1500, 2700);
    let pjr = parse_input_report(
        NintendoModel::JoyConRight,
        Transport::Bluetooth,
        &jcr,
        &mut StickCalibration::default(),
        &mut RawStickFilter::default(),
    )
    .expect("JC-R full");
    assert!(pjr.state.left_x > 0 && pjr.state.left_y < 0);
    assert_eq!(
        pjr.state.buttons,
        BTN_BIT_SOUTH | BTN_BIT_RT | BTN_BIT_START | BTN_BIT_LTHUMB | BTN_BIT_MODE
    );

    // Joy-Con `0x3F` hat-to-stick across vertical, diagonal, horizontal, and neutral hats.
    let m = i32::MAX;
    for (hat, ex, ey) in [
        (0u8, 0, -m),
        (1, m, -m),
        (2, m, 0),
        (3, m, m),
        (4, 0, m),
        (5, -m, m),
        (6, -m, 0),
        (7, -m, -m),
        (8, 0, 0),
    ] {
        let mut s = [0u8; 12];
        s[0] = REPORT_IN_SIMPLE;
        s[2] = 0x01 | 0x04 | 0x20;
        s[3] = hat;
        let p = parse_input_report(
            NintendoModel::JoyConLeft,
            Transport::Bluetooth,
            &s,
            &mut StickCalibration::default(),
            &mut RawStickFilter::default(),
        )
        .expect("JC-L simple");
        assert_eq!((p.state.left_x, p.state.left_y), (ex, ey));
        assert_eq!(
            p.state.buttons,
            BTN_BIT_START | BTN_BIT_LTHUMB | BTN_BIT_MODE
        );
    }

    // Classic NSO controllers in both `0x30` and `0x3F`.
    let mut full = [0u8; 49];
    full[0] = REPORT_IN_FULL;
    pack_12(&mut full[6..9], 2048, 3500);
    pack_12(&mut full[9..12], 500, 500);
    let mut simple = [0u8; 12];
    simple[0] = REPORT_IN_SIMPLE;
    simple[4..6].copy_from_slice(&0x8000u16.to_le_bytes());
    simple[6..8].copy_from_slice(&0x2000u16.to_le_bytes());
    simple[8..10].copy_from_slice(&0x4000u16.to_le_bytes());
    simple[10..12].copy_from_slice(&0xC000u16.to_le_bytes());

    for model in [NintendoModel::NsoSnes, NintendoModel::NsoGenesis] {
        let pf = parse_input_report(
            model,
            Transport::Bluetooth,
            &full,
            &mut StickCalibration::default(),
            &mut RawStickFilter::default(),
        )
        .expect("classic full");
        assert_eq!(
            (
                pf.state.left_x,
                pf.state.left_y,
                pf.state.right_x,
                pf.state.right_y
            ),
            (0, 0, 0, 0)
        );
        let ps = parse_input_report(
            model,
            Transport::Bluetooth,
            &simple,
            &mut StickCalibration::default(),
            &mut RawStickFilter::default(),
        )
        .expect("classic simple");
        assert_eq!(
            (
                ps.state.left_x,
                ps.state.left_y,
                ps.state.right_x,
                ps.state.right_y
            ),
            (0, 0, 0, 0)
        );
    }
    let n64_f = parse_input_report(
        NintendoModel::NsoN64,
        Transport::Bluetooth,
        &full,
        &mut StickCalibration::default(),
        &mut RawStickFilter::default(),
    )
    .expect("N64 full");
    assert!(n64_f.state.left_y < 0 && n64_f.state.right_x == 0 && n64_f.state.right_y == 0);
    let n64_s = parse_input_report(
        NintendoModel::NsoN64,
        Transport::Bluetooth,
        &simple,
        &mut StickCalibration::default(),
        &mut RawStickFilter::default(),
    )
    .expect("N64 simple");
    assert!(n64_s.state.left_y < 0 && n64_s.state.right_x == 0 && n64_s.state.right_y == 0);
}

#[test]
fn parses_spi_calibration_and_normalizes_axes() {
    let mut cal = StickCalibration::default();
    let mut user = subcmd_reply(SUBCMD_SPI_READ, 0x90);
    user[15..19].copy_from_slice(&SPI_USER_CAL_ADDR.to_le_bytes());
    user[19] = 0x18;
    // Left stick user cal (order: max, center, min).
    user[20..22].copy_from_slice(&[0xB2, 0xA1]);
    pack_12(&mut user[22..25], 1600, 1500);
    pack_12(&mut user[25..28], 2000, 2100);
    pack_12(&mut user[28..31], 1400, 1550);
    // Right stick absent initially.
    user[31..33].copy_from_slice(&[0xFF, 0xFF]);
    assert!(parse_spi_calibration_reply(&user, &mut cal));
    assert!(cal.user_loaded[0] && !cal.user_loaded[1] && !cal.both_user_loaded());
    assert_eq!((cal.full[0][0].center, cal.full[0][1].center), (2000, 2100));
    assert_eq!(cal.full[0][0].min_extent, -980); // 1400 * 7 / 10
    assert_eq!(cal.full[0][0].max_extent, 1120); // 1600 * 7 / 10

    // Factory SPI reply with VALID distinct left-stick cal: user cal must win for left, factory loads right.
    let mut fac = subcmd_reply(SUBCMD_SPI_READ, 0x90);
    fac[15..19].copy_from_slice(&SPI_FACTORY_CAL_ADDR.to_le_bytes());
    fac[19] = 0x12;
    pack_12(&mut fac[20..23], 1500, 1500);
    pack_12(&mut fac[23..26], 1888, 1999);
    pack_12(&mut fac[26..29], 1500, 1500);
    // Right stick factory cal (order: center, min, max).
    pack_12(&mut fac[29..32], 2020, 2030);
    pack_12(&mut fac[32..35], 1200, 1300);
    pack_12(&mut fac[35..38], 1400, 1500);
    assert!(parse_spi_calibration_reply(&fac, &mut cal));
    assert_eq!((cal.full[0][0].center, cal.full[0][1].center), (2000, 2100));
    assert_eq!((cal.full[1][0].center, cal.full[1][1].center), (2020, 2030));
    assert_eq!(cal.full[1][0].min_extent, -840); // 1200 * 7 / 10
    assert_eq!(cal.full[1][0].max_extent, 980); // 1400 * 7 / 10

    // Factory left loads when user left is absent; user right sets both_user_loaded.
    let mut cal2 = StickCalibration::default();
    assert!(parse_spi_calibration_reply(&fac, &mut cal2));
    assert_eq!(cal2.full[0][0].center, 1888);
    user[31..33].copy_from_slice(&[0xB2, 0xA1]);
    pack_12(&mut user[33..36], 2050, 2060);
    pack_12(&mut user[36..39], 1300, 1350);
    pack_12(&mut user[39..42], 1450, 1550);
    assert!(parse_spi_calibration_reply(&user, &mut cal2));
    assert!(cal2.both_user_loaded());
    assert_eq!(
        (cal2.full[1][0].center, cal2.full[1][1].center),
        (2050, 2060)
    );

    // Rejections: 0x000, 0xFFF, out-of-range, truncated, bad length byte, NACK.
    assert!(AxisCal::from_12bit(0, 100, 100).is_none());
    assert!(AxisCal::from_12bit(0xFFF, 100, 100).is_none());
    assert!(AxisCal::from_12bit(2048, 0xFFF, 100).is_none());
    assert!(AxisCal::from_12bit(2048, 100, 0xFFF).is_none());
    assert!(AxisCal::from_12bit(100, 200, 100).is_none());
    assert!(AxisCal::from_12bit(4000, 100, 200).is_none());
    let mut bad_len = fac;
    bad_len[19] = 40;
    assert!(!parse_spi_calibration_reply(&bad_len, &mut cal));
    fac[29..38].fill(0xFF);
    assert!(!parse_spi_calibration_reply(&fac, &mut cal));
    assert!(!parse_spi_calibration_reply(&user[..10], &mut cal));
    let mut nack = user;
    nack[13] = 0x00;
    assert!(!parse_spi_calibration_reply(&nack, &mut cal));

    // 70% floor `.max(1)`, dynamic expansion, and no-`i32::MIN` clamping.
    let mut tiny = AxisCal::from_12bit(2048, 1, 1).expect("tiny valid");
    assert_eq!((tiny.min_extent, tiny.max_extent), (-1, 1));
    assert_eq!(tiny.normalize(3048), i32::MAX);
    assert_eq!(tiny.max_extent, 1000);
    assert_eq!(tiny.normalize(2548), i32::MAX / 2);
    assert_eq!(tiny.normalize(0), -i32::MAX);
    assert_eq!(tiny.normalize(0xFFF), i32::MAX);

    let mut info = subcmd_reply(SUBCMD_DEVICE_INFO, 0x82);
    info[17] = 0x02;
    assert_eq!(parse_device_info_reply(&info), Some(0x02));
    assert_eq!(parse_device_info_reply(&[]), None);
    assert_eq!(
        parse_device_info_reply(&[REPORT_IN_USB_REPLY, USB_CMD_HANDSHAKE]),
        None
    );
    assert_eq!(parse_device_info_reply(&[REPORT_IN_SIMPLE; 12]), None);
    assert_eq!(parse_device_info_reply(&info[..17]), None);
}

#[test]
fn filters_raw_stick_jitter_separately_for_full_and_simple() {
    let mut f = RawStickFilter::default();
    assert_eq!(
        (
            f.filter_full(0, 2048),
            f.filter_full(0, 2051),
            f.filter_full(0, 2052)
        ),
        (2048, 2048, 2052)
    );
    assert_eq!(f.filter_full(1, 1000), 1000); // Independent axis slot.
    assert_eq!(f.filter_full(4, 1234), 1234); // Out-of-range passthrough.
    assert_eq!(
        (
            f.filter_simple(0, 32768),
            f.filter_simple(0, 32768 + 48),
            f.filter_simple(0, 32768 + 64)
        ),
        (32768, 32768, 32768 + 64)
    );
    // `full[0]` stays isolated from `simple[0]` even across bit-width switches.
    assert_eq!(f.filter_full(0, 2052), 2052);

    // End-to-end `0x30` and `0x3F` jitter suppression.
    let (mut cal, mut jit) = (StickCalibration::default(), RawStickFilter::default());
    let mut full = [0u8; 49];
    full[0] = REPORT_IN_FULL;
    pack_12(&mut full[6..9], 2048, 2048);
    let f0 = parse_input_report(
        NintendoModel::SwitchPro,
        Transport::Usb,
        &full,
        &mut cal,
        &mut jit,
    )
    .expect("0x30 base");
    pack_12(&mut full[6..9], 2051, 2045);
    let f1 = parse_input_report(
        NintendoModel::SwitchPro,
        Transport::Usb,
        &full,
        &mut cal,
        &mut jit,
    )
    .expect("0x30 wobble");
    assert_eq!(
        (f0.state.left_x, f0.state.left_y),
        (f1.state.left_x, f1.state.left_y)
    );
    pack_12(&mut full[6..9], 2052, 2048);
    let f2 = parse_input_report(
        NintendoModel::SwitchPro,
        Transport::Usb,
        &full,
        &mut cal,
        &mut jit,
    )
    .expect("0x30 move");
    assert_ne!(f2.state.left_x, f0.state.left_x);

    let mut simple = [0u8; 12];
    simple[0] = REPORT_IN_SIMPLE;
    simple[4..6].copy_from_slice(&32768u16.to_le_bytes());
    simple[6..8].copy_from_slice(&32768u16.to_le_bytes());
    let s0 = parse_input_report(
        NintendoModel::SwitchPro,
        Transport::Bluetooth,
        &simple,
        &mut cal,
        &mut jit,
    )
    .expect("0x3F base");
    simple[4..6].copy_from_slice(&(32768u16 + 32).to_le_bytes());
    simple[6..8].copy_from_slice(&(32768u16 - 32).to_le_bytes());
    let s1 = parse_input_report(
        NintendoModel::SwitchPro,
        Transport::Bluetooth,
        &simple,
        &mut cal,
        &mut jit,
    )
    .expect("0x3F wobble");
    assert_eq!(
        (s0.state.left_x, s0.state.left_y),
        (s1.state.left_x, s1.state.left_y)
    );
    simple[4..6].copy_from_slice(&(32768u16 + 64).to_le_bytes());
    let s2 = parse_input_report(
        NintendoModel::SwitchPro,
        Transport::Bluetooth,
        &simple,
        &mut cal,
        &mut jit,
    )
    .expect("0x3F move");
    assert_ne!(s2.state.left_x, s0.state.left_x);
}

#[test]
fn drives_usb_init_machine_retries_timeouts_and_skips() {
    let t0 = Instant::now();
    assert_eq!(UsbInitMachine::new_passive().next_deadline(), None);

    // Peek aborts on `0x30`, does NOT abort on `0x3F`.
    let mut peek_full = UsbInitMachine::new_usb(t0);
    peek_full.on_packet(&[REPORT_IN_FULL; 49], t0);
    assert_eq!(peek_full.next_deadline(), None);
    let mut peek_simple = UsbInitMachine::new_usb(t0);
    peek_simple.on_packet(&[REPORT_IN_SIMPLE; 12], t0);
    assert!(peek_simple.next_deadline().is_some());

    // Happy path with late-SPI-ACK rejection and NACK/wrong-subcmd non-advancement.
    let mut m = UsbInitMachine::new_usb(t0);
    let t4 = advance_to_subcmd(&mut m, t0, 2);
    assert_eq!(
        m.poll_due(t4, false),
        Some(UsbInitAction::Subcmd {
            subcmd: SUBCMD_SPI_READ,
            args: &[0x3D, 0x60, 0x00, 0x00, 0x12]
        })
    );
    let mut late = subcmd_reply(SUBCMD_SPI_READ, 0x80);
    late[15..19].copy_from_slice(&SPI_USER_CAL_ADDR.to_le_bytes());
    m.on_packet(&late, t4);
    m.on_packet(&subcmd_reply(SUBCMD_SPI_READ, 0x00), t4); // NACK
    m.on_packet(&subcmd_reply(SUBCMD_DEVICE_INFO, 0x80), t4); // wrong subcmd
    assert_eq!(m.poll_due(t4 + PACE_DELAY, false), None);
    let mut fac_ack = subcmd_reply(SUBCMD_SPI_READ, 0x80);
    fac_ack[15..19].copy_from_slice(&SPI_FACTORY_CAL_ADDR.to_le_bytes());
    m.on_packet(&fac_ack, t4);
    let t5 = t4 + PACE_DELAY;
    assert_eq!(
        m.poll_due(t5, false),
        Some(UsbInitAction::Subcmd {
            subcmd: SUBCMD_ENABLE_VIBRATION,
            args: &[0x01]
        })
    );
    m.on_packet(&subcmd_reply(SUBCMD_ENABLE_VIBRATION, 0x80), t5);
    assert!(m.vibration_enabled());
    let t6 = t5 + PACE_DELAY;
    assert_eq!(
        m.poll_due(t6, false),
        Some(UsbInitAction::Subcmd {
            subcmd: SUBCMD_SET_INPUT_MODE,
            args: &[REPORT_IN_FULL]
        })
    );
    m.on_packet(&subcmd_reply(SUBCMD_SET_INPUT_MODE, 0x80), t6);
    let t7 = t6 + PACE_DELAY;
    assert_eq!(
        m.poll_due(t7, false),
        Some(UsbInitAction::Subcmd {
            subcmd: SUBCMD_PLAYER_LED,
            args: &[0x01]
        })
    );
    m.on_packet(&subcmd_reply(SUBCMD_PLAYER_LED, 0x80), t7);
    assert_eq!(m.next_deadline(), None);

    // Public-API skip factory SPI when both_user_cal is true.
    let mut skip = UsbInitMachine::new_usb(t0);
    let ts = advance_to_subcmd(&mut skip, t0, 2);
    assert_eq!(
        skip.poll_due(ts, true),
        Some(UsbInitAction::Subcmd {
            subcmd: SUBCMD_ENABLE_VIBRATION,
            args: &[0x01]
        })
    );

    // Subcommand retry + exhaustion advances instead of aborting; PLAYER_LED (0 retries) finishes.
    let mut to = UsbInitMachine::new_usb(t0);
    let tv = advance_to_subcmd(&mut to, t0, 3);
    assert_eq!(
        to.poll_due(tv, false),
        Some(UsbInitAction::Subcmd {
            subcmd: SUBCMD_ENABLE_VIBRATION,
            args: &[0x01]
        })
    );
    assert_eq!(
        to.poll_due(tv + ACK_TIMEOUT, false),
        Some(UsbInitAction::Subcmd {
            subcmd: SUBCMD_ENABLE_VIBRATION,
            args: &[0x01]
        })
    );
    assert_eq!(to.poll_due(tv + ACK_TIMEOUT * 2, false), None);
    assert!(!to.vibration_enabled());
    let t_mode = tv + ACK_TIMEOUT * 2 + PACE_DELAY;
    assert_eq!(
        to.poll_due(t_mode, false),
        Some(UsbInitAction::Subcmd {
            subcmd: SUBCMD_SET_INPUT_MODE,
            args: &[REPORT_IN_FULL]
        })
    );
    to.on_packet(&subcmd_reply(SUBCMD_SET_INPUT_MODE, 0x80), t_mode);
    let t_led = t_mode + PACE_DELAY;
    assert_eq!(
        to.poll_due(t_led, false),
        Some(UsbInitAction::Subcmd {
            subcmd: SUBCMD_PLAYER_LED,
            args: &[0x01]
        })
    );
    assert_eq!(to.poll_due(t_led + ACK_TIMEOUT, false), None);
    assert_eq!(to.next_deadline(), None);

    // Unresponsive/clone pad exhausts handshake retry and finishes cleanly.
    let mut silent = UsbInitMachine::new_usb(t0);
    assert_eq!(
        silent.poll_due(t0 + PEEK_TIMEOUT, false),
        Some(UsbInitAction::UsbCmd(USB_CMD_HANDSHAKE))
    );
    assert_eq!(
        silent.poll_due(t0 + PEEK_TIMEOUT + ACK_TIMEOUT, false),
        Some(UsbInitAction::UsbCmd(USB_CMD_HANDSHAKE))
    );
    assert_eq!(
        silent.poll_due(t0 + PEEK_TIMEOUT + ACK_TIMEOUT * 2, false),
        None
    );
    assert_eq!(silent.next_deadline(), None);
}

#[test]
fn encodes_outputs_zero_alloc_and_bounds_checked() {
    let mut usb = [0xAAu8; 64];
    assert_eq!(encode_usb_proprietary_into(&mut usb, USB_CMD_HANDSHAKE), 64);
    assert_eq!(&usb[..2], &[0x80, 0x02]);
    assert!(usb[2..].iter().all(|&b| b == 0));
    assert_eq!(encode_usb_proprietary_into(&mut usb, USB_CMD_CLEAR_USB), 64);
    assert_eq!(&usb[..2], &[0x80, 0x05]);
    let mut short_usb = [0x55u8; 1];
    assert_eq!(
        encode_usb_proprietary_into(&mut short_usb, USB_CMD_HANDSHAKE),
        0
    );
    assert_eq!(short_usb, [0x55]);

    let mut bt = [0xAAu8; 49];
    assert_eq!(
        encode_rumble_into(&mut bt, NintendoModel::SwitchPro, 0, 0, 0x13),
        49
    );
    assert_eq!(bt[1], 0x03);
    assert_eq!(&bt[2..6], &[0x00, 0x01, 0x40, 0x40]);
    assert_eq!(&bt[6..10], &[0x00, 0x01, 0x40, 0x40]);
    assert!(bt[10..].iter().all(|&b| b == 0));
    encode_rumble_into(&mut bt, NintendoModel::NsoN64, 0, 0, 3);
    assert_eq!(&bt[2..6], &[0x00, 0x00, 0x01, 0x40]);
    assert_eq!(&bt[6..10], &[0x00, 0x00, 0x01, 0x40]);
    // Asymmetric + odd LF index (`RUMBLE_THRESHOLDS[1] == 514`, `weak == 0`).
    encode_rumble_into(&mut bt, NintendoModel::SwitchPro, 514, 0, 0x27);
    assert_eq!(&bt[0..6], &[0x10, 0x07, 0x74, 0x00, 0xBD, 0x40]);
    assert_eq!(&bt[6..10], &[0x74, 0x00, 0xBD, 0x40]);
    let mut short_rumble = [0x55u8; 9];
    assert_eq!(
        encode_rumble_into(&mut short_rumble, NintendoModel::SwitchPro, 0, 0, 0),
        0
    );
    assert_eq!(short_rumble, [0x55; 9]);

    encode_subcommand_into(
        &mut bt,
        NintendoModel::NsoN64,
        SUBCMD_ENABLE_VIBRATION,
        &[0x01],
        0x15,
    );
    assert_eq!((bt[0], bt[1], bt[10], bt[11]), (0x01, 0x05, 0x48, 0x01));
    assert_eq!(&bt[2..6], &[0x00, 0x00, 0x01, 0x40]);
    assert_eq!(&bt[6..10], &[0x00, 0x00, 0x01, 0x40]);
    let mut short_sub = [0x55u8; 11];
    assert_eq!(
        encode_subcommand_into(
            &mut short_sub,
            NintendoModel::SwitchPro,
            SUBCMD_ENABLE_VIBRATION,
            &[0x01],
            0
        ),
        0
    );
    assert_eq!(short_sub, [0x55; 11]);
}

#[test]
fn nintendo_session_handles_rumble_cooldown_lazy_enable_and_teardown() {
    let bt_info = HidDeviceInfo {
        vendor_id: NINTENDO_VENDOR_ID,
        product_id: SWITCH_PRO_PID,
        usage_page: 0x01,
        usage: 0x05,
        input_report_len: 362,
        output_report_len: 49,
    };
    let mut bt = open_session(bt_info, r"\\?\hid#bth_vid&0002057e").expect("bt session");
    assert!(!bt.needs_write_for_init);
    assert_eq!(bt.input.next_deadline(), None);

    // Failed lazy enable returns early without sending a second rumble write.
    let mut sink = MockSink::default();
    sink.set_fail_all(true);
    assert!(!bt.output.write_rumble(&mut sink, 0x8000, 0x8000));
    assert!(sink.writes.is_empty());

    // Succeeding lazy enable sends 0x48 0x01 + 0x10; cooldown suppresses second non-zero pulse.
    sink.set_fail_all(false);
    assert!(bt.output.write_rumble(&mut sink, 0x8000, 0x8000));
    assert_eq!(sink.writes.len(), 2);
    assert_eq!(
        (sink.writes[0][0], sink.writes[0][10]),
        (0x01, SUBCMD_ENABLE_VIBRATION)
    );
    assert_eq!(sink.writes[1][0], 0x10);
    assert!(bt.output.write_rumble(&mut sink, 0xFFFF, 0xFFFF));
    assert_eq!(sink.writes.len(), 2);

    // Failed stop keeps rumble_active = true and short-circuits; succeeding stop sends 2x neutral.
    sink.set_fail_all(true);
    assert!(!bt.output.write_rumble(&mut sink, 0, 0));
    sink.set_fail_all(false);
    assert!(bt.output.write_rumble(&mut sink, 0, 0));
    assert_eq!(sink.writes.len(), 4);
    assert_eq!(&sink.writes[2][2..6], &[0x00, 0x01, 0x40, 0x40]);
    assert_eq!(&sink.writes[3][2..6], &[0x00, 0x01, 0x40, 0x40]);
    // Stop also clears cooldown so an immediate restart fires.
    assert!(bt.output.write_rumble(&mut sink, 0x4000, 0x4000));
    assert_eq!(sink.writes.len(), 5);
    // BT teardown never sends USB 0x80 0x05.
    bt.output.teardown(&mut sink);
    assert!(sink.writes.iter().all(|w| w[0] != REPORT_OUT_USB_CMD));

    // USB: `disable_init()` zeroes deadline; successful FORCE_USB enables `0x80 0x05` teardown.
    let usb_info = HidDeviceInfo {
        input_report_len: 64,
        output_report_len: 64,
        ..bt_info
    };
    let mut usb_disabled = open_session(usb_info, r"\\?\hid#vid_057e&pid_2009").expect("usb");
    assert!(usb_disabled.needs_write_for_init && usb_disabled.input.next_deadline().is_some());
    usb_disabled.input.disable_init();
    assert_eq!(usb_disabled.input.next_deadline(), None);
    let mut usb_sink = MockSink::default();
    usb_disabled.output.teardown(&mut usb_sink);
    assert!(usb_sink.writes.is_empty());

    let mut usb = open_session(usb_info, r"\\?\hid#vid_057e&pid_2009").expect("usb active");
    let t0 = usb.input.next_deadline().expect("peek deadline");
    usb.input.poll_init(t0, &mut usb_sink);
    assert_eq!(&usb_sink.writes[0][..2], &[0x80, USB_CMD_HANDSHAKE]);
    usb.input
        .on_packet(&[REPORT_IN_USB_REPLY, USB_CMD_HANDSHAKE], t0);
    usb.input.poll_init(t0, &mut usb_sink);
    assert_eq!(&usb_sink.writes[1][..2], &[0x80, USB_CMD_FORCE_USB]);
    usb.output.teardown(&mut usb_sink);
    assert_eq!(
        &usb_sink.writes.last().expect("clear usb")[..2],
        &[0x80, USB_CMD_CLEAR_USB]
    );
}
