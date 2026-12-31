use std::path::Path;

use irori_steam_controller::{
    MappedOutput, MouseDelta, SteamControllerConfig, TransportKind, VirtualPadState,
};

use super::SteamControllerDaemon;
use super::sysfs::{
    SteamHidDeviceInfo, SteamHidDiagnostic, classify_devices, parse_hid_id,
    parse_usb_interface_number, probe_sysfs_hidraw_in,
};
use super::virtual_mouse_linux::{
    BTN_LEFT, BTN_RIGHT, EV_REL, REL_WHEEL, REL_X, REL_Y, VirtualOutputDiff,
};
use crate::uinput_linux::{ABS_HAT0Y, ABS_X, BTN_SOUTH, EV_ABS, EV_KEY, EV_SYN};

fn create_fake_hidraw(
    dev_dir: &Path,
    sys_dir: &Path,
    name: &str,
    uevent: &str,
    iface_hex: Option<&str>,
) {
    let dev_file = dev_dir.join(name);
    std::fs::write(&dev_file, b"").unwrap();
    let usb_iface = sys_dir.join(name).join("usb_iface");
    let hid_dev = usb_iface.join("device");
    std::fs::create_dir_all(&hid_dev).unwrap();
    if let Some(iface) = iface_hex {
        std::fs::write(usb_iface.join("bInterfaceNumber"), format!("{iface}\n")).unwrap();
    }
    std::fs::write(hid_dev.join("uevent"), uevent).unwrap();
    // Point `<sys>/<name>/device` at the nested hid device directory.
    let link = sys_dir.join(name).join("device");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&hid_dev, &link).unwrap();
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(&link).unwrap();
        std::fs::write(link.join("uevent"), uevent).unwrap();
        if let Some(iface) = iface_hex {
            std::fs::write(link.join("bInterfaceNumber"), format!("{iface}\n")).unwrap();
        }
    }
}

#[test]
fn parses_hid_id_and_interface_number_from_linux_sysfs() {
    let uevent = "DRIVER=hid-steam\nHID_ID=0003:000028DE:00001102\nHID_NAME=Valve Software Wired Controller\n";
    assert_eq!(parse_hid_id(uevent), Some((0x0003, 0x28de, 0x1102)));
    assert_eq!(
        parse_hid_id("HID_ID=0005:000028DE:00001106\n"),
        Some((0x0005, 0x28de, 0x1106))
    );
    assert_eq!(parse_hid_id("DRIVER=hid-generic\n"), None);

    assert_eq!(parse_usb_interface_number("02\n"), Some(2));
    assert_eq!(parse_usb_interface_number("0a"), Some(10));
    assert_eq!(parse_usb_interface_number(""), None);
}

#[test]
fn sysfs_probe_selects_control_interfaces_and_ignores_lizard_and_other_devices() {
    let tmp = tempfile::tempdir().unwrap();
    let dev = tmp.path().join("dev");
    let sys = tmp.path().join("sys");
    std::fs::create_dir_all(&dev).unwrap();
    std::fs::create_dir_all(&sys).unwrap();

    // Wired Steam Controller interface 0 (keyboard lizard) -> must be ignored.
    create_fake_hidraw(
        &dev,
        &sys,
        "hidraw0",
        "HID_ID=0003:000028DE:00001102\n",
        Some("00"),
    );
    // Wired Steam Controller interface 2 (control endpoint) -> must be matched!
    create_fake_hidraw(
        &dev,
        &sys,
        "hidraw1",
        "HID_ID=0003:000028DE:00001102\n",
        Some("02"),
    );
    // Wireless Dongle interface 1 -> must be matched!
    create_fake_hidraw(
        &dev,
        &sys,
        "hidraw2",
        "HID_ID=0003:000028DE:00001142\n",
        Some("01"),
    );
    // BLE Steam Controller -> matched without USB interface number!
    create_fake_hidraw(
        &dev,
        &sys,
        "hidraw3",
        "HID_ID=0005:000028DE:00001106\n",
        None,
    );
    // Sony DualSense -> must be ignored.
    create_fake_hidraw(
        &dev,
        &sys,
        "hidraw4",
        "HID_ID=0003:0000054C:00000CE6\n",
        Some("03"),
    );

    let found = probe_sysfs_hidraw_in(&dev, &sys);
    assert_eq!(found.len(), 3);
    assert_eq!(found[0].hidraw_name, "hidraw1");
    assert_eq!(found[0].transport, TransportKind::WiredUsb);
    assert_eq!(found[1].hidraw_name, "hidraw2");
    assert_eq!(found[1].transport, TransportKind::WirelessDongle);
    assert_eq!(found[2].hidraw_name, "hidraw3");
    assert_eq!(found[2].transport, TransportKind::BluetoothLe);
    assert_eq!(classify_devices(&found), SteamHidDiagnostic::Ready);

    // Permission denied classification when device exists but is not writable.
    let ro_only = vec![SteamHidDeviceInfo {
        dev_path: dev.join("hidraw1"),
        hidraw_name: "hidraw1".to_owned(),
        transport: TransportKind::WiredUsb,
        vendor: 0x28de,
        product: 0x1102,
        interface_number: Some(2),
        readable: false,
        writable: false,
    }];
    assert!(matches!(
        classify_devices(&ro_only),
        SteamHidDiagnostic::PermissionDenied { .. }
    ));
    assert_eq!(classify_devices(&[]), SteamHidDiagnostic::NoDevice);
}

