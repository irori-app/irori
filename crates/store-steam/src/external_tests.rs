use super::*;
use std::io::Write;

#[test]
fn only_whole_lines_and_new_bytes_survive_truncation_and_rotation() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("console_log.txt");
    let mut cursor = Cursor::default();
    assert!(cursor.read(&p).is_err());
    std::fs::write(&p, b"a\npar").unwrap();
    assert_eq!(cursor.read(&p).unwrap(), b"a\n");
    assert!(cursor.read(&p).unwrap().is_empty());
    std::fs::OpenOptions::new()
        .append(true)
        .open(&p)
        .unwrap()
        .write_all(b"tial\n")
        .unwrap();
    assert_eq!(cursor.read(&p).unwrap(), b"partial\n");
    std::fs::write(&p, b"b\n").unwrap();
    assert_eq!(cursor.read(&p).unwrap(), b"b\n");
    std::fs::rename(&p, dir.path().join("old")).unwrap();
    std::fs::write(&p, b"another file\n").unwrap();
    assert_eq!(cursor.read(&p).unwrap(), b"another file\n");
    let mut huge = vec![b'x'; TAIL as usize + 1000];
    huge.extend(b"\nlast\n");
    std::fs::write(&p, huge).unwrap();
    assert_eq!(cursor.read(&p).unwrap(), b"last\n");
}
#[test]
fn log_hints_have_no_authority_over_unrelated_or_recycled_pids() {
    let ts = |s: &str| s.parse().ok();
    let line = r#"[102] Game process added : AppID 400 "Example.exe", ProcID 123, IP 0.0.0.0:0"#;
    let hint = parse(line, ts).unwrap();
    let removed = Hint {
        action: Action::Removed,
        ..hint
    };
    assert_eq!(
        parse("[102] Game process removed: AppID 400, ProcID 123", ts),
        Some(removed)
    );
    assert_eq!(
        parse("[102] Removing process 123 for gameID 400", ts),
        Some(removed)
    );
    assert!(parse("[bad] Game process added : AppID 400 ProcID 123", ts).is_none());
    assert!(parse("[102] Game process added : AppID 0 ProcID 123", ts).is_none());
    let mut observed = Candidate {
        hint,
        verified: None,
        sandbox: false,
    };
    let id = ProcessId {
        pid: 123,
        started: 100,
    };
    let root = "/games/Example";
    let exe = Some(Path::new("/games/Example/Example.exe"));
    assert!(observed.accepts(id, root, exe, &[]));
    for name in [
        "/games/Example/UnityCrashHandler64.exe",
        "/games/Example II/Example.exe",
        "/opt/steam/steam",
    ] {
        assert!(!observed.accepts(
            id,
            root,
            Some(Path::new(name)),
            &["steam".into(), "/games/Example/Example.exe".into()]
        ));
    }
    assert!(!observed.accepts(ProcessId { started: 1, ..id }, root, exe, &[]));
    assert!(!observed.accepts(ProcessId { started: 110, ..id }, root, exe, &[]));
    observed.verified = Some(id);
    assert!(!observed.accepts(ProcessId { started: 101, ..id }, root, exe, &[]));
    assert_eq!(namespace_pid("Name:\tx\nNSpid:\t1250\t42\n"), Some(42));
}

