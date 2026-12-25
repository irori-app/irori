use std::io::Cursor;

#[test]
fn next_layer_does_not_enable_classic_controls() {
    for name in ["MangoHud.json", "MangoHud.x86.json", "MangoHud.x86_64.json"] {
        assert!(super::is_classic_manifest(name));
    }
    for name in [
        "MangoHudNext.json",
        "MangoHud-next.x86_64.json",
        "MangoHud.next.json",
        "MangoHud.json.old",
    ] {
        assert!(!super::is_classic_manifest(name));
    }
}

use super::*;

#[test]
fn clean_sysfs_hex_strips_prefix_and_whitespace() {
    assert_eq!(clean_sysfs_hex("0x1002\n"), Some("1002".into()));
    assert_eq!(clean_sysfs_hex("  0X10DE\r\n"), Some("10de".into()));
    assert_eq!(clean_sysfs_hex("8086"), Some("8086".into()));
    assert_eq!(clean_sysfs_hex("0x\n"), None);
    assert_eq!(clean_sysfs_hex("not-hex"), None);
}

#[test]
fn cpu_parsing_stops_early_and_supports_arm64_fallbacks() {
    let x86 = "\
processor\t: 0
vendor_id\t: GenuineIntel
model\t\t: 183
model name\t: Intel(R) Core(TM) i5-14600K
cpu MHz\t\t: 3500.000
";
    let mut cursor = Cursor::new(x86);
    assert_eq!(
        parse_cpu_model_from_reader(&mut cursor),
        Some("Intel(R) Core(TM) i5-14600K".into())
    );
    // Stopped immediately after `model name`, before reading `cpu MHz`.
    assert!((cursor.position() as usize) < x86.len());

    let arm_cpuinfo = "\
processor\t: 0
BogoMIPS\t: 48.00
Model\t\t: Raspberry Pi 5 Model B Rev 1.0
";
    assert_eq!(
        parse_cpu_model_from_reader(Cursor::new(arm_cpuinfo)),
        Some("Raspberry Pi 5 Model B Rev 1.0".into())
    );

    let asahi_cpuinfo = "processor\t: 0\nBogoMIPS\t: 48.00\n";
    assert_eq!(
        resolve_cpu_model_with_fallbacks(
            Some(Cursor::new(asahi_cpuinfo)),
            Some("Apple MacBook Pro (14-inch, M2 Pro)\0\0"),
            "aarch64"
        ),
        "Apple MacBook Pro (14-inch, M2 Pro)"
    );

    assert_eq!(
        resolve_cpu_model_with_fallbacks(Some(Cursor::new(asahi_cpuinfo)), None, "aarch64"),
        "aarch64"
    );
}

#[test]
fn shorten_cpu_and_gpu_labels() {
    assert_eq!(
        shorten_cpu_label("Intel(R) Core(TM) i5-14600K"),
        "i5-14600K"
    );
    assert_eq!(
        shorten_cpu_label("13th Gen Intel(R) Core(TM) i7-13700K CPU @ 3.40GHz"),
        "i7-13700K"
    );
    assert_eq!(
        shorten_cpu_label("AMD Ryzen 7 7800X3D 8-Core Processor"),
        "R7 7800X3D"
    );
    assert_eq!(
        shorten_cpu_label("AMD Ryzen 7 7840U w/ Radeon 780M Graphics"),
        "R7 7840U"
    );
    assert_eq!(
        shorten_cpu_label("AMD Ryzen 5 5600X 6-Core Processor"),
        "R5 5600X"
    );
    assert_eq!(
        shorten_cpu_label("AMD Ryzen 9 9950X3D 16-Core Processor"),
        "R9 9950X3D"
    );
    assert_eq!(
        shorten_cpu_label("AMD Ryzen 3 3100 4-Core Processor"),
        "R3 3100"
    );
    assert_eq!(shorten_cpu_label("AMD Ryzen 7"), "Ryzen 7");
    assert_eq!(
        shorten_cpu_label("Intel(R) Core(TM) Ultra 9 285K"),
        "Ultra 9 285K"
    );

    assert_eq!(shorten_gpu_label("AMD Radeon RX 9070 XT"), "RX 9070 XT");
    assert_eq!(shorten_gpu_label("Radeon RX 9070 XT"), "RX 9070 XT");
    assert_eq!(
        shorten_gpu_label("NVIDIA GeForce RTX 4070 Super"),
        "RTX 4070 Super"
    );
    assert_eq!(shorten_gpu_label("Intel Arc B580"), "Arc B580");
    assert_eq!(shorten_gpu_label("AMD GPU"), "AMD GPU");
}