#[test]
fn virtual_output_diff_emits_ev_rel_mouse_gamepad_and_neutralizes_cleanly() {
    let mut diff = VirtualOutputDiff::default();
    let mapped = MappedOutput {
        pad: VirtualPadState {
            south: true,
            dpad_up: true,
            left_stick: (16_000, -12_000),
            ..VirtualPadState::default()
        },
        mouse: MouseDelta {
            dx: 14,
            dy: -9,
            wheel_y: 2,
            wheel_x: 0,
            left: true,
            right: true,
            middle: false,
        },
        ..MappedOutput::default()
    };

    let (pad_ev, mouse_ev) = diff.diff_mapped(&mapped);
    assert!(
        pad_ev
            .iter()
            .any(|e| e.kind == EV_KEY && e.code == BTN_SOUTH && e.value == 1)
    );
    assert!(
        pad_ev
            .iter()
            .any(|e| e.kind == EV_ABS && e.code == ABS_X && e.value == 16_000)
    );
    assert!(
        pad_ev
            .iter()
            .any(|e| e.kind == EV_ABS && e.code == ABS_HAT0Y && e.value == -1)
    );
    assert_eq!(pad_ev.last().unwrap().kind, EV_SYN);

    assert!(
        mouse_ev
            .iter()
            .any(|e| e.kind == EV_REL && e.code == REL_X && e.value == 14)
    );
    assert!(
        mouse_ev
            .iter()
            .any(|e| e.kind == EV_REL && e.code == REL_Y && e.value == -9)
    );
    assert!(
        mouse_ev
            .iter()
            .any(|e| e.kind == EV_REL && e.code == REL_WHEEL && e.value == 2)
    );
    assert!(
        mouse_ev
            .iter()
            .any(|e| e.kind == EV_KEY && e.code == BTN_LEFT && e.value == 1)
    );
    assert!(
        mouse_ev
            .iter()
            .any(|e| e.kind == EV_KEY && e.code == BTN_RIGHT && e.value == 1)
    );
    assert_eq!(mouse_ev.last().unwrap().kind, EV_SYN);

    // Neutralizing releases all held buttons and centers axes cleanly.
    let (n_pad, n_mouse) = diff.neutralize_all();
    assert!(
        n_pad
            .iter()
            .any(|e| e.kind == EV_KEY && e.code == BTN_SOUTH && e.value == 0)
    );
    assert!(
        n_pad
            .iter()
            .any(|e| e.kind == EV_ABS && e.code == ABS_X && e.value == 0)
    );
    assert!(
        n_mouse
            .iter()
            .any(|e| e.kind == EV_KEY && e.code == BTN_LEFT && e.value == 0)
    );
    assert!(
        n_mouse
            .iter()
            .any(|e| e.kind == EV_KEY && e.code == BTN_RIGHT && e.value == 0)
    );

    // Second neutralize is a no-op (zero redundant events).
    let (n_pad2, n_mouse2) = diff.neutralize_all();
    assert!(n_pad2.is_empty());
    assert!(n_mouse2.is_empty());
}

