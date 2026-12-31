use super::*;

fn base(dir: &Path) -> Manifest {
    Manifest {
        kind: GraphicsMod::Reshade,
        version: "6.8.0".into(),
        exe: dir.join("Game.exe"),
        machine: Machine::X64,
        api: Api::Dxgi,
        dll: "dxgi.dll".into(),
        dir: dir.to_path_buf(),
        enabled: true,
        complete: false,
        overrides: vec!["dxgi".into(), "d3dcompiler_47".into()],
        files: Vec::new(),
        created_dirs: Vec::new(),
        addon: false,
        source: None,
        optiscaler: None,
        backups: Vec::new(),
    }
}

fn plan() -> Vec<Planned> {
    vec![
        Planned::new("dxgi.dll", b"reshade".to_vec(), Existing::Refuse),
        Planned::new("d3dcompiler_47.dll", b"compiler".to_vec(), Existing::Keep),
        Planned::new("ReShade.ini", b"[GENERAL]\r\n".to_vec(), Existing::Keep),
        Planned::new(
            "reshade-shaders/Shaders/Deband.fx",
            b"shader".to_vec(),
            Existing::Keep,
        ),
        Planned::new(
            "reshade-shaders/Textures/x.png",
            b"png".to_vec(),
            Existing::Keep,
        ),
    ]
}

fn allow(_: &Path) -> Result<()> {
    Ok(())
}

#[test]
fn installs_disables_and_removes_keeping_changed_files() {
    let game = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let journal = state.path().join("legendary/Game.json");
    // The game ships its own compiler: left alone and unrecorded.
    std::fs::write(game.path().join("d3dcompiler_47.dll"), b"game's").unwrap();

    let mut m = apply(&journal, base(game.path()), plan(), &|| false).unwrap();
    assert!(m.complete);
    assert_eq!(m.files.len(), 4);
    assert_eq!(
        m.created_dirs,
        [
            PathBuf::from("reshade-shaders"),
            PathBuf::from("reshade-shaders/Shaders"),
            PathBuf::from("reshade-shaders/Textures"),
        ]
    );
    assert_eq!(load(&journal).unwrap().as_ref(), Some(&m));
    assert_eq!(
        std::fs::read(game.path().join("dxgi.dll")).unwrap(),
        b"reshade"
    );

    set_enabled(&journal, &mut m, false).unwrap();
    assert!(!game.path().join("dxgi.dll").exists());
    assert!(game.path().join("dxgi.dll.irori-disabled").exists());
    assert!(!load(&journal).unwrap().unwrap().enabled);

    // ReShade saved its settings and the user a preset and a shader.
    std::fs::write(game.path().join("ReShade.ini"), b"[GENERAL]\r\nchanged\r\n").unwrap();
    std::fs::write(game.path().join("ReShadePreset.ini"), b"preset").unwrap();
    std::fs::write(game.path().join("reshade-shaders/Shaders/Mine.fx"), b"mine").unwrap();

    let report = remove(&journal, &m, &allow).unwrap();
    assert_eq!(report.removed, 3);
    assert_eq!(report.kept, [PathBuf::from("ReShade.ini")]);
    assert!(!game.path().join("dxgi.dll.irori-disabled").exists());
    assert!(
        !game
            .path()
            .join("reshade-shaders/Shaders/Deband.fx")
            .exists()
    );
    assert!(!game.path().join("reshade-shaders/Textures").exists());
    assert!(game.path().join("reshade-shaders/Shaders/Mine.fx").exists());
    assert_eq!(
        std::fs::read(game.path().join("d3dcompiler_47.dll")).unwrap(),
        b"game's"
    );
    assert!(game.path().join("ReShade.ini").exists());
    assert!(game.path().join("ReShadePreset.ini").exists());
    assert!(load(&journal).unwrap().is_none());
}

#[test]
fn refuses_a_dll_that_is_not_ours() {
    let game = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let journal = state.path().join("g.json");
    std::fs::write(game.path().join("dxgi.dll"), b"dxvk").unwrap();
    let err = apply(&journal, base(game.path()), plan(), &|| false).unwrap_err();
    assert!(matches!(
        ReshadeError::of(&err),
        Some(ReshadeError::DllTaken { .. })
    ));
    assert_eq!(
        std::fs::read(game.path().join("dxgi.dll")).unwrap(),
        b"dxvk"
    );
    assert!(!game.path().join("ReShade.ini").exists());
    assert!(!journal.exists());
}

/// Bytes that pass for a ReShade DLL: a PE header and the product name
/// in UTF-16LE.
fn fake_reshade() -> Vec<u8> {
    let mut bytes = crate::pe::tests::build_pe(0x8664, &[], &[]);
    bytes.extend("ReShade".encode_utf16().flat_map(u16::to_le_bytes));
    bytes
}