#[test]
fn streaming_pci_ids_resolves_subdevice_and_bracket_fallback_with_early_exit() {
    let pci_ids = "\
# comment
1002  Advanced Micro Devices, Inc. [AMD/ATI]
\t164e  Raphael
\t7550  Navi 48 [Radeon RX 9070/9070 XT/9070 GRE]
\t\t1002 0e3a  Radeon RX 9070 XT
\t\t1da2 4800  Sapphire Pulse Radeon RX 9070
10de  NVIDIA Corporation
\t2786  AD104 [GeForce RTX 4070]
C 00  Unclassified device
";
    let targets = vec![
        PciLookupTarget {
            vendor_id: "1002".into(),
            device_id: "7550".into(),
            subvendor_id: Some("1002".into()),
            subdevice_id: Some("0e3a".into()),
        },
        PciLookupTarget {
            vendor_id: "1002".into(),
            device_id: "7550".into(),
            subvendor_id: Some("ffff".into()),
            subdevice_id: Some("ffff".into()),
        },
    ];

    let mut cursor = Cursor::new(pci_ids);
    let names = lookup_pci_names_from_reader(&mut cursor, &targets);
    assert_eq!(
        names,
        vec![
            Some("Radeon RX 9070 XT".into()),
            Some("Radeon RX 9070/9070 XT/9070 GRE".into()),
        ]
    );
    // Should return early as soon as vendor 10de starts (finalizing target 1),
    // without scanning the rest of the database.
    assert!((cursor.position() as usize) < pci_ids.len());

    // Fallback when pci.ids is empty/missing.
    assert_eq!(
        lookup_pci_names_from_reader(Cursor::new(""), &targets),
        vec![None, None]
    );
    assert_eq!(vendor_fallback_name("0x1002\n"), "AMD GPU");
    assert_eq!(vendor_fallback_name("10de"), "NVIDIA GPU");
    assert_eq!(vendor_fallback_name("8086"), "Intel GPU");
    assert_eq!(vendor_fallback_name("9999"), "GPU");
}

#[test]
fn classify_gpu_dedicated_ignores_boot_vga_and_separates_dgpu_from_igpu() {
    let gib = 1024 * 1024 * 1024_u64;
    // AMD RX 9070 XT (16 GiB) vs AMD Raphael iGPU (512 MiB)
    assert!(classify_gpu_dedicated(
        "1002",
        "0000:03:00.0",
        Some(16 * gib),
        "Radeon RX 9070 XT"
    ));
    assert!(!classify_gpu_dedicated(
        "1002",
        "0000:10:00.0",
        Some(512 * 1024 * 1024),
        "Raphael"
    ));
    // AMD dGPU without VRAM sysfs file falls back to name
    assert!(classify_gpu_dedicated(
        "1002",
        "0000:03:00.0",
        None,
        "AMD Radeon RX 6700 XT"
    ));
    // NVIDIA always dedicated even without VRAM sysfs
    assert!(classify_gpu_dedicated(
        "10de",
        "0000:01:00.0",
        None,
        "GeForce RTX 4070"
    ));
    // Intel UHD/Iris on 00:02.0 -> iGPU; Intel Arc on discrete bus -> dGPU
    assert!(!classify_gpu_dedicated(
        "8086",
        "0000:00:02.0",
        None,
        "UHD Graphics 770"
    ));
    assert!(!classify_gpu_dedicated(
        "8086",
        "0000:00:02.0",
        None,
        "Intel Arc Graphics"
    ));
    assert!(classify_gpu_dedicated(
        "8086",
        "0000:03:00.0",
        None,
        "Intel Arc B580"
    ));
}

