use super::*;
use irori_settings_schema::EnvVar;

const PCI_IDS_SAMPLE: &str = "\
# comment
10de  NVIDIA Corporation
\t2684  AD102 [GeForce RTX 4090]
\t1c03  GP106 [GeForce GTX 1060 6GB]
\t\t1043 85ac  Some subsystem
1002  Advanced Micro Devices, Inc. [AMD/ATI]
\t164e  Raphael
\t744c  Navi 31 [Radeon RX 7900 XT/7900 XTX/7900 GRE/7900M]
14e4  Broadcom Inc. and subsidiaries
\t164e  NetXtreme II BCM57710 10-Gigabit PCIe [Everest]
C 00  Unclassified device
\t00  Non-VGA unclassified device
";

fn card(slot: &str, vendor: u16, device: u16, driver: &str, boot: bool) -> GpuAdapter {
    GpuAdapter {
        slot: slot.into(),
        vendor,
        device,
        driver: driver.into(),
        boot_vga: boot,
        model: None,
    }
}

fn write_card(drm: &Path, name: &str, uevent: &str, boot_vga: Option<&str>) {
    let device = drm.join(name).join("device");
    std::fs::create_dir_all(&device).unwrap();
    std::fs::write(device.join("uevent"), uevent).unwrap();
    if let Some(b) = boot_vga {
        std::fs::write(device.join("boot_vga"), b).unwrap();
    }
}

#[test]
fn cards_come_from_drm_and_pci_ids() {
    let dir = tempfile::tempdir().unwrap();
    let drm = dir.path();
    write_card(
        drm,
        "card1",
        "DRIVER=amdgpu\nPCI_ID=1002:744C\nPCI_SLOT_NAME=0000:03:00.0\n",
        Some("1\n"),
    );
    write_card(
        drm,
        "card0",
        "DRIVER=amdgpu\nPCI_ID=1002:164E\nPCI_SLOT_NAME=0000:18:00.0\n",
        Some("0\n"),
    );
    // A connector, a render node and a card without a PCI device.
    std::fs::create_dir_all(drm.join("card1-DP-1")).unwrap();
    std::fs::create_dir_all(drm.join("renderD128/device")).unwrap();
    write_card(drm, "card2", "DRIVER=simple-framebuffer\n", None);

    let cards = adapters_in(drm, Some(PCI_IDS_SAMPLE));
    assert_eq!(cards.len(), 2);
    assert_eq!(cards[0].slot, "0000:18:00.0");
    assert_eq!(cards[0].name(), "AMD Raphael");
    assert!(!cards[0].boot_vga);
    assert_eq!(cards[1].pci_id(), "1002:744c");
    assert_eq!(
        cards[1].name(),
        "AMD Radeon RX 7900 XT/7900 XTX/7900 GRE/7900M"
    );
    assert!(cards[1].boot_vga);
    assert_eq!(cards[1].dri_prime(), "pci-0000_03_00_0");

    let unnamed = adapters_in(drm, None);
    assert_eq!(unnamed[1].name(), "AMD 1002:744c");
}

#[test]
fn amdgpu_ids_refines_shared_pci_id_by_revision() {
    let dir = tempfile::tempdir().unwrap();
    let drm = dir.path();
    write_card(
        drm,
        "card0",
        "DRIVER=amdgpu\nPCI_ID=1002:7550\nPCI_SLOT_NAME=0000:03:00.0\n",
        Some("1\n"),
    );
    std::fs::write(drm.join("card0/device/revision"), "0xc0\n").unwrap();

    let pci_ids = "\
1002  Advanced Micro Devices, Inc. [AMD/ATI]
\t7550  Navi 48 [Radeon RX 9070/9070 XT/9070 GRE]
";
    let amdgpu_ids = "\
# List of AMDGPU IDs
1.0.0
7550,\tC0,\tAMD Radeon RX 9070 XT
7550,\tC1,\tAMD Radeon RX 9070
";
    let generic = adapters_in(drm, Some(pci_ids));
    assert_eq!(generic[0].name(), "AMD Radeon RX 9070/9070 XT/9070 GRE");

    let resolved = adapters_in_with_ids(drm, Some(pci_ids), Some(amdgpu_ids));
    assert_eq!(resolved[0].name(), "AMD Radeon RX 9070 XT");
}