#[test]
fn a_reshade_installed_by_hand_can_be_taken_over() {
    let game = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let journal = state.path().join("g.json");
    std::fs::write(game.path().join("dxgi.dll"), fake_reshade()).unwrap();
    std::fs::write(game.path().join("ReShade.ini"), b"mine").unwrap();
    assert!(is_reshade_dll(&game.path().join("dxgi.dll")));

    let err = apply(&journal, base(game.path()), plan(), &|| false).unwrap_err();
    assert!(matches!(
        ReshadeError::of(&err),
        Some(ReshadeError::ManualInstall { name }) if name == "dxgi.dll"
    ));
    assert!(!journal.exists());

    let mut adopt = plan();
    adopt[0].existing = Existing::Adopt;
    let m = apply(&journal, base(game.path()), adopt, &|| false).unwrap();
    assert!(m.switch_record().is_some());
    assert_eq!(
        std::fs::read(game.path().join("dxgi.dll")).unwrap(),
        b"reshade"
    );
    // The user's settings stay theirs.
    assert_eq!(
        std::fs::read(game.path().join("ReShade.ini")).unwrap(),
        b"mine"
    );

    // Taking over never reaches a DLL that isn't ReShade.
    let other = tempfile::tempdir().unwrap();
    std::fs::write(other.path().join("dxgi.dll"), b"dxvk").unwrap();
    let mut adopt = plan();
    adopt[0].existing = Existing::Adopt;
    let err = apply(
        &state.path().join("o.json"),
        base(other.path()),
        adopt,
        &|| false,
    )
    .unwrap_err();
    assert!(matches!(
        ReshadeError::of(&err),
        Some(ReshadeError::DllTaken { .. })
    ));
}

#[test]
fn files_an_update_deleted_are_put_back() {
    let game = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let journal = state.path().join("g.json");
    let mut m = apply(&journal, base(game.path()), plan(), &|| false).unwrap();
    assert!(missing(&m).is_empty());
    // The store's file check removed the files it doesn't know.
    std::fs::remove_file(game.path().join("dxgi.dll")).unwrap();
    std::fs::remove_file(game.path().join("d3dcompiler_47.dll")).unwrap();
    let gone: Vec<PathBuf> = missing(&m).into_iter().map(|f| f.path).collect();
    assert_eq!(
        gone,
        [
            PathBuf::from("dxgi.dll"),
            PathBuf::from("d3dcompiler_47.dll")
        ]
    );
    let bytes = vec![
        (PathBuf::from("dxgi.dll"), b"reshade".to_vec()),
        // Not what was installed: left out.
        (PathBuf::from("d3dcompiler_47.dll"), b"another".to_vec()),
    ];
    assert_eq!(restore(&m, &bytes).unwrap(), 1);
    assert_eq!(
        std::fs::read(game.path().join("dxgi.dll")).unwrap(),
        b"reshade"
    );
    assert!(!game.path().join("d3dcompiler_47.dll").exists());

    // A turned-off install comes back turned off.
    set_enabled(&journal, &mut m, false).unwrap();
    std::fs::remove_file(m.dll_path()).unwrap();
    assert_eq!(restore(&m, &bytes).unwrap(), 1);
    assert!(m.dll_path().exists());
    assert!(!game.path().join("dxgi.dll").exists());
}

#[test]
fn a_cancelled_install_undoes_its_writes() {
    let game = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let journal = state.path().join("g.json");
    let calls = std::cell::Cell::new(0);
    let err = apply(&journal, base(game.path()), plan(), &|| {
        calls.set(calls.get() + 1);
        calls.get() > 3
    })
    .unwrap_err();
    assert!(irori_runtime::is_cancelled(&err));
    let left: Vec<_> = std::fs::read_dir(game.path()).unwrap().flatten().collect();
    assert!(left.is_empty(), "{left:?}");
    assert!(!journal.exists());
}

#[test]
fn a_disabled_dll_cannot_be_shadowed() {
    let game = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let journal = state.path().join("g.json");
    let mut m = apply(&journal, base(game.path()), plan(), &|| false).unwrap();
    set_enabled(&journal, &mut m, false).unwrap();
    // Something else installed a dxgi.dll meanwhile.
    std::fs::write(game.path().join("dxgi.dll"), b"other").unwrap();
    assert!(set_enabled(&journal, &mut m, true).is_err());
    assert!(!m.enabled);
    let report = remove(&journal, &m, &allow).unwrap();
    assert_eq!(
        std::fs::read(game.path().join("dxgi.dll")).unwrap(),
        b"other"
    );
    assert!(!game.path().join("dxgi.dll.irori-disabled").exists());
    assert!(report.kept.is_empty());
}

#[test]
fn records_never_reach_outside_the_folder() {
    let game = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let journal = state.path().join("g.json");
    let mut m = base(game.path());
    m.files.push(FileRecord {
        path: PathBuf::from("../outside.txt"),
        sha256: String::new(),
        size: 0,
    });
    json_store::write(&journal, &m).unwrap();
    assert!(load(&journal).is_err());
    assert!(remove(&journal, &m, &allow).is_err());
}

