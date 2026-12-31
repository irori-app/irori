use std::time::Instant;

use super::init::{
    InitStep, UsbInitAction, UsbInitMachine, ACK_TIMEOUT, FORCE_USB_DELAY, PACE_DELAY, PEEK_TIMEOUT,
};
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
    assert_eq!(m.poll_due(t1, false), Some(UsbInitAction::Handshake));
    m.on_packet(&[REPORT_IN_USB_REPLY, USB_CMD_HANDSHAKE], t1);
    assert_eq!(m.poll_due(t1, false), Some(UsbInitAction::ForceUsb));
    let mut t = t1 + FORCE_USB_DELAY;
    for step in &InitStep::ALL[..target_idx] {
        let (subcmd, args, _) = step.spec();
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

#[test]
fn identifies_refines_collections_and_transport() {
    for (pid, expected, expected_name, expected_rumble) in [
        (SWITCH_PRO_PID, NintendoModel::SwitchPro, "Nintendo Switch Pro Controller", true),
        (CHARGING_GRIP_PID, NintendoModel::SwitchPro, "Nintendo Switch Charging Grip", true),
        (JOYCON_LEFT_PID, NintendoModel::JoyConLeft, "Nintendo Switch Joy-Con (L)", true),
        (JOYCON_RIGHT_PID, NintendoModel::JoyConRight, "Nintendo Switch Joy-Con (R)", true),
        (NSO_SNES_PID, NintendoModel::NsoSnes, "Nintendo SNES Controller", false),
        (NSO_N64_PID, NintendoModel::NsoN64, "Nintendo N64 Controller", true),
        (NSO_GENESIS_PID, NintendoModel::NsoGenesis, "Nintendo Genesis Controller", false),
    ] {
        assert_eq!(identify_model(NINTENDO_VENDOR_ID, pid), Some(expected));
        assert_eq!(NintendoModel::from_u8(expected.to_u8()), Some(expected));
        assert!(is_nintendo_vid_pid(NINTENDO_VENDOR_ID, pid));
        assert_eq!(default_name(pid), expected_name);
        assert_eq!(expected.supports_rumble(), expected_rumble);
    }
    assert_eq!(NintendoModel::from_u8(6), None);
    assert_eq!(identify_model(NINTENDO_VENDOR_ID, 0x2069), None);
    assert_eq!(identify_model(0x054C, SWITCH_PRO_PID), None);
    assert!(!is_nintendo_vid_pid(NINTENDO_VENDOR_ID, 0x2069));
    assert!(!is_nintendo_vid_pid(0x054C, SWITCH_PRO_PID));
    assert_eq!(default_name(0x2069), "Nintendo Controller");

    assert_eq!(
        refine_model_from_device_info(CHARGING_GRIP_PID, 0x01),
        ModelRefinement::Matched(NintendoModel::JoyConLeft)
    );
    assert_eq!(
        refine_model_from_device_info(CHARGING_GRIP_PID, 0x02),
        ModelRefinement::Matched(NintendoModel::JoyConRight)
    );
    assert_eq!(
        refine_model_from_device_info(CHARGING_GRIP_PID, 0x03),
        ModelRefinement::Matched(NintendoModel::SwitchPro)
    );
    assert_eq!(
        refine_model_from_device_info(CHARGING_GRIP_PID, 0xFF),
        ModelRefinement::UnrecognizedDevType
    );
    assert_eq!(
        refine_model_from_device_info(NSO_SNES_PID, 0x0B),
        ModelRefinement::Matched(NintendoModel::NsoSnes)
    );
    assert_eq!(
        refine_model_from_device_info(NSO_SNES_PID, 0x0D),
        ModelRefinement::Matched(NintendoModel::NsoGenesis)
    );
    assert_eq!(
        refine_model_from_device_info(NSO_SNES_PID, 0xFF),
        ModelRefinement::UnrecognizedDevType
    );
    assert_eq!(
        refine_model_from_device_info(NSO_N64_PID, 0x03),
        ModelRefinement::Matched(NintendoModel::NsoN64)
    );
    assert_eq!(
        refine_model_from_device_info(SWITCH_PRO_PID, 0x01),
        ModelRefinement::Unchanged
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
        (0x80, Transport::Usb, PowerInfo::Charged), // USB transport without bit 0x01
        (0x81, Transport::Bluetooth, PowerInfo::Charged),
        (0x80, Transport::Bluetooth, PowerInfo::Discharging(100)),
        (0x60, Transport::Bluetooth, PowerInfo::Discharging(75)),
        (0x40, Transport::Bluetooth, PowerInfo::Discharging(50)),
        (0x20, Transport::Bluetooth, PowerInfo::Discharging(25)),
        (0x00, Transport::Bluetooth, PowerInfo::Discharging(0)),
        (0x10, Transport::Bluetooth, PowerInfo::Charging(0)),
        (0xE0, Transport::Bluetooth, PowerInfo::Discharging(100)),
        (0x00, Transport::Usb, PowerInfo::Wired), // USB transport without bit 0x01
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
            Some(expected),
            "bat=0x{bat:02X} transport={transport:?}"
        );
    }

    // Verify 0x30 vs 0x3F LTHUMB (0x08 vs 0x04) and RTHUMB (0x04 vs 0x08) bit swap.
    full[3] = 0x00;
    full[4] = 0x04; // RTHUMB in 0x30
    full[5] = 0x00;
    let p_rthumb = parse_input_report(
        NintendoModel::SwitchPro,
        Transport::Bluetooth,
        &full,
        &mut cal,
        &mut jitter,
    )
    .expect("0x30 RTHUMB");
    assert_eq!(p_rthumb.state.buttons, BTN_BIT_RTHUMB);
    full[4] = 0x08; // LTHUMB in 0x30
    let p_lthumb = parse_input_report(
        NintendoModel::SwitchPro,
        Transport::Bluetooth,
        &full,
        &mut cal,
        &mut jitter,
    )
    .expect("0x30 LTHUMB");
    assert_eq!(p_lthumb.state.buttons, BTN_BIT_LTHUMB);

    let mut simple = [0u8; 12];
    simple[0] = REPORT_IN_SIMPLE;
    simple[1] = 0x02 | 0x40;
    simple[2] = 0x04 | 0x10 | 0x80; // LTHUMB + MODE + alternate ZR bit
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
        BTN_BIT_EAST | BTN_BIT_LTHUMB | BTN_BIT_MODE | BTN_BIT_DPAD_DOWN | BTN_BIT_DPAD_LEFT
    );
    simple[1] = 0x80; // primary ZR bit
    simple[2] = 0x08; // RTHUMB in 0x3F
    simple[3] = 8; // neutral hat dpad
    let ps2 = parse_input_report(
        NintendoModel::SwitchPro,
        Transport::Bluetooth,
        &simple,
        &mut cal,
        &mut jitter,
    )
    .expect("0x3F primary ZR");
    assert_eq!(ps2.state.buttons, BTN_BIT_RTHUMB);
    assert_eq!(
        (ps2.state.left_trigger, ps2.state.right_trigger),
        (0, i32::MAX)
    );
}