#[test]
fn pci_ids_lookup_stays_within_the_vendor() {
    let names = model_names(PCI_IDS_SAMPLE, &[(0x1002, 0x164e), (0x10de, 0x2684)]);
    assert_eq!(names[&(0x1002, 0x164e)], "Raphael");
    assert_eq!(names[&(0x10de, 0x2684)], "AD102 [GeForce RTX 4090]");
    assert_eq!(names.len(), 2);
    let nvidia = GpuAdapter {
        model: Some("AD102 [GeForce RTX 4090]".into()),
        ..card("0000:01:00.0", NVIDIA, 0x2684, "nvidia", false)
    };
    assert_eq!(nvidia.name(), "NVIDIA GeForce RTX 4090");
    assert!(nvidia.ada_or_newer());
    assert!(!card("x", NVIDIA, 0x1c03, "nvidia", false).ada_or_newer());
}

#[test]
fn choosing_a_mesa_card() {
    let cards = vec![
        card("0000:18:00.0", AMD, 0x164e, "amdgpu", false),
        card("0000:03:00.0", AMD, 0x744c, "amdgpu", true),
    ];
    let graphics = HostGraphics {
        adapters: cards,
        ..Default::default()
    };
    let gs = GameSettings {
        gpu: "0000:18:00.0".into(),
        ..Default::default()
    };
    let env = graphics_env(&gs, &graphics);
    assert_eq!(env["DRI_PRIME"], "pci-0000_18_00_0");
    assert_eq!(env["MESA_VK_DEVICE_SELECT"], "1002:164e!");
    assert!(!env.contains_key("__NV_PRIME_RENDER_OFFLOAD"));
    assert!(!env.contains_key("__VK_LAYER_NV_optimus"));
    assert_eq!(env.len(), 2);
}

#[test]
fn two_cards_of_one_model_are_told_apart_by_address() {
    let graphics = HostGraphics {
        adapters: vec![
            card("0000:03:00.0", AMD, 0x744c, "amdgpu", true),
            card("0000:04:00.0", AMD, 0x744c, "amdgpu", false),
        ],
        ..Default::default()
    };
    let gs = GameSettings {
        gpu: "0000:04:00.0".into(),
        ..Default::default()
    };
    let env = graphics_env(&gs, &graphics);
    assert_eq!(env["DRI_PRIME"], "pci-0000_04_00_0");
    assert!(!env.contains_key("MESA_VK_DEVICE_SELECT"));
}

#[test]
fn choosing_between_nvidia_and_an_integrated_card() {
    let graphics = HostGraphics {
        adapters: vec![
            card("0000:00:02.0", INTEL, 0xa780, "i915", true),
            card("0000:01:00.0", NVIDIA, 0x2786, "nvidia", false),
        ],
        ..Default::default()
    };
    let mut gs = GameSettings {
        gpu: "0000:01:00.0".into(),
        ..Default::default()
    };
    let env = graphics_env(&gs, &graphics);
    assert_eq!(env["__NV_PRIME_RENDER_OFFLOAD"], "1");
    assert_eq!(env["__VK_LAYER_NV_optimus"], "NVIDIA_only");
    assert_eq!(env["__GLX_VENDOR_LIBRARY_NAME"], "nvidia");
    assert_eq!(env["MESA_VK_DEVICE_SELECT"], "10de:2786!");
    assert!(!env.contains_key("DRI_PRIME"));

    gs.gpu = "0000:00:02.0".into();
    let env = graphics_env(&gs, &graphics);
    assert_eq!(env["DRI_PRIME"], "pci-0000_00_02_0");
    assert_eq!(env["__VK_LAYER_NV_optimus"], "non_NVIDIA_only");
    assert_eq!(env["__GLX_VENDOR_LIBRARY_NAME"], "mesa");

    // NVIDIA driving the desktop needs no offload.
    let mut desktop = graphics.clone();
    desktop.adapters[0].boot_vga = false;
    desktop.adapters[1].boot_vga = true;
    gs.gpu = "0000:01:00.0".into();
    let env = graphics_env(&gs, &desktop);
    assert!(!env.contains_key("__NV_PRIME_RENDER_OFFLOAD"));
    assert_eq!(env["MESA_VK_DEVICE_SELECT"], "10de:2786!");

    // A card that is gone leaves the choice to the system.
    gs.gpu = "0000:09:00.0".into();
    assert!(graphics_env(&gs, &graphics).is_empty());
}

