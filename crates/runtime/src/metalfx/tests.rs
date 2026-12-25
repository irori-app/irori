use super::*;

fn touch(path: &Path, bytes: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

#[test]
fn finds_what_the_build_ships() {
    let dir = tempfile::tempdir().unwrap();
    let wine = WineInstallation {
        bin: dir.path().join("bin/wine64").to_string_lossy().into_owned(),
        ..Default::default()
    };
    let dirs = build_dirs(&wine);
    assert_eq!(find_translation(&dirs), None);

    // DXMT without its NVIDIA extension DLLs can't.
    let dxmt = dir.path().join("lib/wine/x86_64-windows");
    touch(&dxmt.join("winemetal.dll"), b"dxmt");
    assert_eq!(find_translation(&dirs), None);
    touch(&dxmt.join("nvngx.dll"), b"ngx");
    touch(&dxmt.join("nvapi64.dll"), b"nvapi");
    assert!(matches!(
        find_translation(&dirs),
        Some(Translation::Dxmt { .. })
    ));

    // D3DMetal's file wins.
    touch(
        &dir.path().join("lib/external/nvngx-on-metalfx.dll"),
        b"d3dm",
    );
    let found = find_translation(&dirs).unwrap();
    assert_eq!(found.switch(), "D3DM_ENABLE_METALFX");
    assert!(matches!(found, Translation::D3dMetal { .. }));
}

#[test]
fn installs_and_takes_back_exactly_what_it_wrote() {
    let dir = tempfile::tempdir().unwrap();
    let build = dir.path().join("build");
    touch(&build.join("nvngx-on-metalfx.dll"), b"metalfx ngx");
    touch(&build.join("nvapi64.dll"), b"nvapi 3");
    let prefix = dir.path().join("pfx");
    let sys = system32(&prefix);
    // Wine's own placeholder is there before.
    touch(&sys.join("nvapi64.dll"), b"wine placeholder");
    let found = find_translation(std::slice::from_ref(&build)).unwrap();

    let record = install_files(&prefix, &found).unwrap();
    assert_eq!(
        std::fs::read(sys.join("nvngx.dll")).unwrap(),
        b"metalfx ngx"
    );
    assert_eq!(
        std::fs::read(sys.join("_nvngx.dll")).unwrap(),
        b"metalfx ngx"
    );
    assert_eq!(std::fs::read(sys.join("nvapi64.dll")).unwrap(), b"nvapi 3");
    assert_eq!(record.files.len(), 3);
    assert!(
        record
            .files
            .iter()
            .find(|w| w.name == "nvapi64.dll")
            .unwrap()
            .kept
    );
    // Again: nothing to do, the placeholder stays set aside once.
    assert_eq!(install_files(&prefix, &found).unwrap(), record);

    // The user replaced one file since: it stays.
    touch(&sys.join("_nvngx.dll"), b"the user's own");
    let removed = remove_files(&prefix).unwrap().unwrap();
    assert_eq!(removed.files.len(), 3);
    assert!(!sys.join("nvngx.dll").exists());
    assert_eq!(
        std::fs::read(sys.join("_nvngx.dll")).unwrap(),
        b"the user's own"
    );
    assert_eq!(
        std::fs::read(sys.join("nvapi64.dll")).unwrap(),
        b"wine placeholder"
    );
    assert!(!sys.join(format!("nvapi64.dll{KEPT}")).exists());
}

#[test]
fn switch_and_dll_preferences_join_the_users_overrides() {
    let mut vars = EnvMap::new();
    vars.insert("WINEDLLOVERRIDES".into(), "dxgi=n,b;nvapi64=b".into());
    Applied::default().add_to(&mut vars);
    assert_eq!(vars.len(), 1);
    Applied {
        switch: Some("DXMT_ENABLE_NVEXT"),
        unavailable: None,
    }
    .add_to(&mut vars);
    assert_eq!(vars["DXMT_ENABLE_NVEXT"], "1");
    let overrides = &vars["WINEDLLOVERRIDES"];
    assert!(overrides.contains("dxgi=n,b"), "{overrides}");
    assert!(overrides.contains("nvapi64=n,b"), "{overrides}");
    assert!(!overrides.contains("nvapi64=b"), "{overrides}");
    assert!(overrides.contains("_nvngx=n,b"), "{overrides}");

    let (mut d3dm, mut a) = (EnvMap::new(), Applied::default());
    a.switch = Some("D3DM_ENABLE_METALFX");
    a.add_to(&mut d3dm);
    let o = &d3dm["WINEDLLOVERRIDES"];
    assert!(d3dm["D3DM_ENABLE_METALFX"] == "1" && o.contains("nvapi64=n") && !o.contains("n,b"));
}

#[test]
fn nothing_to_remove_without_a_record() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(remove_files(dir.path()).unwrap(), None);
}

#[test]
fn reads_the_ngx_path_from_system_reg() {
    let reg = "WINE REGISTRY Version 2\n\n[Software\\\\NVIDIA Corporation\\\\Global\\\\NGXCore] 1700000000\n#time=1da\n\"FullPath\"=\"C:\\\\Windows\\\\System32\"\n";
    assert!(ngx_path_in(reg));
    assert!(!ngx_path_in(
        "[Software\\\\NVIDIA Corporation\\\\Global] 1\n\"FullPath\"=\"x\"\n"
    ));
    assert!(!ngx_path_in(""));
}
