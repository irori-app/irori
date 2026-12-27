use super::*;

#[test]
fn cpu_and_memory() {
    let cpu = parse_cpu(
        "processor\t: 0\nmodel name\t: AMD Ryzen 9 7950X\nprocessor\t: 1\nmodel name\t: AMD Ryzen 9 7950X\n",
    );
    assert_eq!(cpu.cores, 2);
    assert_eq!(cpu.model, "AMD Ryzen 9 7950X");
    let mem = parse_meminfo("MemTotal:       1000 kB\nMemFree: 1 kB\nMemAvailable:    400 kB\n");
    assert_eq!(mem.total, 1_024_000);
    assert_eq!(mem.used, 614_400);
    assert_eq!(parse_meminfo("").used, 0);
}

#[test]
fn os_release() {
    let os = parse_os_release(Some(
        "NAME=\"Nobara Linux\"\nVERSION=\"44 (KDE Plasma)\"\nVERSION_ID=44\n",
    ));
    assert_eq!(os.name, "Nobara Linux");
    assert_eq!(os.version.as_deref(), Some("44 (KDE Plasma)"));
    let os = parse_os_release(Some(
        "PRETTY_NAME=\"Arch\"\nVERSION_ID=1\nVERSION_CODENAME=x\n",
    ));
    assert_eq!(os.name, "Arch");
    assert_eq!(os.version.as_deref(), Some("1 x"));
    let os = parse_os_release(Some("NAME=\"SteamOS\"\nVERSION_ID=3.6\n"));
    assert_eq!(os.name, "SteamOS");
    assert_eq!(os.version.as_deref(), Some("3.6"));
    assert_eq!(parse_os_release(None).name, "Unknown Linux Distribution");
}

#[cfg(unix)]
#[test]
fn gpus_from_sysfs_and_pci_ids() {
    let dir = tempfile::tempdir().unwrap();
    let mk = |slot: &str, class: &str, vendor: &str, device: &str, boot: &str| {
        let d = dir.path().join(slot);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("class"), class).unwrap();
        std::fs::write(d.join("vendor"), vendor).unwrap();
        std::fs::write(d.join("device"), device).unwrap();
        std::fs::write(d.join("subsystem_vendor"), "0x1458\n").unwrap();
        std::fs::write(d.join("subsystem_device"), "0x240e\n").unwrap();
        std::fs::write(d.join("boot_vga"), boot).unwrap();
    };
    mk("0000:18:00.0", "0x030000\n", "0x1002\n", "0x164e\n", "0\n");
    mk("0000:03:00.0", "0x030000\n", "0x1002\n", "0x744c\n", "1\n");
    mk("0000:00:01.0", "0x060400\n", "0x1022\n", "0x14da\n", "0\n");
    let mut gpus = read_gpus(dir.path());
    assert_eq!(gpus.len(), 2);
    assert_eq!(gpus[0].slot, "0000:03:00.0");
    assert_eq!(gpus[0].device_id, "744c");
    assert_eq!(gpus[0].subvendor_id.as_deref(), Some("1458"));
    let ids = "# comment\n1002  Advanced Micro Devices, Inc. [AMD/ATI]\n\t164e  Raphael\n\t744c  Navi 31 [Radeon RX 7900 XT/7900 XTX]\n\t\t1458 240e  Radeon RX 7900 XTX Gaming OC\n10de  NVIDIA Corporation\n\t1b80  GP104\nC 00  Unclassified device\n";
    name_gpus(ids, &mut gpus);
    assert_eq!(
        gpus[0].vendor_name.as_deref(),
        Some("Advanced Micro Devices, Inc. [AMD/ATI]")
    );
    assert_eq!(
        gpus[0].device_name.as_deref(),
        Some("Radeon RX 7900 XTX Gaming OC")
    );
    assert_eq!(gpus[1].device_name.as_deref(), Some("Raphael"));
}

