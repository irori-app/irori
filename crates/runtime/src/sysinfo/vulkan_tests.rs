use std::ffi::OsString;
use std::path::{Path, PathBuf};

use super::vulkan::{PciGpuHint, discover_icd_paths_with, parse_api_version, probe_icds_with};
use super::*;

fn vulkan_api_version_from_icds(
    env: impl Fn(&str) -> Option<OsString>,
    host_defaults: bool,
    fallback_dirs: &[&Path],
    pci_gpus: &[PciGpuHint],
) -> Option<(u32, u32)> {
    probe_icds_with(env, host_defaults, fallback_dirs, pci_gpus)
        .1
        .as_deref()
        .and_then(parse_api_version)
        .map(|(maj, min, _)| (maj, min))
}

fn write_icd(dir: &Path, name: &str, library_path: &str, api_version: &str) -> PathBuf {
    let path = dir.join(name);
    let body = serde_json::json!({
        "file_format_version": "1.0.1",
        "ICD": {
            "library_path": library_path,
            "api_version": api_version,
        }
    });
    std::fs::write(&path, body.to_string()).unwrap();
    path
}

fn gpu_hint(vendor_id: &str, driver: Option<&str>) -> PciGpuHint {
    (vendor_id.to_string(), driver.map(str::to_string))
}

fn empty_env(_: &str) -> Option<OsString> {
    None
}

