use super::*;

fn thin(cpu: u32) -> Vec<u8> {
    let mut b = vec![0xcf, 0xfa, 0xed, 0xfe];
    b.extend(cpu.to_le_bytes());
    b.extend([0; 24]);
    b
}

fn fat(cpus: &[u32]) -> Vec<u8> {
    let mut b = 0xcafe_babe_u32.to_be_bytes().to_vec();
    b.extend((cpus.len() as u32).to_be_bytes());
    for cpu in cpus {
        b.extend(cpu.to_be_bytes());
        b.extend([0; 16]);
    }
    b
}

#[test]
fn reads_thin_and_universal_headers() {
    assert_eq!(
        mach_o_arches(&thin(CPU_TYPE_X86_64)),
        Some(vec![MachArch::X86_64])
    );
    assert_eq!(
        mach_o_arches(&thin(CPU_TYPE_ARM64)),
        Some(vec![MachArch::Arm64])
    );
    assert_eq!(
        mach_o_arches(&fat(&[CPU_TYPE_X86_64, CPU_TYPE_ARM64])),
        Some(vec![MachArch::X86_64, MachArch::Arm64])
    );
    let mut fat64 = 0xcafe_babf_u32.to_be_bytes().to_vec();
    fat64.extend(1u32.to_be_bytes());
    fat64.extend(CPU_TYPE_X86_64.to_be_bytes());
    fat64.extend([0; 28]);
    assert_eq!(mach_o_arches(&fat64), Some(vec![MachArch::X86_64]));
}

#[test]
fn refuses_what_isnt_a_mac_program() {
    assert_eq!(mach_o_arches(b"#!/bin/sh\necho hi\n"), None);
    assert_eq!(mach_o_arches(b"\x7fELF\x02\x01\x01"), None);
    assert_eq!(mach_o_arches(&[0xcf, 0xfa]), None);
    // A Java class file: the fat magic with a version where the count is.
    let mut class = 0xcafe_babe_u32.to_be_bytes().to_vec();
    class.extend([0, 0, 0, 52]);
    assert_eq!(mach_o_arches(&class), None);
    // A universal header cut short.
    let mut cut = fat(&[CPU_TYPE_X86_64, CPU_TYPE_ARM64]);
    cut.truncate(20);
    assert_eq!(mach_o_arches(&cut), None);
}

#[cfg(target_os = "macos")]
#[test]
fn reads_this_macs_own_programs() {
    // macOS's own programs are universal: Apple silicon and Intel code.
    let arches = file_arches(Path::new("/usr/bin/true")).unwrap();
    assert!(arches.contains(&MachArch::Arm64), "{arches:?}");
    assert!(!wants_rosetta(&arches, false));
}

#[test]
fn rosetta_for_intel_only_code_or_when_asked() {
    use MachArch::*;
    assert!(wants_rosetta(&[X86_64], false));
    assert!(!wants_rosetta(&[Arm64], false));
    assert!(!wants_rosetta(&[Arm64], true));
    assert!(!wants_rosetta(&[X86_64, Arm64], false));
    assert!(wants_rosetta(&[X86_64, Arm64], true));
}

#[test]
fn wraps_the_game_program_even_behind_a_wrapper() {
    let dir = tempfile::tempdir().unwrap();
    let intel = dir.path().join("Game");
    std::fs::write(&intel, thin(CPU_TYPE_X86_64)).unwrap();
    let universal = dir.path().join("Universal");
    std::fs::write(&universal, fat(&[CPU_TYPE_X86_64, CPU_TYPE_ARM64])).unwrap();

    let (cmd, wrapped) = wrap(CommandSpec::new(&intel).arg("-windowed"), None, false);
    assert!(wrapped);
    assert_eq!(cmd.program, PathBuf::from(ARCH));
    assert_eq!(
        cmd.args,
        [
            "-x86_64".into(),
            intel.clone().into_os_string(),
            "-windowed".into()
        ]
    );

    let (cmd, wrapped) = wrap(
        CommandSpec::new("/usr/bin/env")
            .arg("FOO=1")
            .arg(&intel)
            .env("K", "V"),
        Some(dir.path()),
        false,
    );
    assert!(wrapped);
    assert_eq!(cmd.program, PathBuf::from("/usr/bin/env"));
    assert_eq!(cmd.args[1], std::ffi::OsString::from(ARCH));
    assert_eq!(cmd.env["K"], "V");

    let (cmd, wrapped) = wrap(CommandSpec::new(&universal), None, false);
    assert!(!wrapped);
    assert_eq!(cmd.program, universal);
    let (_, wrapped) = wrap(CommandSpec::new(&universal), None, true);
    assert!(wrapped);
}

#[test]
fn resolves_an_app_bundle_before_wrapping_it() {
    let dir = tempfile::tempdir().unwrap();
    let bundle = dir.path().join("Game.app");
    std::fs::create_dir_all(bundle.join("Contents/MacOS")).unwrap();
    let exe = bundle.join("Contents/MacOS/Game");
    std::fs::write(&exe, thin(CPU_TYPE_X86_64)).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let mut info = plist::Dictionary::new();
    info.insert(
        "CFBundleExecutable".into(),
        plist::Value::String("Game".into()),
    );
    plist::Value::Dictionary(info)
        .to_file_xml(bundle.join("Contents/Info.plist"))
        .unwrap();
    let (cmd, wrapped) = wrap(CommandSpec::new(&bundle), Some(dir.path()), false);
    if cfg!(unix) {
        assert!(wrapped);
        assert_eq!(cmd.program, PathBuf::from(ARCH));
        assert_eq!(cmd.args[1], exe.into_os_string());
    }
}

#[test]
fn leaves_commands_without_a_mac_program_alone() {
    let (cmd, wrapped) = wrap(CommandSpec::new("steam").arg("-applaunch"), None, true);
    assert!(!wrapped);
    assert_eq!(cmd.program, PathBuf::from("steam"));
}