#[test]
fn parses_joycon_and_classic_reports() {
    // Joy-Con Left `0x30` cardinal deflections verify 90 deg CCW `(-ny, -nx)` axis swap.
    let mut jcl = [0u8; 49];
    jcl[0] = REPORT_IN_FULL;
    jcl[4] = 0x01 | 0x08 | 0x20; // FULL_JCL_B1
    jcl[5] = 0x01 | 0x02 | 0x04 | 0x08 | 0x10 | 0x20; // All rotated face + rail buttons
    pack_12(&mut jcl[6..9], 3000, 2048); // pure +X -> (0, -)
    let pj_x = parse_input_report(
        NintendoModel::JoyConLeft,
        Transport::Bluetooth,
        &jcl,
        &mut StickCalibration::default(),
        &mut RawStickFilter::default(),
    )
    .expect("JC-L +X");
    assert_eq!(pj_x.state.left_x, 0);
    assert!(pj_x.state.left_y < 0);
    assert_eq!(
        (pj_x.state.right_x, pj_x.state.right_y, pj_x.state.left_trigger, pj_x.state.right_trigger),
        (0, 0, 0, 0)
    );
    assert_eq!(
        pj_x.state.buttons,
        BTN_BIT_SOUTH
            | BTN_BIT_EAST
            | BTN_BIT_WEST
            | BTN_BIT_NORTH
            | BTN_BIT_LT
            | BTN_BIT_RT
            | BTN_BIT_START
            | BTN_BIT_LTHUMB
            | BTN_BIT_MODE
    );
    pack_12(&mut jcl[6..9], 2048, 3000); // pure +Y -> (-, 0)
    let pj_y = parse_input_report(
        NintendoModel::JoyConLeft,
        Transport::Bluetooth,
        &jcl,
        &mut StickCalibration::default(),
        &mut RawStickFilter::default(),
    )
    .expect("JC-L +Y");
    assert!(pj_y.state.left_x < 0);
    assert_eq!(pj_y.state.left_y, 0);

    // Joy-Con Right `0x30` cardinal deflections verify 90 deg CW `(ny, nx)` axis swap.
    let mut jcr = [0u8; 49];
    jcr[0] = REPORT_IN_FULL;
    jcr[3] = 0x08 | 0x10;
    jcr[4] = 0x02 | 0x04 | 0x10;
    pack_12(&mut jcr[9..12], 1000, 2048); // pure -X -> (0, -)
    let pjr_x = parse_input_report(
        NintendoModel::JoyConRight,
        Transport::Bluetooth,
        &jcr,
        &mut StickCalibration::default(),
        &mut RawStickFilter::default(),
    )
    .expect("JC-R -X");
    assert_eq!(pjr_x.state.left_x, 0);
    assert!(pjr_x.state.left_y < 0);
    assert_eq!(
        (pjr_x.state.right_x, pjr_x.state.right_y, pjr_x.state.left_trigger, pjr_x.state.right_trigger),
        (0, 0, 0, 0)
    );
    assert_eq!(
        pjr_x.state.buttons,
        BTN_BIT_SOUTH | BTN_BIT_RT | BTN_BIT_START | BTN_BIT_LTHUMB | BTN_BIT_MODE
    );
    pack_12(&mut jcr[9..12], 2048, 3000); // pure +Y -> (+, 0)
    let pjr_y = parse_input_report(
        NintendoModel::JoyConRight,
        Transport::Bluetooth,
        &jcr,
        &mut StickCalibration::default(),
        &mut RawStickFilter::default(),
    )
    .expect("JC-R +Y");
    assert!(pjr_y.state.left_x > 0);
    assert_eq!(pjr_y.state.left_y, 0);

    // Joy-Con `0x3F` hat-to-stick and both left/right simple button tables.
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
        s[1] = 0x01; // SIMPLE_FACE South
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
            BTN_BIT_SOUTH | BTN_BIT_START | BTN_BIT_LTHUMB | BTN_BIT_MODE
        );
    }
    let mut jcr_s = [0u8; 12];
    jcr_s[0] = REPORT_IN_SIMPLE;
    jcr_s[1] = 0x02 | 0x20; // SIMPLE_FACE East + RT
    jcr_s[2] = 0x02 | 0x08 | 0x10; // SIMPLE_JCR_B1
    jcr_s[3] = 8;
    let pjr_s = parse_input_report(
        NintendoModel::JoyConRight,
        Transport::Bluetooth,
        &jcr_s,
        &mut StickCalibration::default(),
        &mut RawStickFilter::default(),
    )
    .expect("JC-R simple");
    assert_eq!(
        pjr_s.state.buttons,
        BTN_BIT_EAST | BTN_BIT_RT | BTN_BIT_START | BTN_BIT_LTHUMB | BTN_BIT_MODE
    );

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
            (pf.state.left_x, pf.state.left_y, pf.state.right_x, pf.state.right_y),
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
            (ps.state.left_x, ps.state.left_y, ps.state.right_x, ps.state.right_y),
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
    assert_eq!(
        cal.apply_spi_reply(&user),
        SpiCalParseResult::Loaded {
            left: true,
            right: false,
            any_rejected: false
        }
    );
    assert!(cal.user_loaded[0] && !cal.user_loaded[1] && !cal.both_user_loaded());
    assert_eq!((cal.full[0][0].center, cal.full[0][1].center), (2000, 2100));
    assert_eq!(cal.full[0][0].min_extent, -980); // 1400 * 7 / 10
    assert_eq!(cal.full[0][0].max_extent, 1120); // 1600 * 7 / 10

    // Factory SPI reply: user cal wins for left, factory loads right.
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
    assert_eq!(
        cal.apply_spi_reply(&fac),
        SpiCalParseResult::Loaded {
            left: false,
            right: true,
            any_rejected: false
        }
    );
    assert_eq!((cal.full[0][0].center, cal.full[0][1].center), (2000, 2100));
    assert_eq!((cal.full[1][0].center, cal.full[1][1].center), (2020, 2030));
    assert_eq!(cal.full[1][0].min_extent, -840);
    assert_eq!(cal.full[1][0].max_extent, 980);

    // Absent user cal is distinguished from malformed / NACK.
    let mut absent = subcmd_reply(SUBCMD_SPI_READ, 0x90);
    absent[15..19].copy_from_slice(&SPI_USER_CAL_ADDR.to_le_bytes());
    absent[19] = 0x18;
    absent[20..44].fill(0xFF);
    assert_eq!(
        StickCalibration::default().apply_spi_reply(&absent),
        SpiCalParseResult::UserAbsent
    );
    // User magic followed by invalid 0xFF data returns Malformed and does not set user_loaded.
    let mut bad_user = absent;
    bad_user[20..22].copy_from_slice(&[0xB2, 0xA1]);
    let mut bad_cal = StickCalibration::default();
    assert_eq!(
        bad_cal.apply_spi_reply(&bad_user),
        SpiCalParseResult::Malformed
    );
    assert!(!bad_cal.user_loaded[0]);

    // Boundary lengths, unknown SPI address, NACK, and partial reject.
    assert_eq!(
        cal.apply_spi_reply(&user[..19]),
        SpiCalParseResult::Malformed
    );
    // Length byte claims 24 bytes starting at offset 20, exceeding the 30-byte slice.
    assert_eq!(
        cal.apply_spi_reply(&user[..30]),
        SpiCalParseResult::Malformed
    );
    // Right-stick-only user cal wins over factory while factory fills the left stick.
    let mut r_user = subcmd_reply(SUBCMD_SPI_READ, 0x90);
    r_user[15..19].copy_from_slice(&SPI_USER_CAL_ADDR.to_le_bytes());
    r_user[19] = 0x18;
    r_user[20..22].fill(0xFF);
    r_user[31..33].copy_from_slice(&[0xB2, 0xA1]);
    pack_12(&mut r_user[33..36], 2100, 2110);
    pack_12(&mut r_user[36..39], 1300, 1350);
    pack_12(&mut r_user[39..42], 1400, 1450);
    let mut r_cal = StickCalibration::default();
    assert_eq!(
        r_cal.apply_spi_reply(&r_user),
        SpiCalParseResult::Loaded {
            left: false,
            right: true,
            any_rejected: false
        }
    );
    assert_eq!(
        r_cal.apply_spi_reply(&fac),
        SpiCalParseResult::Loaded {
            left: true,
            right: false,
            any_rejected: false
        }
    );
    assert_eq!((r_cal.full[0][0].center, r_cal.full[1][0].center), (1888, 2100));
    let mut short_user = user;
    short_user[19] = 21;
    assert_eq!(
        cal.apply_spi_reply(&short_user),
        SpiCalParseResult::Malformed
    );
    let mut short_fac = fac;
    short_fac[19] = 17;
    assert_eq!(
        cal.apply_spi_reply(&short_fac),
        SpiCalParseResult::Malformed
    );
    let mut unknown_addr = fac;
    unknown_addr[15..19].copy_from_slice(&0x1234u32.to_le_bytes());
    assert_eq!(
        cal.apply_spi_reply(&unknown_addr),
        SpiCalParseResult::Malformed
    );
    let mut nack = user;
    nack[13] = 0x00;
    assert_eq!(
        cal.apply_spi_reply(&nack),
        SpiCalParseResult::Nack
    );
    assert_eq!(
        cal.apply_spi_reply(&subcmd_reply(SUBCMD_DEVICE_INFO, 0x82)),
        SpiCalParseResult::NotSpiReply
    );
    let mut partial = fac;
    partial[29..38].fill(0xFF);
    let mut partial_cal = StickCalibration::default();
    assert_eq!(
        partial_cal.apply_spi_reply(&partial),
        SpiCalParseResult::Loaded {
            left: true,
            right: false,
            any_rejected: true
        }
    );

    // AxisCal rejections (including zero-span), dynamic expansion on both sides, and clamping.
    assert!(AxisCal::from_12bit(0, 100, 100).is_none());
    assert!(AxisCal::from_12bit(0xFFF, 100, 100).is_none());
    assert!(AxisCal::from_12bit(2048, 0, 100).is_none());
    assert!(AxisCal::from_12bit(2048, 100, 0).is_none());
    assert!(AxisCal::from_12bit(2048, 0xFFF, 100).is_none());
    assert!(AxisCal::from_12bit(2048, 100, 0xFFF).is_none());
    assert!(AxisCal::from_12bit(100, 200, 100).is_none());
    assert!(AxisCal::from_12bit(4000, 100, 200).is_none());
    let mut tiny = AxisCal::from_12bit(2048, 1, 1).expect("tiny valid");
    assert_eq!((tiny.min_extent, tiny.max_extent), (-1, 1));
    assert_eq!(tiny.normalize(3048), i32::MAX);
    assert_eq!(tiny.max_extent, 1000);
    assert_eq!(tiny.normalize(2548), i32::MAX / 2);
    assert_eq!(tiny.normalize(0), -i32::MAX);
    assert_eq!(tiny.min_extent, -2048);
    assert_eq!(tiny.normalize(1024), -i32::MAX / 2);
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
    assert_eq!(f.filter_full(1, 1000), 1000);
    assert_eq!(f.filter_full(4, 1234), 1234);
    assert_eq!(
        (
            f.filter_simple(0, 32768),
            f.filter_simple(0, 32768 + 48),
            f.filter_simple(0, 32768 + 64)
        ),
        (32768, 32768, 32768 + 64)
    );
    // `2054` is within hysteresis (< 4) of `2052`, proving `full[0]` stayed isolated from `simple[0]`.
    assert_eq!(f.filter_full(0, 2054), 2052);
}