fn env_from<'a>(pairs: &'a [(&'a str, OsString)]) -> impl Fn(&str) -> Option<OsString> + 'a {
    move |key| {
        pairs
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| v.clone())
    }
}

#[test]
fn parses_nvidia_1_4_and_radv_1_3_icds() {
    let nv_dir = tempfile::tempdir().unwrap();
    write_icd(
        nv_dir.path(),
        "nvidia_icd.json",
        "libGLX_nvidia.so.0",
        "1.4.303",
    );
    let nv_dirs = [nv_dir.path()];
    let (icds, raw) = probe_icds_with(
        empty_env,
        false,
        &nv_dirs,
        &[gpu_hint("10de", Some("nvidia"))],
    );
    assert_eq!(icds, vec!["nvidia_icd.json"]);
    assert_eq!(raw.as_deref(), Some("1.4.303"));
    assert_eq!(
        vulkan_api_version_from_icds(
            empty_env,
            false,
            &nv_dirs,
            &[gpu_hint("10de", Some("nvidia"))],
        ),
        Some((1, 4))
    );

    let radv_dir = tempfile::tempdir().unwrap();
    write_icd(
        radv_dir.path(),
        "radeon_icd.x86_64.json",
        "/usr/lib64/libvulkan_radeon.so",
        "1.3.296",
    );
    let radv_dirs = [radv_dir.path()];
    let (icds, raw) = probe_icds_with(
        empty_env,
        false,
        &radv_dirs,
        &[gpu_hint("1002", Some("amdgpu"))],
    );
    assert_eq!(icds, vec!["radeon_icd.x86_64.json"]);
    assert_eq!(raw.as_deref(), Some("1.3.296"));
    assert_eq!(
        vulkan_api_version_from_icds(
            empty_env,
            false,
            &radv_dirs,
            &[gpu_hint("1002", Some("amdgpu"))],
        ),
        Some((1, 3))
    );

    // 2-part api_version strings without patch number are accepted.
    let two_part_dir = tempfile::tempdir().unwrap();
    write_icd(
        two_part_dir.path(),
        "radeon_icd.json",
        "libvulkan_radeon.so",
        "1.3",
    );
    assert_eq!(
        vulkan_api_version_from_icds(empty_env, false, &[two_part_dir.path()], &[]),
        Some((1, 3))
    );
}

#[test]
fn detects_legacy_gpu_below_vulkan_1_3() {
    let dir = tempfile::tempdir().unwrap();
    write_icd(
        dir.path(),
        "nvidia_icd.json",
        "libGLX_nvidia.so.0",
        "1.2.198",
    );
    let dirs = [dir.path()];
    let ver =
        vulkan_api_version_from_icds(empty_env, false, &dirs, &[gpu_hint("10de", Some("nvidia"))]);
    assert_eq!(ver, Some((1, 2)));
}

#[test]
fn ignores_software_icds() {
    let sw_only = tempfile::tempdir().unwrap();
    write_icd(
        sw_only.path(),
        "lvp_icd.x86_64.json",
        "/usr/lib64/libvulkan_lvp.so",
        "1.4.363",
    );
    write_icd(
        sw_only.path(),
        "lavapipe_icd.json",
        "/usr/lib64/libvulkan_lavapipe.so",
        "1.4.363",
    );
    write_icd(
        sw_only.path(),
        "vk_swiftshader_icd.json",
        "/usr/lib/libvk_swiftshader.so",
        "1.3.280",
    );
    write_icd(
        sw_only.path(),
        "custom_cpu.json",
        "/usr/lib/libvulkan_lvp.so",
        "1.4.363",
    );
    let (icds, raw) = probe_icds_with(empty_env, false, &[sw_only.path()], &[]);
    assert_eq!(icds.len(), 4);
    assert_eq!(raw, None);
    assert_eq!(
        vulkan_api_version_from_icds(empty_env, false, &[sw_only.path()], &[]),
        None
    );

    // Software 1.4 Lavapipe must never mask a legacy 1.2 hardware GPU.
    write_icd(
        sw_only.path(),
        "nvidia_icd.json",
        "libGLX_nvidia.so.0",
        "1.2.198",
    );
    let (_, raw) = probe_icds_with(empty_env, false, &[sw_only.path()], &[]);
    assert_eq!(raw.as_deref(), Some("1.2.198"));
    assert_eq!(
        vulkan_api_version_from_icds(empty_env, false, &[sw_only.path()], &[]),
        Some((1, 2))
    );
}

#[test]
fn respects_vk_driver_files_icd_filenames_and_add_driver_files() {
    let default_dir = tempfile::tempdir().unwrap();
    let override_dir = tempfile::tempdir().unwrap();
    let legacy_dir = tempfile::tempdir().unwrap();
    let add_dir = tempfile::tempdir().unwrap();

    write_icd(
        default_dir.path(),
        "radeon_icd.json",
        "libvulkan_radeon.so",
        "1.4.363",
    );
    let nv_override = write_icd(
        override_dir.path(),
        "nvidia_icd.json",
        "libGLX_nvidia.so.0",
        "1.2.175",
    );
    let legacy_file = write_icd(
        legacy_dir.path(),
        "intel_hasvk_icd.json",
        "libvulkan_intel_hasvk.so",
        "1.2.255",
    );
    let add_file = write_icd(
        add_dir.path(),
        "radeon_icd.x86_64.json",
        "libvulkan_radeon.so",
        "1.3.296",
    );

    // VK_DRIVER_FILES overrides both VK_ICD_FILENAMES and default dirs.
    let pairs = [
        ("VK_DRIVER_FILES", nv_override.as_os_str().to_os_string()),
        ("VK_ICD_FILENAMES", legacy_file.as_os_str().to_os_string()),
    ];
    let (paths, is_override) =
        discover_icd_paths_with(env_from(&pairs), false, &[default_dir.path()]);
    assert!(is_override);
    assert_eq!(paths, vec![nv_override.clone()]);
    assert_eq!(
        vulkan_api_version_from_icds(env_from(&pairs), false, &[default_dir.path()], &[]),
        Some((1, 2))
    );

    // Empty VK_DRIVER_FILES falls back to VK_ICD_FILENAMES (file or dir).
    let fallback_pairs = [
        ("VK_DRIVER_FILES", OsString::new()),
        (
            "VK_ICD_FILENAMES",
            legacy_dir.path().as_os_str().to_os_string(),
        ),
    ];
    let (paths, is_override) =
        discover_icd_paths_with(env_from(&fallback_pairs), false, &[default_dir.path()]);
    assert!(is_override);
    assert_eq!(paths, vec![legacy_file]);
    assert_eq!(
        vulkan_api_version_from_icds(env_from(&fallback_pairs), false, &[default_dir.path()], &[]),
        Some((1, 2))
    );

    // VK_ADD_DRIVER_FILES appends on top of overrides.
    let add_pairs = [
        ("VK_DRIVER_FILES", nv_override.as_os_str().to_os_string()),
        ("VK_ADD_DRIVER_FILES", add_file.as_os_str().to_os_string()),
    ];
    assert_eq!(
        vulkan_api_version_from_icds(env_from(&add_pairs), false, &[default_dir.path()], &[]),
        Some((1, 3))
    );

    // Nonexistent VK_DRIVER_FILES does not fall back to default dirs.
    let missing_pairs = [(
        "VK_DRIVER_FILES",
        OsString::from(override_dir.path().join("does-not-exist.json")),
    )];
    assert_eq!(
        vulkan_api_version_from_icds(env_from(&missing_pairs), false, &[default_dir.path()], &[]),
        None
    );

    // XDG_DATA_HOME is honored when no override is set.
    let xdg_root = tempfile::tempdir().unwrap();
    let xdg_icd_dir = xdg_root.path().join("vulkan/icd.d");
    std::fs::create_dir_all(&xdg_icd_dir).unwrap();
    write_icd(
        &xdg_icd_dir,
        "nvidia_icd.json",
        "libGLX_nvidia.so.0",
        "1.4.320",
    );
    let xdg_pairs = [("XDG_DATA_HOME", xdg_root.path().as_os_str().to_os_string())];
    assert_eq!(
        vulkan_api_version_from_icds(env_from(&xdg_pairs), false, &[], &[]),
        Some((1, 4))
    );
}

#[test]
fn scopes_distro_icds_to_present_pci_gpus() {
    let dir = tempfile::tempdir().unwrap();
    write_icd(
        dir.path(),
        "nvidia_icd.json",
        "libGLX_nvidia.so.0",
        "1.2.198",
    );
    write_icd(
        dir.path(),
        "nouveau_icd.x86_64.json",
        "/usr/lib64/libvulkan_nouveau.so",
        "1.4.311",
    );
    write_icd(
        dir.path(),
        "radeon_icd.x86_64.json",
        "/usr/lib64/libvulkan_radeon.so",
        "1.4.311",
    );
    write_icd(
        dir.path(),
        "intel_icd.x86_64.json",
        "/usr/lib64/libvulkan_intel.so",
        "1.4.311",
    );
    write_icd(
        dir.path(),
        "virtio_icd.x86_64.json",
        "/usr/lib64/libvulkan_virtio.so",
        "1.4.311",
    );
    write_icd(
        dir.path(),
        "lvp_icd.x86_64.json",
        "/usr/lib64/libvulkan_lvp.so",
        "1.4.311",
    );

    let dirs = [dir.path()];

    // Legacy NVIDIA proprietary GPU is not masked by distro Mesa ICDs.
    assert_eq!(
        vulkan_api_version_from_icds(empty_env, false, &dirs, &[gpu_hint("10de", Some("nvidia"))],),
        Some((1, 2))
    );

    // Nouveau/NVK kernel driver picks nouveau_icd instead of nvidia_icd.
    assert_eq!(
        vulkan_api_version_from_icds(
            empty_env,
            false,
            &dirs,
            &[gpu_hint("10de", Some("nouveau"))],
        ),
        Some((1, 4))
    );

    // Hybrid Intel + legacy NVIDIA picks the highest present hardware GPU.
    assert_eq!(
        vulkan_api_version_from_icds(
            empty_env,
            false,
            &dirs,
            &[
                gpu_hint("8086", Some("i915")),
                gpu_hint("10de", Some("nvidia")),
            ],
        ),
        Some((1, 4))
    );

    // VirtIO GPU in VM picks virtio_icd.
    assert_eq!(
        vulkan_api_version_from_icds(
            empty_env,
            false,
            &dirs,
            &[gpu_hint("1af4", Some("virtio-pci"))],
        ),
        Some((1, 4))
    );

    // Non-PCI / ARM SoC keeps non-software SoC ICDs.
    let arm_dir = tempfile::tempdir().unwrap();
    write_icd(
        arm_dir.path(),
        "broadcom_icd.aarch64.json",
        "/usr/lib/libvulkan_broadcom.so",
        "1.3.250",
    );
    write_icd(
        arm_dir.path(),
        "lvp_icd.aarch64.json",
        "/usr/lib/libvulkan_lvp.so",
        "1.4.363",
    );
    assert_eq!(
        vulkan_api_version_from_icds(empty_env, false, &[arm_dir.path()], &[]),
        Some((1, 3))
    );
}

#[cfg(unix)]
#[test]
fn reads_pci_gpu_hints_from_sysfs() {
    use super::vulkan::read_pci_gpu_hints;

    let root = tempfile::tempdir().unwrap();
    let drivers = tempfile::tempdir().unwrap();
    let nv_driver = drivers.path().join("nvidia");
    std::fs::create_dir_all(&nv_driver).unwrap();

    let gpu = root.path().join("0000:01:00.0");
    std::fs::create_dir_all(&gpu).unwrap();
    std::fs::write(gpu.join("class"), "0x030000\n").unwrap();
    std::fs::write(gpu.join("vendor"), "0x10de\n").unwrap();
    std::os::unix::fs::symlink(&nv_driver, gpu.join("driver")).unwrap();

    // Non-display PCI device is ignored.
    let net = root.path().join("0000:02:00.0");
    std::fs::create_dir_all(&net).unwrap();
    std::fs::write(net.join("class"), "0x020000\n").unwrap();
    std::fs::write(net.join("vendor"), "0x8086\n").unwrap();

    let hints = read_pci_gpu_hints(root.path());
    assert_eq!(hints, vec![gpu_hint("10de", Some("nvidia"))]);
}

#[test]
fn handles_malformed_json_and_missing_fields_safely() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("broken.json"), "{ not valid json").unwrap();
    std::fs::write(dir.path().join("empty.json"), "{}").unwrap();
    std::fs::write(
        dir.path().join("missing_version.json"),
        r#"{"ICD":{"library_path":"libGLX_nvidia.so.0"}}"#,
    )
    .unwrap();
    std::fs::write(
        dir.path().join("bad_version.json"),
        r#"{"ICD":{"library_path":"libGLX_nvidia.so.0","api_version":"not.a.ver"}}"#,
    )
    .unwrap();
    std::fs::write(
        dir.path().join("four_part.json"),
        r#"{"ICD":{"library_path":"libGLX_nvidia.so.0","api_version":"1.4.0.1"}}"#,
    )
    .unwrap();
    std::fs::write(dir.path().join("readme.txt"), "ignored").unwrap();

    assert_eq!(
        vulkan_api_version_from_icds(empty_env, false, &[dir.path()], &[]),
        None
    );
    assert_eq!(parse_api_version(""), None);
    assert_eq!(parse_api_version("1"), None);
    assert_eq!(parse_api_version("1.4.363.9"), None);
    assert_eq!(parse_api_version("1.4.363"), Some((1, 4, 363)));
    assert_eq!(parse_api_version("1.3"), Some((1, 3, 0)));

    // A valid sibling manifest is still parsed even when malformed siblings exist.
    write_icd(
        dir.path(),
        "radeon_icd.json",
        "libvulkan_radeon.so",
        "1.3.296",
    );
    assert_eq!(
        vulkan_api_version_from_icds(empty_env, false, &[dir.path()], &[]),
        Some((1, 3))
    );
}