#[cfg(unix)]
#[test]
fn amdgpu_ids_resolves_shared_pci_id_by_revision() {
    let dir = tempfile::tempdir().unwrap();
    let mk = |slot: &str, vendor: &str, device: &str, rev: Option<&str>, boot: &str| {
        let d = dir.path().join(slot);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("class"), "0x030000\n").unwrap();
        std::fs::write(d.join("vendor"), vendor).unwrap();
        std::fs::write(d.join("device"), device).unwrap();
        if let Some(rev) = rev {
            std::fs::write(d.join("revision"), rev).unwrap();
        }
        std::fs::write(d.join("boot_vga"), boot).unwrap();
    };
    mk(
        "0000:03:00.0",
        "0x1002\n",
        "0x747e\n",
        Some("0xc8\n"),
        "1\n",
    );
    mk(
        "0000:04:00.0",
        "0x1002\n",
        "0x747e\n",
        Some("0xff\n"),
        "0\n",
    );
    mk("0000:05:00.0", "0x1002\n", "0x747e\n", None, "0\n");
    mk(
        "0000:06:00.0",
        "0x10de\n",
        "0x747e\n",
        Some("0xc8\n"),
        "0\n",
    );

    let mut gpus = read_gpus(dir.path());
    assert_eq!(gpus.len(), 4);
    assert_eq!(gpus[0].revision_id.as_deref(), Some("c8"));
    assert_eq!(gpus[1].revision_id.as_deref(), Some("ff"));
    assert_eq!(gpus[2].revision_id, None);
    assert_eq!(gpus[3].revision_id.as_deref(), Some("c8"));

    let pci_ids = "1002  Advanced Micro Devices, Inc. [AMD/ATI]\n\t747e  Navi 32 [Radeon RX 7700 XT / 7800 XT]\n10de  NVIDIA Corporation\n\t747e  Mock NVIDIA Card\n";
    name_gpus(pci_ids, &mut gpus);
    assert_eq!(
        gpus[0].device_name.as_deref(),
        Some("Navi 32 [Radeon RX 7700 XT / 7800 XT]")
    );

    let amdgpu_ids = "# List of AMDGPU IDs\n\n1.0.0\n747E,\tC8,\tAMD Radeon RX 7800 XT\n747E,\tFF,\tAMD Radeon RX 7700 XT\n";
    name_amd_gpus(amdgpu_ids, &mut gpus);

    assert_eq!(
        gpus[0].device_name.as_deref(),
        Some("AMD Radeon RX 7800 XT")
    );
    assert_eq!(
        gpus[1].device_name.as_deref(),
        Some("AMD Radeon RX 7700 XT")
    );
    // Missing revision falls back to pci.ids.
    assert_eq!(
        gpus[2].device_name.as_deref(),
        Some("Navi 32 [Radeon RX 7700 XT / 7800 XT]")
    );
    // Non-AMD vendor is never overwritten by amdgpu.ids.
    assert_eq!(gpus[3].device_name.as_deref(), Some("Mock NVIDIA Card"));
}

#[test]
fn vulkan_summary_parsing() {
    let text = "Vulkan Instance Version: 1.4.341\n\nDevices:\nGPU0:\n\tapiVersion         = 1.4.354\n\tdriverVersion      = 25.2.0\n\tdeviceName         = AMD Radeon RX 7900 XTX (RADV NAVI31)\nGPU1:\n\tapiVersion         = 1.3.255\n\tdeviceName         = llvmpipe (LLVM 22.1.8, 256 bits)\n";
    let (inst, devs) = parse_vulkan_summary(text);
    assert_eq!(inst.as_deref(), Some("1.4.341"));
    assert_eq!(
        devs[0],
        (
            "AMD Radeon RX 7900 XTX (RADV NAVI31)".to_string(),
            "1.4.354".to_string()
        )
    );
    assert_eq!(devs[1].1, "1.3.255");
}

#[test]
fn versions_and_format() {
    assert_eq!(
        first_version("gamemode version: v1.8.2").as_deref(),
        Some("1.8.2")
    );
    assert_eq!(
        first_version("umu-launcher version 1.4.4 (3.14.7 (main").as_deref(),
        Some("1.4.4")
    );
    assert_eq!(decimal_size(16_620_000_000), "16.62 GB");
    let info = SystemInfo {
        cpu: CpuInfo {
            model: "CPU".into(),
            cores: 4,
        },
        ..Default::default()
    };
    let text = format(&info);
    assert!(text.starts_with("CPU: 4x CPU\nMemory: 0 B (used: 0 B)\nGPUs:\n"));
    assert!(text.contains(&format!("({})", std::env::consts::OS)));
    assert!(text.contains("The current system is not a Steam Deck"));
    assert!(text.contains("We are not running inside a Flatpak container"));
}

#[test]
fn deck_detection() {
    let cpu = CpuInfo {
        model: "AMD Custom APU 0405".into(),
        cores: 8,
    };
    let gpu = GpuInfo {
        vendor_id: "1002".into(),
        device_id: "163f".into(),
        ..Default::default()
    };
    assert_eq!(
        steam_deck(&cpu, &[gpu]).map(|d| d.0),
        Some(SteamDeckModel::Lcd)
    );
    assert!(steam_deck(&CpuInfo::default(), &[]).is_none());
}