#[test]
fn resolve_pci_dev_and_default_label_for_single_and_multi_gpu() {
    let dgpu = DetectedGpu {
        slot: "0000:03:00.0".into(),
        vendor_id: "1002".into(),
        device_id: "7550".into(),
        subvendor_id: Some("1002".into()),
        subdevice_id: Some("0e3a".into()),
        vram_bytes: Some(16 * 1024 * 1024 * 1024),
        display_name: "Radeon RX 9070 XT".into(),
        short_label: "RX 9070 XT".into(),
        is_dedicated: true,
    };
    let igpu = DetectedGpu {
        slot: "0000:10:00.0".into(),
        vendor_id: "1002".into(),
        device_id: "164e".into(),
        subvendor_id: None,
        subdevice_id: None,
        vram_bytes: Some(512 * 1024 * 1024),
        display_name: "Raphael".into(),
        short_label: "Raphael".into(),
        is_dedicated: false,
    };

    // Single GPU -> never emit pci_dev.
    assert_eq!(
        resolve_pci_dev(&GpuSelection::AutoDedicated, std::slice::from_ref(&dgpu)),
        None
    );
    assert_eq!(
        default_gpu_short_label(&GpuSelection::AutoDedicated, std::slice::from_ref(&dgpu)),
        "RX 9070 XT"
    );

    // Multi-GPU -> AutoDedicated picks dGPU slot even when iGPU is listed first.
    let both = vec![igpu.clone(), dgpu.clone()];
    assert_eq!(
        resolve_pci_dev(&GpuSelection::AutoDedicated, &both),
        Some("0000:03:00.0".into())
    );
    assert_eq!(
        default_gpu_short_label(&GpuSelection::AutoDedicated, &both),
        "RX 9070 XT"
    );
    assert_eq!(resolve_pci_dev(&GpuSelection::AllGpus, &both), None);

    let by_id = GpuSelection::ByHardwareId {
        vendor_id: "1002".into(),
        device_id: "164e".into(),
        subvendor_id: None,
        subdevice_id: None,
    };
    assert_eq!(resolve_pci_dev(&by_id, &both), Some("0000:10:00.0".into()));
    assert_eq!(default_gpu_short_label(&by_id, &both), "Raphael");
}

#[test]
fn detects_cpu_and_gpu_hardware_vendors() {
    let intel =
        b"processor\t: 0\nvendor_id\t: GenuineIntel\nmodel name\t: Intel(R) Core(TM) i5-14600K\n";
    let (model, vendor) = parse_cpu_info_from_reader(&intel[..]);
    assert_eq!(model.as_deref(), Some("Intel(R) Core(TM) i5-14600K"));
    assert_eq!(vendor, HardwareVendor::Intel);

    let amd = b"processor\t: 0\nvendor_id\t: AuthenticAMD\nmodel name\t: AMD Ryzen 7 7800X3D 8-Core Processor\n";
    let (_, amd_vendor) = parse_cpu_info_from_reader(&amd[..]);
    assert_eq!(amd_vendor, HardwareVendor::Amd);

    assert_eq!(gpu_vendor_from_pci_id("0x1002\n"), HardwareVendor::Amd);
    assert_eq!(gpu_vendor_from_pci_id("10de"), HardwareVendor::Nvidia);
    assert_eq!(gpu_vendor_from_pci_id("0x8086"), HardwareVendor::Intel);
    assert_eq!(gpu_vendor_from_pci_id("1af4"), HardwareVendor::Unknown);
}

#[test]
fn system_battery_probe_ignores_peripheral_device_batteries() {
    let dir = tempfile::tempdir().expect("temp dir");
    assert!(!has_system_battery_in(dir.path()));

    // Wireless controller reports type=Battery + scope=Device -> ignored.
    let pad = dir.path().join("ps-controller-battery-00");
    std::fs::create_dir(&pad).unwrap();
    std::fs::write(pad.join("type"), "Battery\n").unwrap();
    std::fs::write(pad.join("scope"), "Device\n").unwrap();
    assert!(!has_system_battery_in(dir.path()));

    // AC mains adapter -> ignored.
    let ac = dir.path().join("AC0");
    std::fs::create_dir(&ac).unwrap();
    std::fs::write(ac.join("type"), "Mains\n").unwrap();
    assert!(!has_system_battery_in(dir.path()));

    // Laptop / handheld system battery -> detected.
    let bat = dir.path().join("BAT0");
    std::fs::create_dir(&bat).unwrap();
    std::fs::write(bat.join("type"), "Battery\n").unwrap();
    assert!(has_system_battery_in(dir.path()));
}