#[test]
fn the_guard_is_asked_first() {
    let game = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let journal = state.path().join("g.json");
    let m = apply(&journal, base(game.path()), plan(), &|| false).unwrap();
    let refuse = |_: &Path| -> Result<()> { bail!("refused") };
    assert!(remove(&journal, &m, &refuse).is_err());
    assert!(game.path().join("dxgi.dll").exists());
    assert!(journal.exists());
}

/// A manifest Irori wrote before it knew other graphics mods.
const OLD_MANIFEST: &str = r#"{
  "version": "6.7.3",
  "exe": "/games/Game/Game.exe",
  "machine": "x64",
  "api": "dxgi",
  "dll": "dxgi.dll",
  "dir": "/games/Game",
  "enabled": true,
  "complete": true,
  "overrides": ["dxgi", "d3dcompiler_47"],
  "files": [{"path": "dxgi.dll", "sha256": "ab", "size": 2}],
  "createdDirs": ["reshade-shaders"]
}"#;

#[test]
fn manifests_written_before_other_mods_read_as_reshade() {
    let m: Manifest = serde_json::from_str(OLD_MANIFEST).unwrap();
    assert_eq!(m.kind, GraphicsMod::Reshade);
    assert_eq!(m.version, "6.7.3");
    assert_eq!(m.dll, "dxgi.dll");
    assert_eq!(m.files.len(), 1);
    assert!(m.backups.is_empty());
    // Written back, a ReShade manifest keeps the shape it had.
    let back = serde_json::to_value(&m).unwrap();
    assert_eq!(
        back,
        serde_json::from_str::<serde_json::Value>(OLD_MANIFEST).unwrap()
    );
}

#[test]
fn an_addon_install_round_trips() {
    let game = tempfile::tempdir().unwrap();
    let mut m = base(game.path());
    m.kind = GraphicsMod::Renodx;
    m.dll = "renodx-game.addon64".into();
    m.overrides.clear();
    m.source = Some(ModSource {
        id: "game".into(),
        title: "Game".into(),
    });
    let json = serde_json::to_value(&m).unwrap();
    assert_eq!(json["kind"], "renodx");
    assert_eq!(json["source"]["id"], "game");
    assert!(json.get("addon").is_none());
    assert!(json.get("backups").is_none());
    assert_eq!(serde_json::from_value::<Manifest>(json).unwrap(), m);

    let mut reshade = base(game.path());
    reshade.addon = true;
    let json = serde_json::to_value(&reshade).unwrap();
    assert_eq!(json["addon"], true);
    assert!(json.get("kind").is_none());
    assert_eq!(serde_json::from_value::<Manifest>(json).unwrap(), reshade);
}

#[test]
fn unknown_fields_of_a_newer_irori_are_ignored() {
    let mut v: serde_json::Value = serde_json::from_str(OLD_MANIFEST).unwrap();
    v["somethingNew"] = serde_json::json!({"a": 1});
    let m: Manifest = serde_json::from_value(v).unwrap();
    assert_eq!(m.kind, GraphicsMod::Reshade);
}

#[test]
fn staged_files_copy_from_disk_and_round_trip_optiscaler_manifest() {
    use crate::optiscaler::{GpuDriverMode, OptiscalerChannel, OptiscalerConfig, ProxyDll};

    let game = tempfile::tempdir().unwrap();
    let stage = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let journal = state.path().join("optiscaler/legendary/Game.json");

    let dll_src = stage.path().join("OptiScaler.dll");
    std::fs::write(&dll_src, b"optiscaler-binary-payload").unwrap();

    let mut m = base(game.path());
    m.kind = GraphicsMod::Optiscaler;
    m.version = "v0.7.7".into();
    m.dll = "winmm.dll".into();
    m.overrides = vec!["winmm".into(), "nvapi64".into()];
    m.optiscaler = Some(OptiscalerConfig {
        channel: OptiscalerChannel::Nightly,
        gpu_driver: GpuDriverMode::MesaAuto,
        proxy_dll: ProxyDll::Winmm,
        enable_optipatcher: true,
        ..Default::default()
    });

    let files = vec![
        StagedFile::from_file("winmm.dll", &dll_src, Existing::Refuse),
        StagedFile::from_bytes("OptiScaler.ini", b"[Plugins]\n".to_vec(), Existing::Keep),
    ];
    let installed = apply_staged(&journal, m, files, &|| false).unwrap();
    assert!(installed.complete);
    assert_eq!(
        std::fs::read(game.path().join("winmm.dll")).unwrap(),
        b"optiscaler-binary-payload"
    );
    let reloaded = load(&journal).unwrap().unwrap();
    assert_eq!(reloaded, installed);
    assert_eq!(
        reloaded.optiscaler.as_ref().unwrap().proxy_dll,
        ProxyDll::Winmm
    );
}
