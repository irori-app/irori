use super::*;

fn build(root: &Path, name: &str) -> (String, PathBuf) {
    let dir = root.join("irori/proton").join(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("proton"), "").unwrap();
    (name.to_string(), dir)
}

// Steam's compatibility tools are a Linux part.
#[cfg(unix)]
#[test]
fn registers_builds_steam_doesnt_have_yet() {
    let dir = tempfile::tempdir().unwrap();
    let builds = vec![
        build(dir.path(), "GE-Proton10-20"),
        build(dir.path(), "GE-Proton-latest"),
        build(dir.path(), "GE-Proton9-27"),
    ];
    // Installed into Steam directly: not registered again.
    let present: HashSet<String> = ["GE-Proton9-27".to_string()].into();
    let regs = wanted(&builds, &present);
    assert_eq!(
        regs.iter().map(|r| r.folder.as_str()).collect::<Vec<_>>(),
        ["irori-GE-Proton10-20", "irori-GE-Proton-latest"]
    );
    let vdf = tool_vdf(&regs[0]);
    assert!(vdf.contains("\"GE-Proton10-20\""));
    assert!(vdf.contains("\"display_name\" \"GE-Proton10-20 (Irori)\""));
    assert!(vdf.contains(&format!("\"install_path\" \"{}\"", builds[0].1.display())));
    // Irori's VDF reader takes it back as one tool.
    let doc = crate::vdf::parse(&vdf);
    let tools = doc
        .get("compatibilitytools")
        .and_then(|c| c.get("compat_tools"))
        .unwrap();
    assert!(tools.get("GE-Proton10-20").is_some());
}

#[test]
fn quotes_paths_for_vdf() {
    let reg = Registration {
        folder: "irori-x".into(),
        name: "x".into(),
        install_path: PathBuf::from(r#"/home/a "b"\c"#),
    };
    assert!(tool_vdf(&reg).contains(r#""/home/a \"b\"\\c""#));
}

#[test]
fn applies_and_removes_only_irori_registrations() {
    let dir = tempfile::tempdir().unwrap();
    let tools = dir.path().join("compatibilitytools.d");
    // A tool the user installed, even one named like Irori's.
    std::fs::create_dir_all(tools.join("GE-Proton9-1")).unwrap();
    std::fs::create_dir_all(tools.join("irori-mine")).unwrap();
    let builds = vec![
        build(dir.path(), "GE-Proton10-20"),
        build(dir.path(), "GE-Proton10-19"),
    ];
    let regs = wanted(&builds, &HashSet::new());
    let changes = apply(&tools, &regs, &AppSettings::default()).unwrap();
    assert_eq!(changes.added.len(), 2);
    assert!(
        tools
            .join("irori-GE-Proton10-20/compatibilitytool.vdf")
            .is_file()
    );
    // Applying again changes nothing.
    assert_eq!(
        apply(&tools, &regs, &AppSettings::default()).unwrap(),
        Changes::default()
    );
    // A removed build's registration leaves with it.
    let changes = apply(&tools, &regs[..1], &AppSettings::default()).unwrap();
    assert_eq!(changes.removed, ["irori-GE-Proton10-19"]);
    assert!(!tools.join("irori-GE-Proton10-19").exists());
    // Turning the setting off takes every registration out.
    apply(&tools, &[], &AppSettings::default()).unwrap();
    assert!(!tools.join("irori-GE-Proton10-20").exists());
    assert!(tools.join("GE-Proton9-1").is_dir());
    assert!(tools.join("irori-mine").is_dir());
}

#[test]
fn sandboxed_steam_is_left_alone() {
    assert!(sandboxed(Path::new(
        "/home/u/.var/app/com.valvesoftware.Steam/.local/share/Steam"
    )));
    assert!(sandboxed(Path::new(
        "/home/u/snap/steam/common/.local/share/Steam"
    )));
    assert!(!sandboxed(Path::new("/home/u/.local/share/Steam")));
}
