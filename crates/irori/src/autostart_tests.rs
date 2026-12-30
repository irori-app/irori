use super::*;

fn launch(program: &str, minimized: bool) -> Launch {
    Launch {
        program: program.into(),
        args: if minimized {
            vec!["--minimized".into()]
        } else {
            Vec::new()
        },
        env: Vec::new(),
    }
}

#[test]
fn relocated_runs_leave_the_users_entry_alone() {
    use Action::*;
    use Trigger::*;
    let real = "Exec=/usr/bin/irori --minimized";
    let scratch = "Exec=env IRORI_HOME=/tmp/scratch /usr/bin/irori";
    // The usual Irori owns the entry.
    assert_eq!(decide(false, Start, None, Some(real)), Remove);
    assert_eq!(decide(true, Start, None, Some(real)), Write);
    // A scratch run neither rewrites nor removes the real one at start…
    assert_eq!(
        decide(false, Start, Some("/tmp/scratch"), Some(real)),
        Leave
    );
    assert_eq!(decide(true, Start, Some("/tmp/scratch"), Some(real)), Leave);
    assert_eq!(decide(true, Start, Some("/tmp/scratch"), None), Leave);
    // …nor removes it when the setting is turned off there.
    assert_eq!(
        decide(false, Changed, Some("/tmp/scratch"), Some(real)),
        Leave
    );
    // It acts on its own entry, and writes one when asked to.
    assert_eq!(
        decide(true, Changed, Some("/tmp/scratch"), Some(real)),
        Write
    );
    assert_eq!(
        decide(true, Start, Some("/tmp/scratch"), Some(scratch)),
        Write
    );
    assert_eq!(
        decide(false, Start, Some("/tmp/scratch"), Some(scratch)),
        Remove
    );
}

#[test]
fn desktop_entries_quote_the_program() {
    let entry = desktop_entry(&launch("/opt/My Games/irori", true));
    assert!(entry.contains("Exec=\"/opt/My Games/irori\" --minimized\n"));
    assert!(entry.starts_with("[Desktop Entry]\nType=Application\n"));
    let plain = desktop_entry(&Launch {
        env: vec![("IRORI_HOME".into(), "/data/irori".into())],
        ..launch("/usr/bin/irori", false)
    });
    assert!(plain.contains("Exec=env IRORI_HOME=/data/irori /usr/bin/irori\n"));
    assert_eq!(exec_word("50%"), "\"50%%\"");
    assert_eq!(exec_word("a\"b"), "\"a\\\"b\"");
}

#[test]
fn launch_agents_open_the_app_bundle() {
    let agent = launch_agent(&launch(
        "/Applications/Irori.app/Contents/MacOS/irori",
        true,
    ));
    assert!(agent.contains("<string>/usr/bin/open</string>"));
    assert!(agent.contains("<string>/Applications/Irori.app</string>"));
    assert!(agent.contains("<string>--args</string>\n\t\t<string>--minimized</string>"));
    assert!(agent.contains("<key>RunAtLoad</key>\n\t<true/>"));
    let bare = launch_agent(&launch("/usr/local/bin/irori", false));
    assert!(bare.contains("<string>/usr/local/bin/irori</string>\n\t</array>"));
    assert!(!bare.contains("open"));
}

#[test]
fn run_values_quote_the_program() {
    assert_eq!(
        run_value(&launch(
            r"C:\Users\Me\AppData\Local\Programs\Irori\irori.exe",
            true
        )),
        r#""C:\Users\Me\AppData\Local\Programs\Irori\irori.exe" --minimized"#
    );
}

#[test]
fn writes_rewrites_and_removes_the_entry() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("autostart/app.irori.Irori.desktop");
    write_entry(&path, Some("one".into())).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "one");
    write_entry(&path, Some("two".into())).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "two");
    write_entry(&path, None).unwrap();
    assert!(!path.exists());
    // Removing what isn't there is fine.
    write_entry(&path, None).unwrap();
}

#[test]
fn linux_autostart_replaces_legacy_desktop_file() {
    let dir = tempfile::tempdir().unwrap();
    let legacy = dir.path().join(LEGACY_LINUX_DESKTOP_FILE);
    let current = dir.path().join(LINUX_DESKTOP_FILE);
    write_entry(&legacy, Some("legacy".into())).unwrap();
    assert_eq!(read_linux_in(dir.path()).as_deref(), Some("legacy"));

    let launch = Launch {
        program: PathBuf::from("irori"),
        args: vec!["--minimized".into()],
        env: Vec::new(),
    };
    apply_linux_in(dir.path(), Some(&launch)).unwrap();
    assert!(!legacy.exists());
    let text = read_linux_in(dir.path()).unwrap();
    assert!(text.contains("Icon=app.irori.Irori\n"), "{text}");

    write_entry(&legacy, Some("legacy".into())).unwrap();
    apply_linux_in(dir.path(), None).unwrap();
    assert!(!current.exists());
    assert!(!legacy.exists());
}

#[test]
fn nixos_autostart_rewrites_stale_nix_store_entry_to_irori() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("autostart/app.irori.Irori.desktop");
    let stale = "[Desktop Entry]\nType=Application\nName=Irori\n\
                 Comment=Start Irori when you log in\n\
                 Exec=/nix/store/abc-irori-unwrapped-1.5.0/bin/.irori-wrapped --minimized\n\
                 Icon=app.irori.Irori\nTerminal=false\nX-GNOME-Autostart-enabled=true\n";
    write_entry(&path, Some(stale.into())).unwrap();

    let resolved = irori_core_io::host::resolve_external_command(
        None,
        None,
        None,
        Some(Path::new(
            "/nix/store/abc-irori-unwrapped-1.5.0/bin/.irori-wrapped",
        )),
        None,
        Some(Path::new("/home/u")),
        true,
    )
    .unwrap();
    let launch = Launch::from_external(resolved, true, None);
    let updated = desktop_entry(&launch);
    assert!(updated.contains("Exec=irori --minimized\n"), "{updated}");
    assert!(!updated.contains("/nix/store/"), "{updated}");

    write_entry(&path, Some(updated.clone())).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), updated);
}