#[test]
fn frame_generation_variables() {
    let graphics = HostGraphics {
        lsfg: Some(LsfgVk {
            manifest: "/m.json".into(),
            current: true,
            version: Some("2.1.0".into()),
            managed: true,
            dll: Some("/lib/steamapps/common/Lossless Scaling/lsfg-vk.dll".into()),
        }),
        ..Default::default()
    };
    let mut gs = GameSettings {
        smooth_motion: true,
        ..Default::default()
    };
    gs.lsfg.enabled = true;
    gs.lsfg.multiplier = 3;
    gs.lsfg.flow_scale = 85;
    gs.lsfg.performance_mode = true;
    let env = graphics_env(&gs, &graphics);
    assert_eq!(env["NVPRESENT_ENABLE_SMOOTH_MOTION"], "1");
    assert_eq!(env["LSFGVK_ENV"], "1");
    assert_eq!(env["LSFGVK_MULTIPLIER"], "3");
    assert_eq!(env["LSFGVK_FLOW_SCALE"], "0.85");
    assert_eq!(env["LSFGVK_PERFORMANCE_MODE"], "1");
    assert_eq!(
        env["LSFGVK_DLL_PATH"],
        "/lib/steamapps/common/Lossless Scaling/lsfg-vk.dll"
    );

    // Out-of-range values are brought into lsfg-vk's range.
    gs.lsfg.multiplier = 1;
    gs.lsfg.flow_scale = 100;
    gs.lsfg.performance_mode = false;
    let env = graphics_env(&gs, &HostGraphics::default());
    assert_eq!(env["LSFGVK_MULTIPLIER"], "2");
    assert_eq!(env["LSFGVK_FLOW_SCALE"], "1");
    assert!(!env.contains_key("LSFGVK_PERFORMANCE_MODE"));
    assert!(!env.contains_key("LSFGVK_DLL_PATH"));

    assert!(graphics_env(&GameSettings::default(), &graphics).is_empty());

    // MAKO takes the same choices through its own variables, within its
    // 2× to 5× range, and lsfg-vk's are left out.
    gs.lsfg.layer = irori_settings_schema::LAYER_MAKO.into();
    gs.lsfg.multiplier = 8;
    gs.lsfg.flow_scale = 70;
    gs.lsfg.performance_mode = true;
    let env = graphics_env(&gs, &graphics);
    assert_eq!(env["MAKO_ENV"], "1");
    assert_eq!(env["MAKO_MULTIPLIER"], "5");
    assert_eq!(env["MAKO_FLOW_SCALE"], "0.7");
    assert_eq!(env["MAKO_FG_MODE"], "performance");
    assert!(env.keys().all(|k| !k.starts_with("LSFGVK_")));

    // A layer this Irori doesn't know runs nothing.
    gs.lsfg.layer = "newer".into();
    assert!(
        graphics_env(&gs, &graphics)
            .keys()
            .all(|k| !k.starts_with("LSFGVK_") && !k.starts_with("MAKO_"))
    );
}

