use super::*;

#[test]
fn formatting_helpers_clean_cpu_gpu_and_memory() {
    assert_eq!(
        clean_cpu_model("Intel(R) Core(TM) i5-14600K"),
        "Intel Core i5-14600K"
    );
    assert_eq!(
        clean_cpu_model("AMD   Ryzen(TM) 7 7800X3D"),
        "AMD Ryzen 7 7800X3D"
    );
    assert_eq!(
        (
            memory_percent(0, 0),
            memory_percent(50, 200),
            memory_percent(400, 200)
        ),
        ((0, 0.0), (25, 0.25), (100, 1.0))
    );
    let gpu = |v: Option<&str>, d: Option<&str>| GpuInfo {
        slot: "0000:03:00.0".into(),
        vendor_id: "1002".into(),
        device_id: "7550".into(),
        vendor_name: v.map(str::to_string),
        device_name: d.map(str::to_string),
        ..Default::default()
    };
    assert_eq!(
        clean_gpu_name(&gpu(
            Some("Advanced Micro Devices, Inc. [AMD/ATI]"),
            Some("Navi 48 [Radeon RX 9070]")
        )),
        "AMD Radeon RX 9070"
    );
    assert_eq!(
        clean_gpu_name(&gpu(
            Some("NVIDIA Corporation"),
            Some("AD103 [GeForce RTX 4080 SUPER]")
        )),
        "NVIDIA GeForce RTX 4080 SUPER"
    );
    assert_eq!(clean_gpu_name(&gpu(None, None)), "PCI 1002:7550");
}

#[test]
fn gaming_tools_surface_managed_umu_version_and_source() {
    crate::i18n::register();

    let mut sw = SoftwareVersions::default();
    let tools = host_gaming_tools_for(&sw, true, false);
    assert_eq!(
        tools[1],
        ToolStatus {
            name: "umu-launcher",
            installed: false,
            version: None,
            source: None,
        }
    );

    sw.umu = Some(UmuInfo {
        version: Some("1.4.4".into()),
        manager: UmuManager::Irori,
    });
    assert_eq!(
        host_gaming_tools_for(&sw, true, false)[1],
        ToolStatus {
            name: "umu-launcher",
            installed: true,
            version: Some("1.4.4".into()),
            source: Some("Irori".into()),
        }
    );

    sw.umu = Some(UmuInfo {
        version: Some("1.4.3".into()),
        manager: UmuManager::Heroic,
    });
    assert_eq!(
        host_gaming_tools_for(&sw, true, false)[1],
        ToolStatus {
            name: "umu-launcher",
            installed: true,
            version: Some("1.4.3".into()),
            source: Some("Heroic".into()),
        }
    );

    sw.umu = Some(UmuInfo {
        version: None,
        manager: UmuManager::System,
    });
    assert_eq!(
        host_gaming_tools_for(&sw, true, false)[1],
        ToolStatus {
            name: "umu-launcher",
            installed: true,
            version: None,
            source: Some("System".into()),
        }
    );
}