#[test]
fn daemon_stays_idle_with_zero_threads_when_native_mode_disabled() {
    let daemon = SteamControllerDaemon::new(SteamControllerConfig::default());
    assert!(!daemon.is_active());
    assert!(daemon.owned_hidraw_paths().is_empty());
    assert!(daemon.hidraw_paths_to_exclude().is_empty());
    assert!(!daemon.start_game_session("steam:400".to_owned()));
    daemon.end_game_session();
    daemon.shutdown();
}

#[test]
fn windows_hid_path_filter_selects_only_valve_control_interfaces() {
    use super::sysfs::windows_path_matches_transport;
    use irori_steam_controller::TransportKind;

    assert!(windows_path_matches_transport(
        r"\\?\hid#vid_28de&pid_1102&mi_02#7&1234&0&0000#{4d1e55b2}",
        TransportKind::WiredUsb
    ));
    assert!(!windows_path_matches_transport(
        r"\\?\hid#vid_28de&pid_1102&mi_00#7&1234&0&0000#{4d1e55b2}",
        TransportKind::WiredUsb
    ));
    assert!(windows_path_matches_transport(
        r"\\?\hid#vid_28de&pid_1142&mi_01#7&5678&0&0000#{4d1e55b2}",
        TransportKind::WirelessDongle
    ));
    assert!(windows_path_matches_transport(
        r"\\?\hid#vid_28de&pid_1142&mi_04#7&5678&0&0000#{4d1e55b2}",
        TransportKind::WirelessDongle
    ));
    assert!(!windows_path_matches_transport(
        r"\\?\hid#vid_28de&pid_1142&mi_00#7&5678&0&0000#{4d1e55b2}",
        TransportKind::WirelessDongle
    ));
    assert!(windows_path_matches_transport(
        r"\\?\hid#{00001812-0000-1000-8000-00805f9b34fb}_dev_vid&0228de_pid&1106#...",
        TransportKind::BluetoothLe
    ));
}

#[test]
fn hidraw_watch_filter_accepts_hotplug_and_udev_attrib_and_ignores_io_noise() {
    use irori_core_io::fs_watch::{
        Event, EventKind, notify::event::AccessKind, notify::event::AccessMode,
        notify::event::CreateKind, notify::event::DataChange, notify::event::MetadataKind,
        notify::event::ModifyKind, notify::event::RemoveKind, notify::event::RenameMode,
    };
    use std::path::PathBuf;

    let hidraw = PathBuf::from("/dev/hidraw3");
    let other = PathBuf::from("/dev/tty0");

    // Hotplug create/remove/rename and udev IN_ATTRIB (chmod/chown -> Modify(Metadata)) pass.
    for kind in [
        EventKind::Create(CreateKind::Any),
        EventKind::Remove(RemoveKind::Any),
        EventKind::Modify(ModifyKind::Metadata(MetadataKind::Any)),
        EventKind::Modify(ModifyKind::Name(RenameMode::Any)),
        EventKind::Modify(ModifyKind::Any),
    ] {
        let ev = Event::new(kind).add_path(hidraw.clone());
        assert!(
            super::is_relevant_hidraw_event(&ev),
            "should accept {kind:?}"
        );
        let non_hidraw = Event::new(kind).add_path(other.clone());
        assert!(
            !super::is_relevant_hidraw_event(&non_hidraw),
            "should reject non-hidraw {kind:?}"
        );
    }

    // Active I/O noise (Open, Close, Data modify) must NOT trigger full sysfs re-probes.
    for kind in [
        EventKind::Access(AccessKind::Open(AccessMode::Any)),
        EventKind::Access(AccessKind::Close(AccessMode::Write)),
        EventKind::Access(AccessKind::Close(AccessMode::Read)),
        EventKind::Modify(ModifyKind::Data(DataChange::Any)),
    ] {
        let ev = Event::new(kind).add_path(hidraw.clone());
        assert!(
            !super::is_relevant_hidraw_event(&ev),
            "should ignore noisy {kind:?}"
        );
    }
}