#[cfg(unix)]
#[test]
fn mako_is_found_on_path_or_in_local_bin() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let bin = dir.path().join("bin");
    let local = home.join(".local/bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::create_dir_all(&local).unwrap();
    let path = HostEnv::from_pairs([("PATH", bin.to_string_lossy().into_owned())]);
    assert_eq!(find_mako(&path, &home), None);

    let write = |p: &Path, mode: u32| {
        std::fs::write(p, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    // MAKO Decky's launcher, and a file that can't run.
    write(&local.join("mako-run"), 0o755);
    write(&bin.join("mako-launch"), 0o644);
    assert_eq!(find_mako(&path, &home), Some(local.join("mako-run")));
    // The standalone launcher wins.
    write(&bin.join("mako-launch"), 0o755);
    assert_eq!(find_mako(&path, &home), Some(bin.join("mako-launch")));

    let found = HostGraphics {
        mako: Some(bin.join("mako-launch")),
        ..Default::default()
    };
    assert_eq!(found.lsfg_blocker(), Some(LsfgBlocker::NotInstalled));
    assert_eq!(found.frame_generation_blocker(), None);
}

#[test]
fn the_users_variables_win() {
    let graphics = HostGraphics {
        adapters: vec![card("0000:03:00.0", AMD, 0x744c, "amdgpu", true)],
        ..Default::default()
    };
    let mut gs = GameSettings {
        gpu: "0000:03:00.0".into(),
        smooth_motion: true,
        environment_options: vec![
            EnvVar {
                key: " DRI_PRIME ".into(),
                value: "1".into(),
            },
            EnvVar {
                key: "LSFGVK_MULTIPLIER".into(),
                value: "4".into(),
            },
        ],
        ..Default::default()
    };
    gs.lsfg.enabled = true;
    let env = graphics_env(&gs, &graphics);
    assert!(!env.contains_key("DRI_PRIME"));
    assert!(!env.contains_key("LSFGVK_MULTIPLIER"));
    assert_eq!(env["MESA_VK_DEVICE_SELECT"], "1002:744c!");
    assert_eq!(env["LSFGVK_FLOW_SCALE"], "1");
}

// The folders are the Linux loader's, read only on Linux; elsewhere
// `Path::join` would write them with another separator.
#[cfg(target_os = "linux")]
#[test]
fn layer_folders_follow_the_loader() {
    let host = HostEnv::from_pairs([
        ("XDG_DATA_HOME", "/data"),
        ("XDG_DATA_DIRS", "/a:/b"),
        ("VK_ADD_IMPLICIT_LAYER_PATH", "/extra"),
    ]);
    let dirs = implicit_layer_dirs(&host, Path::new("/home/u"));
    let shown: Vec<String> = dirs.iter().map(|d| d.display().to_string()).collect();
    assert_eq!(
        shown,
        [
            "/home/u/.config/vulkan/implicit_layer.d",
            "/etc/xdg/vulkan/implicit_layer.d",
            "/etc/vulkan/implicit_layer.d",
            "/data/vulkan/implicit_layer.d",
            "/a/vulkan/implicit_layer.d",
            "/b/vulkan/implicit_layer.d",
            "/extra",
        ]
    );
}

#[test]
fn lsfg_and_smooth_motion_detection() {
    let dir = tempfile::tempdir().unwrap();
    let layers = dir.path().join("layers");
    std::fs::create_dir_all(&layers).unwrap();
    let dirs = vec![layers.clone()];
    let library = dir.path().join("lib");
    let libraries = vec![library.clone()];
    let none = HostEnv::default();

    assert_eq!(find_lsfg(&dirs, &libraries, &none), None);
    std::fs::write(layers.join(LSFG_V1_MANIFEST), "{}").unwrap();
    let v1 = find_lsfg(&dirs, &libraries, &none).unwrap();
    assert!(!v1.current);

    std::fs::write(layers.join(LSFG_MANIFEST), "{}").unwrap();
    let v2 = find_lsfg(&dirs, &libraries, &none).unwrap();
    assert!(v2.current && v2.dll.is_none());
    let graphics = HostGraphics {
        lsfg: Some(v2),
        ..Default::default()
    };
    assert_eq!(
        graphics.lsfg_blocker(),
        Some(LsfgBlocker::NoLosslessScaling)
    );

    let folder = library.join("steamapps/common/Lossless Scaling");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("Lossless.dll"), "").unwrap();
    let found = find_lsfg(&dirs, &libraries, &none).unwrap();
    assert_eq!(found.dll, Some(folder.join("Lossless.dll")));
    std::fs::write(folder.join("lsfg-vk.dll"), "").unwrap();
    let found = find_lsfg(&dirs, &libraries, &none).unwrap();
    assert_eq!(found.dll, Some(folder.join("lsfg-vk.dll")));

    let own = dir.path().join("own.dll");
    std::fs::write(&own, "").unwrap();
    let host = HostEnv::from_pairs([("LSFGVK_DLL_PATH", own.to_string_lossy().as_ref())]);
    assert_eq!(find_lsfg(&dirs, &[library], &host).unwrap().dll, Some(own));

    assert!(!has_layer(&dirs, SMOOTH_MOTION_LAYER));
    std::fs::write(
        layers.join("nvidia_layers.json"),
        r#"{"layer": {"name": "VK_LAYER_NV_present"}}"#,
    )
    .unwrap();
    assert!(has_layer(&dirs, SMOOTH_MOTION_LAYER));
}

#[test]
fn smooth_motion_needs_nvidia_ada_and_a_new_driver() {
    let mut graphics = HostGraphics {
        adapters: vec![card("0000:03:00.0", AMD, 0x744c, "amdgpu", true)],
        ..Default::default()
    };
    assert_eq!(
        graphics.smooth_motion_blocker(),
        Some(SmoothMotionBlocker::NoNvidia)
    );
    graphics
        .adapters
        .push(card("0000:01:00.0", NVIDIA, 0x2204, "nvidia", false));
    assert_eq!(
        graphics.smooth_motion_blocker(),
        Some(SmoothMotionBlocker::OldCard)
    );
    graphics.adapters[1].device = 0x2b85;
    assert_eq!(
        graphics.smooth_motion_blocker(),
        Some(SmoothMotionBlocker::OldDriver)
    );
    graphics.smooth_motion_layer = true;
    assert_eq!(graphics.smooth_motion_blocker(), None);
    graphics.nvidia_driver = Some("580.95.05".into());
    assert_eq!(graphics.nvidia_major(), Some(580));
    // nouveau doesn't count.
    graphics.adapters[1].driver = "nouveau".into();
    assert_eq!(
        graphics.smooth_motion_blocker(),
        Some(SmoothMotionBlocker::NoNvidia)
    );
}

#[test]
fn maps_host_graphics_into_status() {
    let host = HostGraphics {
        adapters: vec![GpuAdapter {
            vendor: 0x1002,
            ..Default::default()
        }],
        lsfg: Some(LsfgVk {
            manifest: PathBuf::from("/tmp/lsfg.json"),
            current: true,
            version: Some("2.0.0".into()),
            managed: true,
            dll: Some(PathBuf::from("/tmp/Lossless.dll")),
        }),
        mako: Some(PathBuf::from("/usr/bin/mako-launch")),
        mako_version: Some("2.3.0".into()),
        mako_managed: true,
        afmf: true,
        afmf_version: Some("1.3.0".into()),
        afmf_managed: true,
        ..Default::default()
    };
    let s = host.frame_gen_tool_status([
        Some("2.1.0".into()),
        Some("2.4.0".into()),
        Some("1.3.1".into()),
    ]);
    assert!(s.lsfg_vk_installed);
    assert_eq!(s.lsfg_vk_version.as_deref(), Some("2.0.0"));
    assert_eq!(s.lsfg_vk_update_available.as_deref(), Some("2.1.0"));
    assert_eq!(s.mako_version.as_deref(), Some("2.3.0"));
    assert_eq!(s.mako_update_available.as_deref(), Some("2.4.0"));
    assert_eq!(s.afmf_version.as_deref(), Some("1.3.0"));
    assert_eq!(s.afmf_update_available.as_deref(), Some("1.3.1"));
    assert!(s.lsfg_dll_found);
    assert!(s.mako_installed);
    assert!(s.afmf_installed);
    assert!(s.has_amd_gpu);
    assert!(!s.has_nvidia_gpu);

    let mut up_to_date = host.clone();
    if let Some(l) = up_to_date.lsfg.as_mut() {
        l.version = Some("2.1.0".into());
    }
    up_to_date.mako_version = Some("2.4.0".into());
    up_to_date.afmf_version = Some("1.3.1".into());
    let s2 = up_to_date.frame_gen_tool_status([
        Some("2.1.0".into()),
        Some("2.4.0".into()),
        Some("1.3.1".into()),
    ]);
    assert_eq!(s2.lsfg_vk_update_available, None);
    assert_eq!(s2.mako_update_available, None);
    assert_eq!(s2.afmf_update_available, None);
}

#[test]
fn streaming_model_names_stops_early_after_finding_targets() {
    let mut data = String::from(
        "10de  NVIDIA Corporation\n\
         \t2684  AD102 [GeForce RTX 4090]\n",
    );
    let stop_pos = data.len();
    for i in 0..200u32 {
        data.push_str(&format!("{:04x}  Extra Vendor {i}\n", 0x3000 + i));
    }
    let mut cursor = Cursor::new(data.as_bytes());
    let names = model_names_from_reader(&mut cursor, &[(0x10de, 0x2684)]);
    assert_eq!(
        names.get(&(0x10de, 0x2684)).map(String::as_str),
        Some("AD102 [GeForce RTX 4090]")
    );
    assert_eq!(cursor.position() as usize, stop_pos);
}