#[test]
fn drives_usb_init_machine_retries_timeouts_and_skips() {
    let t0 = Instant::now();
    assert_eq!(UsbInitMachine::new_passive().next_deadline(), None);

    // Early polls before deadline return None; empty/wrong replies are ignored.
    let mut early = UsbInitMachine::new_usb(t0);
    assert_eq!(early.poll_due(t0, false), None);
    early.on_packet(&[], t0);
    early.on_packet(&[REPORT_IN_SIMPLE; 12], t0);
    assert!(early.next_deadline().is_some());
    assert_eq!(
        early.poll_due(t0 + PEEK_TIMEOUT, false),
        Some(UsbInitAction::Handshake)
    );
    early.on_packet(&[REPORT_IN_USB_REPLY], t0 + PEEK_TIMEOUT);
    early.on_packet(&[REPORT_IN_USB_REPLY, USB_CMD_FORCE_USB], t0 + PEEK_TIMEOUT);
    // Retry handshake succeeds on the 2nd attempt.
    let th2 = t0 + PEEK_TIMEOUT + ACK_TIMEOUT;
    assert_eq!(early.poll_due(th2, false), Some(UsbInitAction::Handshake));
    early.on_packet(&[REPORT_IN_USB_REPLY, USB_CMD_HANDSHAKE], th2);
    assert_eq!(early.poll_due(th2, false), Some(UsbInitAction::ForceUsb));

    // Peek aborts on `0x30`.
    let mut peek_full = UsbInitMachine::new_usb(t0);
    peek_full.on_packet(&[REPORT_IN_FULL; 49], t0);
    assert_eq!(peek_full.next_deadline(), None);

    // Happy path with late/short SPI ACK rejection and NACK non-advancement.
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
    m.on_packet(&subcmd_reply(SUBCMD_SPI_READ, 0x80)[..15], t4); // truncated SPI addr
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

    // Skip factory SPI when both_user_cal is true.
    let mut skip = UsbInitMachine::new_usb(t0);
    let ts = advance_to_subcmd(&mut skip, t0, 2);
    assert_eq!(
        skip.poll_due(ts, true),
        Some(UsbInitAction::Subcmd {
            subcmd: SUBCMD_ENABLE_VIBRATION,
            args: &[0x01]
        })
    );

    // Subcommand retry + exhaustion advances; PLAYER_LED (0 retries) finishes.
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
    assert_eq!(
        to.poll_due(t_mode + ACK_TIMEOUT, false),
        Some(UsbInitAction::Subcmd {
            subcmd: SUBCMD_SET_INPUT_MODE,
            args: &[REPORT_IN_FULL]
        })
    );
    assert_eq!(to.poll_due(t_mode + ACK_TIMEOUT * 2, false), None);
    let t_led = t_mode + ACK_TIMEOUT * 2 + PACE_DELAY;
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
        Some(UsbInitAction::Handshake)
    );
    assert_eq!(
        silent.poll_due(t0 + PEEK_TIMEOUT + ACK_TIMEOUT, false),
        Some(UsbInitAction::Handshake)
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
    assert!(encode_usb_proprietary_into(&mut usb, USB_CMD_HANDSHAKE));
    assert_eq!(&usb[..2], &[0x80, 0x02]);
    assert!(usb[2..].iter().all(|&b| b == 0));
    assert!(encode_usb_proprietary_into(&mut usb, USB_CMD_CLEAR_USB));
    assert_eq!(&usb[..2], &[0x80, 0x05]);
    let mut short_usb = [0x55u8; 1];
    assert!(!encode_usb_proprietary_into(&mut short_usb, USB_CMD_HANDSHAKE));
    assert_eq!(short_usb, [0x55]);

    let mut bt = [0xAAu8; 49];
    assert!(encode_rumble_into(&mut bt, NintendoModel::SwitchPro, 0, 0, 0x13));
    assert_eq!(bt[1], 0x03);
    assert_eq!(&bt[2..6], &[0x00, 0x01, 0x40, 0x40]);
    assert_eq!(&bt[6..10], &[0x00, 0x01, 0x40, 0x40]);
    assert!(bt[10..].iter().all(|&b| b == 0));
    assert!(encode_rumble_into(&mut bt, NintendoModel::NsoN64, 0, 0, 3));
    assert_eq!(&bt[2..6], &[0x00, 0x00, 0x01, 0x40]);
    assert_eq!(&bt[6..10], &[0x00, 0x00, 0x01, 0x40]);

    // 320 Hz HF / 160 Hz LF: odd LF index (514 -> idx=1), non-zero weak (514 -> hf_amp=2).
    assert!(encode_rumble_into(&mut bt, NintendoModel::SwitchPro, 514, 514, 0x27));
    assert_eq!(&bt[0..6], &[0x10, 0x07, 0x00, 0x03, 0xC0, 0x40]);
    assert_eq!(&bt[6..10], &[0x00, 0x03, 0xC0, 0x40]);
    // Even LF index (775 -> idx=2, lf_hi=0x00, lf_byte=0x41) and max amplitude (idx=100).
    assert!(encode_rumble_into(&mut bt, NintendoModel::SwitchPro, 775, 0, 0));
    assert_eq!(&bt[2..6], &[0x00, 0x01, 0x40, 0x41]);
    assert!(encode_rumble_into(&mut bt, NintendoModel::SwitchPro, u16::MAX, u16::MAX, 0));
    assert_eq!(&bt[2..6], &[0x00, 0xC9, 0x40, 0x72]);

    let mut short_rumble = [0x55u8; 9];
    assert!(!encode_rumble_into(&mut short_rumble, NintendoModel::SwitchPro, 0, 0, 0));
    assert_eq!(short_rumble, [0x55; 9]);

    bt.fill(0xAA);
    assert!(encode_subcommand_into(
        &mut bt,
        NintendoModel::NsoN64,
        SUBCMD_ENABLE_VIBRATION,
        &[0x01],
        0x15,
    ));
    assert_eq!((bt[0], bt[1], bt[10], bt[11]), (0x01, 0x05, 0x48, 0x01));
    assert_eq!(&bt[2..6], &[0x00, 0x00, 0x01, 0x40]);
    assert_eq!(&bt[6..10], &[0x00, 0x00, 0x01, 0x40]);
    assert!(bt[12..].iter().all(|&b| b == 0));
    let mut short_sub = [0x55u8; 11];
    assert!(!encode_subcommand_into(
        &mut short_sub,
        NintendoModel::SwitchPro,
        SUBCMD_ENABLE_VIBRATION,
        &[0x01],
        0
    ));
    assert_eq!(short_sub, [0x55; 11]);
}
