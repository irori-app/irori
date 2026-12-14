use super::*;

fn rec() -> InstalledRecord {
    InstalledRecord {
        app_name: "1423049311".into(),
        install_path: "/g/CP".into(),
        language: Some("en-US".into()),
        version: "2.5".into(),
        build_id: Some("600".into()),
        installed_dlcs: vec!["1256837418".into()],
        ..Default::default()
    }
}

#[test]
fn script_interpreter_setup() {
    let support_dir = tempfile::tempdir().unwrap();
    let m = serde_json::json!({"version": 2, "scriptInterpreter": true,
        "dependencies": ["MSVC2015"],
        "products": [{"productId": "1423049311"}, {"productId": "1256837418"}, {"productId": "999"}]});
    // Missing support dir (imported or Galaxy-owned install) produces no setup commands.
    let missing = setup_commands(&SetupInputs {
        manifest: &m,
        rec: &rec(),
        support_dir: &support_dir.path().join("missing"),
        redist_dir: Path::new("/r"),
    });
    assert!(missing.is_empty());

    let cmds = setup_commands(&SetupInputs {
        manifest: &m,
        rec: &rec(),
        support_dir: support_dir.path(),
        redist_dir: Path::new("/r"),
    });
    assert_eq!(cmds.len(), 2);
    assert_eq!(
        cmds[0].exe,
        PathBuf::from("/r/__redist/ISI/scriptinterpreter.exe")
    );
    assert!(
        cmds[0].args.contains(
            &(if cfg!(windows) {
                r"/DIR=\g\CP"
            } else {
                r"/DIR=Z:\g\CP"
            })
            .to_string()
        )
    );
    assert!(cmds[0].args.contains(&"/Language=English".to_string()));
    assert!(cmds[0].args.contains(&"/ProductId=1423049311".to_string()));
    assert!(cmds[0].args.contains(&"/buildId=600".to_string()));
    assert!(cmds[0].args.contains(&format!(
        "/supportDir={}",
        to_windows_path(support_dir.path())
    )));
    assert!(cmds[1].args.contains(&"/ProductId=1256837418".to_string()));
}

#[test]
fn temp_executable_and_v1_setup() {
    let m = serde_json::json!({"version": 2, "products": [
        {"productId": "1423049311", "temp_executable": "setup.exe"},
        {"productId": "1256837418", "temp_executable": ""}]});
    let cmds = setup_commands(&SetupInputs {
        manifest: &m,
        rec: &rec(),
        support_dir: Path::new("/s"),
        redist_dir: Path::new("/r"),
    });
    assert_eq!(cmds.len(), 1);
    assert_eq!(cmds[0].exe, PathBuf::from("/s/1423049311/setup.exe"));
    assert!(cmds[0].args.contains(&"/Language=english".to_string()));

    let d = tempfile::tempdir().unwrap();
    let v1 = serde_json::json!({"version": 1, "product": {"timestamp": 123, "support_commands": [
        {"languages": ["Neutral"], "gameID": "1423049311", "executable": "/support.exe"},
        {"languages": ["English"], "gameID": "1423049311", "executable": "\\sub\\lang_setup.exe"},
        {"languages": ["Neutral"], "gameID": "1423049311", "executable": "/../escape.exe"},
        {"languages": ["German"], "gameID": "1", "executable": "x.exe"}]}});
    let cmds = setup_commands(&SetupInputs {
        manifest: &v1,
        rec: &rec(),
        support_dir: d.path(),
        redist_dir: Path::new("/r"),
    });
    assert_eq!(cmds.len(), 2);
    assert_eq!(cmds[0].exe, d.path().join("1423049311").join("support.exe"));
    assert!(cmds[0].args.contains(&"/ProductId=1423049311".to_string()));
    assert!(cmds[0].args.contains(&"/buildId=123".to_string()));
    assert_eq!(
        cmds[1].exe,
        d.path()
            .join("1423049311")
            .join("sub")
            .join("lang_setup.exe")
    );
}

#[test]
fn redist_manifest_logic() {
    let m: RedistRecord = serde_json::from_value(serde_json::json!({
        "build_id": 5,
        "depots": [
            {"dependencyId": "ISI", "executable": {"path": "__redist/ISI/scriptinterpreter.exe", "arguments": ""}, "readableName": "ISI"},
            {"dependencyId": "MSVC2015", "executable": {"path": "__redist/MSVC2015/vc_redist.x86.exe", "arguments": "/install /quiet"}, "readableName": "VC 2015"},
            {"dependencyId": "PHYSXLEGACY", "executable": {"path": "__redist/PhysX/p.msi", "arguments": "/x"}},
            {"dependencyId": "DOSBOX", "executable": {"path": "", "arguments": ""}}],
        "HGLInstalled": ["ISI"]})).unwrap();
    assert_eq!(m.build_id, "5");
    assert_eq!(
        missing_redist(&m, &["ISI".into(), "MSVC2015".into(), "DOSBOX".into()]),
        vec!["MSVC2015"]
    );
    let (exe, args) = redist_command(Path::new("/r"), m.depot("MSVC2015").unwrap()).unwrap();
    assert_eq!(
        Path::new(&exe),
        Path::new("/r/__redist/MSVC2015/vc_redist.x86.exe")
    );
    assert_eq!(args, vec!["/install", "/quiet"]);
    let (exe, args) = redist_command(Path::new("/r"), m.depot("PHYSXLEGACY").unwrap()).unwrap();
    assert_eq!(exe, "msiexec");
    assert_eq!(args[0], "/i");
    assert_eq!(Path::new(&args[1]), Path::new("/r/__redist/PhysX/p.msi"));
    assert_eq!(&args[2..], ["/x", "/qb"]);
    assert!(redist_command(Path::new("/r"), m.depot("DOSBOX").unwrap()).is_none());
}

#[test]
fn required_list_from_build_records() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(
        d.path().join("1.json"),
        r#"{"meta":{"version":2,"dependencies":["MSVC2015"]}}"#,
    )
    .unwrap();
    std::fs::write(
        d.path().join("2.json"),
        r#"{"meta":{"version":1,"product":{"depots":[{"redist":"DX9"}]}}}"#,
    )
    .unwrap();
    assert_eq!(
        required_redist_list(d.path()),
        vec!["DX9", "ISI", "MSVC2015"]
    );
    assert_eq!(required_redist_list(&d.path().join("none")), vec!["ISI"]);
    assert_eq!(setup_key(&rec()), "600|/g/CP");
}