#[test]
fn umu_version_parsing_and_formatting() {
    assert_eq!(
        parse_umu_version(
            "umu-launcher version 1.4.4 (3.14.10 (main, Nov 25 2026) [GCC 16.2.1])\n"
        )
        .as_deref(),
        Some("1.4.4")
    );
    assert_eq!(
        parse_umu_version("umu-launcher version 1.2.6-rc1 (3.13.1)\n").as_deref(),
        Some("1.2.6-rc1")
    );
    assert_eq!(parse_umu_version("no digits here"), None);

    let mut info = SystemInfo::default();
    assert!(format(&info).contains("  umu-launcher: not installed\n"));

    info.software.umu = Some(UmuInfo {
        version: Some("1.4.4".into()),
        manager: UmuManager::Irori,
    });
    assert!(format(&info).contains("  umu-launcher: 1.4.4 (Irori)\n"));

    info.software.umu = Some(UmuInfo {
        version: Some("1.4.3".into()),
        manager: UmuManager::Heroic,
    });
    assert!(format(&info).contains("  umu-launcher: 1.4.3 (Heroic)\n"));

    info.software.umu = Some(UmuInfo {
        version: None,
        manager: UmuManager::System,
    });
    assert!(format(&info).contains("  umu-launcher: installed (System)\n"));
}

#[cfg(unix)]
#[tokio::test]
async fn probes_launcher_managed_umu_binaries() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir().unwrap();
    let make_script = |name: &str, body: &str| {
        let path = dir.path().join(name);
        std::fs::write(&path, body).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    };

    let irori_bin = make_script(
        "irori_umu_run.py",
        "#!/bin/sh\necho 'umu-launcher version 1.4.4 (3.14.10 (main))'\n",
    );
    let irori = probe_umu_at(ResolvedUmu {
        path: irori_bin,
        manager: UmuManager::Irori,
    })
    .await;
    assert_eq!(
        irori,
        UmuInfo {
            version: Some("1.4.4".into()),
            manager: UmuManager::Irori,
        }
    );

    let heroic_bin = make_script(
        "heroic_umu_run.py",
        "#!/bin/sh\necho 'umu-launcher version 1.4.3 (3.14.10 (main))'\n",
    );
    let heroic = probe_umu_at(ResolvedUmu {
        path: heroic_bin,
        manager: UmuManager::Heroic,
    })
    .await;
    assert_eq!(
        heroic,
        UmuInfo {
            version: Some("1.4.3".into()),
            manager: UmuManager::Heroic,
        }
    );

    // A failing --version exit must not scrape a Python version from stderr,
    // while still keeping the installation detected and attributed.
    let failing_bin = make_script(
        "broken_umu_run.py",
        "#!/bin/sh\necho 'Python 3.14.10 error' >&2\nexit 2\n",
    );
    let failing = probe_umu_at(ResolvedUmu {
        path: failing_bin,
        manager: UmuManager::Heroic,
    })
    .await;
    assert_eq!(
        failing,
        UmuInfo {
            version: None,
            manager: UmuManager::Heroic,
        }
    );
}

#[test]
fn streaming_pci_ids_exits_early_once_all_gpus_resolved_and_overwrites_prior_names() {
    use std::io::Cursor;

    let mut tail = String::from(
        "1002  Advanced Micro Devices, Inc. [AMD/ATI]\n\
         \t744c  Navi 31 [Radeon RX 7900 XT/7900 XTX]\n\
         \t\t1458 240e  Radeon RX 7900 XTX Gaming OC\n\
         \t164e  Raphael\n",
    );
    let resolved_offset = tail.len();
    // Append a large trailing block that must never be read once all targets resolve.
    for i in 0..500u32 {
        tail.push_str(&format!("{:04x}  Trailing Vendor {i}\n", 0x2000 + i));
    }

    let mut gpus = vec![
        GpuInfo {
            vendor_id: "1002".into(),
            device_id: "744c".into(),
            subvendor_id: Some("1458".into()),
            subdevice_id: Some("240e".into()),
            vendor_name: Some("stale".into()),
            device_name: Some("stale".into()),
            ..Default::default()
        },
        GpuInfo {
            vendor_id: "1002".into(),
            device_id: "164e".into(),
            vendor_name: Some("stale".into()),
            device_name: Some("stale".into()),
            ..Default::default()
        },
    ];

    let mut cursor = Cursor::new(tail.as_bytes());
    pci::name_gpus_from_reader(&mut cursor, &mut gpus);

    assert_eq!(
        gpus[0].vendor_name.as_deref(),
        Some("Advanced Micro Devices, Inc. [AMD/ATI]")
    );
    assert_eq!(
        gpus[0].device_name.as_deref(),
        Some("Radeon RX 7900 XTX Gaming OC")
    );
    assert_eq!(gpus[1].device_name.as_deref(), Some("Raphael"));
    assert_eq!(
        cursor.position() as usize,
        resolved_offset,
        "streaming scanner must stop immediately after resolving all GPUs"
    );

    // Unknown device under a known vendor clears stale device_name while filling vendor_name.
    let mut unknown = vec![GpuInfo {
        vendor_id: "1002".into(),
        device_id: "ffff".into(),
        vendor_name: Some("old".into()),
        device_name: Some("old-dev".into()),
        ..Default::default()
    }];
    name_gpus("1002  AMD\n\t744c  Navi 31\n", &mut unknown);
    assert_eq!(unknown[0].vendor_name.as_deref(), Some("AMD"));
    assert_eq!(unknown[0].device_name, None);
}
