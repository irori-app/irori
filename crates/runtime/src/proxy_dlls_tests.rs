use super::*;

#[test]
fn detects_only_wine_builtin_proxies_and_ignores_non_system_dlls() {
    let dir = tempfile::tempdir().unwrap();
    let bin_dir = dir.path().join("Binaries").join("Win64");
    fs::create_dir_all(&bin_dir).unwrap();
    let exe = bin_dir.join("Game-Win64-Shipping.exe");
    fs::write(&exe, b"").unwrap();

    fs::write(bin_dir.join("d3d8.dll"), b"").unwrap();
    fs::write(bin_dir.join("d3d9.dll"), b"").unwrap();
    fs::write(bin_dir.join("d3d12.dll"), b"").unwrap();
    fs::write(bin_dir.join("msimg32.dll"), b"").unwrap();
    fs::write(bin_dir.join("winmm.dll"), b"").unwrap();
    fs::write(bin_dir.join("dinput8.dll"), b"").unwrap();

    fs::write(bin_dir.join("dacom.dll"), b"").unwrap();
    fs::write(bin_dir.join("dacom.ini"), b"").unwrap();
    fs::write(bin_dir.join("dxwrapper.dll"), b"").unwrap();
    fs::write(bin_dir.join("dxwrapper.ini"), b"").unwrap();
    fs::write(bin_dir.join("flplusplus.dll"), b"").unwrap();
    fs::write(bin_dir.join("flplusplus.cfg"), b"").unwrap();
    fs::write(bin_dir.join("CustomModHook64.dll"), b"").unwrap();
    fs::write(bin_dir.join("CustomModHook64.asi"), b"").unwrap();
    fs::write(bin_dir.join("vorbisfile.dll"), b"").unwrap();
    fs::write(bin_dir.join("vorbisfile.ini"), b"").unwrap();

    fs::write(bin_dir.join("vcruntime140.dll"), b"").unwrap();
    fs::write(bin_dir.join("UnityPlayer.dll"), b"").unwrap();
    fs::write(bin_dir.join("d3dcompiler_47.dll"), b"").unwrap();
    fs::write(bin_dir.join("GameCore.dll"), b"").unwrap();

    fs::write(bin_dir.join("dxgi.dll"), b"").unwrap();

    let detected = detect_local_proxy_dlls(dir.path(), Some(&exe), &[String::from("dxgi.dll")]);
    assert_eq!(
        detected,
        vec!["d3d12", "d3d8", "d3d9", "dinput8", "msimg32", "winmm"]
    );
}