#[tokio::test]
async fn vulkan_api_version_never_spawns_vulkaninfo() {
    // Calling vulkan_api_version() must resolve solely via ICD JSON manifests
    // and never trigger the lazy `vulkaninfo --summary` probe.
    let _ = vulkan_api_version().await;
    assert!(
        !has_probed_vulkan_details(),
        "vulkan_api_version() must not invoke vulkaninfo --summary"
    );
}

#[test]
fn formats_icd_only_and_probed_vulkan_info() {
    let icd_only = SystemInfo {
        vulkan: VulkanInfo {
            loader: true,
            icds: vec!["nvidia_icd.json".into()],
            icd_api_version: Some("1.4.303".into()),
            instance_version: None,
            devices: Vec::new(),
        },
        ..Default::default()
    };
    let text = format(&icd_only);
    assert!(text.contains("Vulkan: available (ICD 1.4.303)\n"), "{text}");

    let probed = SystemInfo {
        vulkan: VulkanInfo {
            loader: true,
            icds: vec!["radeon_icd.json".into()],
            icd_api_version: Some("1.4.363".into()),
            instance_version: Some("1.4.341".into()),
            devices: vec![(
                "AMD Radeon RX 7900 XTX (RADV NAVI31)".into(),
                "1.4.354".into(),
            )],
        },
        ..Default::default()
    };
    let text = format(&probed);
    assert!(
        text.contains(
            "Vulkan: available (instance 1.4.341)\n  AMD Radeon RX 7900 XTX (RADV NAVI31): 1.4.354\n"
        ),
        "{text}"
    );
}