#[test]
fn existing_and_new_sessions_are_verified_locally_then_removed() {
    let dir = tempfile::tempdir().unwrap();
    let logs = dir.path().join("logs");
    std::fs::create_dir(&logs).unwrap();
    let log = logs.join("console_log.txt");
    let me = std::process::id();
    let mut sys = System::new().unwrap();
    let pid = Pid::from_u32(me);
    sys.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        ProcessRefreshKind::nothing(),
    );
    let born = sys.process(pid).unwrap().start_time();
    let root = std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .to_string_lossy()
        .to_string();
    let start = format!("[{born}] Game process added : AppID 440 ProcID {me}, IP 0\n");
    std::fs::write(&log, &start).unwrap();
    let options = ObserverOptions {
        wake: Arc::default(),
        local_time: |t| t.parse().ok(),
    };
    let game = GameInfo {
        runner: Some(Runner::Steam),
        app_name: "440".into(),
        is_installed: true,
        install: Some(irori_core::InstalledInfo {
            install_path: root,
            ..Default::default()
        }),
        ..Default::default()
    };
    let mut observer = SteamObserver::open(
        vec![dir.path().into()],
        vec![Arc::new(game.clone())],
        options,
    )
    .unwrap();
    let expected = vec![(
        game.id(),
        ProcessId {
            pid: me,
            started: born,
        },
    )];
    assert_eq!(observer.scan(true), expected);
    assert_eq!(observer.scan(false), expected);
    let mut file = std::fs::OpenOptions::new().append(true).open(&log).unwrap();
    // A status update is not the time this still-running process was born.
    let updated = format!(
        "[{}] Game process updated : AppID 440 ProcID {me}",
        born + 75
    );
    writeln!(file, "{updated}").unwrap();
    assert_eq!(observer.scan(true), expected);
    // A fresh reader should reach the same conclusion from the whole tail.
    let mut fresh = SteamObserver::open(
        vec![dir.path().into()],
        vec![Arc::new(game.clone())],
        ObserverOptions {
            wake: Arc::default(),
            local_time: |t| t.parse().ok(),
        },
    )
    .unwrap();
    assert_eq!(fresh.scan(true), expected);
    writeln!(file, "[{}] Removing process {me} for gameID 440", born - 20).unwrap();
    assert_eq!(observer.scan(true), expected);
    writeln!(file, "[{}] Removing process {me} for gameID 440", born + 76).unwrap();
    assert!(observer.scan(true).is_empty());
    file.write_all(start.trim_end().as_bytes()).unwrap();
    assert!(observer.scan(true).is_empty());
    writeln!(file).unwrap();
    assert_eq!(observer.scan(true), expected);
}

#[test]
fn namespace_alias_is_not_a_candidate_for_the_native_log() {
    let hint = Hint {
        app: 440,
        pid: 12,
        when: 9,
        action: Action::Added,
    };
    let id = ProcessId {
        pid: 5000,
        started: 8,
    };
    let candidate = Candidate {
        hint,
        verified: None,
        sandbox: false,
    };
    let native = (440, 12, false);
    let sandbox = (440, 12, true);
    let observer = SteamObserver {
        files: vec![],
        installs: HashMap::from([(
            440,
            (GameId::new(Runner::Steam, "440"), "/games/Example".into()),
        )]),
        candidates: HashMap::from([
            (native, candidate),
            (
                sandbox,
                Candidate {
                    verified: Some(id),
                    sandbox: true,
                    ..candidate
                },
            ),
        ]),
        options: ObserverOptions {
            wake: Arc::default(),
            local_time: |_| None,
        },
        #[cfg(windows)]
        running: vec![],
        #[cfg(windows)]
        registry_matches: vec![],
        guard: None,
        watched: HashSet::new(),
        rearm: Arc::default(),
    };
    let mut matches = HashMap::new();
    observer.check(
        id,
        Some(Path::new("/games/Example/game.exe")),
        &[],
        &observer.targets(),
        &mut matches,
    );
    assert_eq!(matches, HashMap::from([(sandbox, Some(id))]));
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn watches_the_new_logs_directory_after_the_previous_one_was_moved() {
    use std::time::Duration;
    let dir = tempfile::tempdir().unwrap();
    let logs = dir.path().join("logs");
    let log = logs.join("console_log.txt");
    std::fs::create_dir(&logs).unwrap();
    std::fs::write(&log, b"original\n").unwrap();
    let wake = Arc::new(tokio::sync::Notify::new());
    let game = GameInfo {
        runner: Some(Runner::Steam),
        app_name: "440".into(),
        is_installed: true,
        install: Some(irori_core::InstalledInfo {
            install_path: "/games/test".into(),
            ..Default::default()
        }),
        ..Default::default()
    };
    let mut observer = SteamObserver::open(
        vec![dir.path().into()],
        vec![Arc::new(game)],
        ObserverOptions {
            wake: wake.clone(),
            local_time: |_| None,
        },
    )
    .unwrap();
    assert!(observer.scan(true).is_empty());
    std::fs::rename(&logs, dir.path().join("previous")).unwrap();
    std::fs::create_dir(&logs).unwrap();
    std::fs::write(&log, b"replacement\n").unwrap();
    tokio::time::timeout(Duration::from_secs(5), wake.notified())
        .await
        .unwrap();
    // Drain any additional notifications about the directory itself.
    while tokio::time::timeout(Duration::from_millis(150), wake.notified())
        .await
        .is_ok()
    {}
    assert!(observer.scan(true).is_empty());
    std::fs::OpenOptions::new()
        .append(true)
        .open(&log)
        .unwrap()
        .write_all(b"next\n")
        .unwrap();
    tokio::time::timeout(Duration::from_secs(3), wake.notified())
        .await
        .expect("a new log write wakes the observer without a window change");
}
