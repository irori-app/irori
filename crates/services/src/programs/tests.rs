use super::*;
use irori_core::WineLaunch;

fn program(path: &str) -> LaunchProgram {
    LaunchProgram {
        path: path.into(),
        ..Default::default()
    }
}

fn wine(kind: WineKind, uses_umu: bool) -> LaunchEnvironment {
    LaunchEnvironment {
        without_wine: false,
        env: [("WINEPREFIX".to_string(), "/p".to_string())].into(),
        env_remove: Vec::new(),
        wrappers: vec![vec!["gamescope".into(), "--".into()]],
        wine: Some(WineLaunch {
            bin: PathBuf::from(if uses_umu { "/umu-run" } else { "/proton" }),
            build_bin: PathBuf::from("/proton"),
            kind,
            prefix: PathBuf::from("/p"),
            uses_umu,
            proton_verb: "waitforexitandrun",
        }),
    }
}

fn input<'a>(programs: &'a [LaunchProgram], environment: &'a LaunchEnvironment) -> PlanInput<'a> {
    PlanInput {
        programs,
        environment,
        host: HostPlatform::Linux,
        identity: [("IRORI_RUNNER".to_string(), "gog".to_string())].into(),
        steam_launch: None,
    }
}

fn argv(spec: &CommandSpec) -> Vec<String> {
    std::iter::once(spec.program.to_string_lossy().into_owned())
        .chain(spec.args.iter().map(|a| a.to_string_lossy().into_owned()))
        .collect()
}

#[test]
fn native_programs_run_on_their_own_with_the_game_named() {
    let mut p = program("/opt/voice/voice");
    // Double quotes group an argument under both POSIX and Windows rules.
    p.args = "--minimized --room \"my room\"".into();
    p.delay_seconds = 5;
    let env = wine(WineKind::Wine, false);
    let plan = plan(&input(std::slice::from_ref(&p), &env));
    let started = &plan.start[0];
    assert_eq!(
        argv(&started.spec),
        ["/opt/voice/voice", "--minimized", "--room", "my room"]
    );
    assert_eq!(started.spec.env["IRORI_RUNNER"], "gog");
    assert_eq!(started.spec.env["WINEPREFIX"], "/p");
    // Without a drive letter "/opt/voice/voice" isn't absolute on Windows.
    if cfg!(unix) {
        assert_eq!(started.spec.cwd.as_deref(), Some(Path::new("/opt/voice")));
    }
    assert_eq!(started.delay, Duration::from_secs(5));
    assert!(!started.in_prefix && started.stop_with_game);
}

#[test]
fn windows_programs_join_the_games_prefix_without_its_wrappers() {
    let mut p = program("/games/Trainer.exe");
    p.in_prefix = true;
    let programs = [p];

    let env = wine(WineKind::Proton, false);
    let started = &plan(&input(&programs, &env)).start[0];
    assert_eq!(
        argv(&started.spec),
        ["/proton", "run", "/games/Trainer.exe"]
    );
    assert_eq!(started.spec.env["WINEPREFIX"], "/p");
    assert!(started.in_prefix);

    let env = wine(WineKind::Proton, true);
    let started = &plan(&input(&programs, &env)).start[0];
    assert_eq!(argv(&started.spec), ["/umu-run", "/games/Trainer.exe"]);
    assert_eq!(started.spec.env["PROTON_VERB"], "run");
    // Into the game's container, where it sees the game's processes.
    assert_eq!(started.spec.env[UMU_NSENTER], "1");

    let mut env = wine(WineKind::Wine, false);
    env.wine.as_mut().unwrap().bin = PathBuf::from("/usr/bin/wine");
    let started = &plan(&input(&programs, &env)).start[0];
    assert_eq!(argv(&started.spec), ["/usr/bin/wine", "/games/Trainer.exe"]);
    assert!(!started.spec.env.contains_key("PROTON_VERB"));
    assert!(!started.spec.env.contains_key(UMU_NSENTER));

    let mut p = programs[0].clone();
    p.args = r"-config C:\Users\me\trainer.ini".into();
    let started = &plan(&input(std::slice::from_ref(&p), &env)).start[0];
    assert_eq!(
        argv(&started.spec),
        [
            "/usr/bin/wine",
            "/games/Trainer.exe",
            "-config",
            r"C:\Users\me\trainer.ini"
        ]
    );
}

#[test]
fn programs_before_the_game_start_a_container_of_their_own() {
    let mut p = program("/games/Server.exe");
    p.in_prefix = true;
    p.start_before_game = true;
    p.delay_seconds = 3;
    let env = wine(WineKind::Proton, true);
    let started = &plan(&input(std::slice::from_ref(&p), &env)).start[0];
    assert!(started.before_game);
    assert_eq!(started.delay, Duration::from_secs(3));
    // No container to enter yet.
    assert!(!started.spec.env.contains_key(UMU_NSENTER));
    assert_eq!(started.spec.env["PROTON_VERB"], "run");
}

#[test]
fn the_game_offers_its_container_only_to_programs_started_with_it() {
    let mut with = program("/games/Trainer.exe");
    with.in_prefix = true;
    let umu = wine(WineKind::Proton, true);
    let host = HostPlatform::Linux;
    assert!(shares_container(std::slice::from_ref(&with), &umu, host));
    // Not without umu, on Windows, or for programs it can't share with.
    assert!(!shares_container(
        std::slice::from_ref(&with),
        &wine(WineKind::Proton, false),
        host
    ));
    assert!(!shares_container(
        std::slice::from_ref(&with),
        &umu,
        HostPlatform::Windows
    ));
    let mut before = with.clone();
    before.start_before_game = true;
    let mut off = with.clone();
    off.enabled = false;
    let mut native = with.clone();
    native.in_prefix = false;
    let mut empty = with.clone();
    empty.path = " ".into();
    assert!(!shares_container(&[before, off, native, empty], &umu, host));
}

#[test]
fn in_prefix_companion_programs_strip_hud_env_vars() {
    let mut p = program("/games/Trainer.exe");
    p.in_prefix = true;
    let mut env = wine(WineKind::Proton, false);
    for (k, v) in [
        ("MANGOHUD", "1"),
        ("MANGOHUD_CONFIGFILE", "/tmp/irori/mangohud/global.conf"),
        ("DISABLE_MANGOHUD", "1"),
        ("MTL_HUD_ENABLED", "1"),
        ("MTL_HUD_ALIGNMENT", "top-right"),
        ("CUSTOM_KEEP", "yes"),
    ] {
        env.env.insert(k.to_string(), v.to_string());
    }

    let started = &plan(&input(std::slice::from_ref(&p), &env)).start[0];
    for stripped in [
        "MANGOHUD",
        "MANGOHUD_CONFIGFILE",
        "DISABLE_MANGOHUD",
        "MTL_HUD_ENABLED",
        "MTL_HUD_ALIGNMENT",
    ] {
        assert!(
            !started.spec.env.contains_key(stripped),
            "{stripped} must be stripped from in-prefix companion programs"
        );
    }
    assert_eq!(started.spec.env["WINEPREFIX"], "/p");
    assert_eq!(started.spec.env["CUSTOM_KEEP"], "yes");
}

#[test]
fn skips_what_cannot_run_and_what_is_off() {
    let mut off = program("/bin/true");
    off.enabled = false;
    let mut in_prefix = program("C:\\x.exe");
    in_prefix.in_prefix = true;
    let programs = [off, program("  "), in_prefix.clone()];
    let native_game = LaunchEnvironment::default();
    let plan_native = plan(&input(&programs, &native_game));
    assert!(plan_native.start.is_empty());
    assert_eq!(
        plan_native
            .skipped
            .iter()
            .map(|(_, s)| *s)
            .collect::<Vec<_>>(),
        [Skip::NoProgram, Skip::NoPrefix]
    );

    // A Steam game reaches its Proton prefix through protontricks-launch.
    let mut steam = input(std::slice::from_ref(&in_prefix), &native_game);
    steam.identity.insert("IRORI_RUNNER".into(), "steam".into());
    assert_eq!(plan(&steam).skipped[0].1, Skip::SteamPrefix);
    steam.steam_launch = Some(vec![
        "protontricks-launch".into(),
        "--appid".into(),
        "620".into(),
    ]);
    let started = &plan(&steam).start[0];
    assert_eq!(
        argv(&started.spec),
        ["protontricks-launch", "--appid", "620", "C:\\x.exe"]
    );
}

#[test]
fn windows_hosts_run_every_program_natively() {
    let mut p = program("C:\\Tools\\trainer.exe");
    p.in_prefix = true;
    p.args = r#"-x "a b""#.into();
    p.delay_seconds = 100_000;
    let env = LaunchEnvironment::default();
    let mut windows = input(std::slice::from_ref(&p), &env);
    windows.host = HostPlatform::Windows;
    let plan = plan(&windows);
    assert_eq!(plan.start.len(), 1);
    assert!(!plan.start[0].in_prefix);
    assert_eq!(plan.start[0].spec.args.len(), 2);
    assert_eq!(
        plan.start[0].delay,
        Duration::from_secs(LaunchProgram::MAX_DELAY.into())
    );
}

#[test]
fn programs_in_the_prefix_change_how_the_session_waits() {
    assert_eq!(prefix_wait(false, true, true, Some("/g")), PrefixWait::None);
    assert_eq!(
        prefix_wait(true, false, false, Some("/g")),
        PrefixWait::None
    );
    assert_eq!(
        prefix_wait(true, true, false, Some("/g")),
        PrefixWait::Wineserver
    );
    assert_eq!(
        prefix_wait(true, true, true, Some("/g")),
        PrefixWait::Folder("/g".into())
    );
    assert_eq!(prefix_wait(true, true, true, Some(" ")), PrefixWait::None);
    assert!(stops_at_end(true) && !stops_at_end(false));
}

#[cfg(unix)]
#[tokio::test]
async fn starts_after_the_delay_and_stops_with_the_game() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("game.log");
    std::fs::write(&log, "").unwrap();
    let mut keep = program("sleep");
    keep.name = "Kept".into();
    keep.args = "2".into();
    keep.stop_with_game = false;
    let mut stop = program("sleep");
    stop.name = "Stopped".into();
    stop.args = "30".into();
    let mut late = program("sleep");
    late.name = "Late".into();
    late.delay_seconds = 60;
    let programs = [keep, stop, late];
    let env = LaunchEnvironment::default();
    let session = Programs::start(plan(&input(&programs, &env)), &log);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!session.running_in_prefix());
    session.end().await;
    let text = std::fs::read_to_string(&log).unwrap();
    assert!(text.contains("Starting Kept"), "{text}");
    assert!(text.contains("Stopping Stopped: the game ended"), "{text}");
    assert!(!text.contains("Stopping Kept"), "{text}");
    assert!(
        text.contains("Not starting Late: the game ended first"),
        "{text}"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn the_game_waits_for_programs_started_before_it() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("game.log");
    std::fs::write(&log, "").unwrap();
    let mut server = program("sleep");
    server.name = "Server".into();
    server.args = "30".into();
    server.start_before_game = true;
    server.delay_seconds = 1;
    let mut later = program("sleep");
    later.name = "Later".into();
    later.args = "30".into();
    let programs = [later, server];
    let env = LaunchEnvironment::default();
    let mut session = Programs::prepare(plan(&input(&programs, &env)), &log);
    let waited = std::time::Instant::now();
    session.start_before(&CancellationToken::new()).await;
    assert!(waited.elapsed() >= Duration::from_secs(1));
    let text = std::fs::read_to_string(&log).unwrap();
    assert!(text.contains("Starting Server"), "{text}");
    assert!(
        text.contains("Waiting 1 s for Server before starting the game"),
        "{text}"
    );
    assert!(!text.contains("Starting Later"), "{text}");
    session.start_with_game();
    let text = std::fs::read_to_string(&log).unwrap();
    assert!(text.contains("Starting Later"), "{text}");
    assert_eq!(text.matches("Starting Server").count(), 1, "{text}");
    session.end().await;
    let text = std::fs::read_to_string(&log).unwrap();
    assert!(text.contains("Stopping Server: the game ended"), "{text}");
    assert!(text.contains("Stopping Later: the game ended"), "{text}");
}

#[cfg(unix)]
#[tokio::test]
async fn a_cancelled_launch_stops_waiting_and_stops_the_programs_before_it() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("game.log");
    std::fs::write(&log, "").unwrap();
    let mut server = program("sleep");
    server.name = "Server".into();
    server.args = "30".into();
    server.start_before_game = true;
    server.delay_seconds = LaunchProgram::MAX_DELAY;
    let mut second = server.clone();
    second.name = "Second".into();
    let programs = [server, second];
    let env = LaunchEnvironment::default();
    let mut session = Programs::prepare(plan(&input(&programs, &env)), &log);
    let cancel = CancellationToken::new();
    let fire = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(200)).await;
        fire.cancel();
    });
    tokio::time::timeout(Duration::from_secs(10), session.start_before(&cancel))
        .await
        .expect("the wait ends with the launch");
    // The launch fails: dropping the programs stops them.
    drop(session);
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        let text = std::fs::read_to_string(&log).unwrap();
        if text.contains("Stopping Server") {
            assert!(!text.contains("Starting Second"), "{text}");
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{text}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[cfg(unix)]
#[tokio::test]
async fn a_script_alongside_starts_at_once_and_stops_with_the_session() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("game.log");
    std::fs::write(&log, "").unwrap();
    // A script that never exits on its own, like a server.
    let started = dir.path().join("started");
    let script = dir.path().join("serve.sh");
    std::fs::write(
        &script,
        format!("#!/bin/sh\ntouch '{}'\nexec sleep 30\n", started.display()),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let game = GameInfo {
        title: "Example".into(),
        ..Default::default()
    };
    let script = script.to_string_lossy();

    let session = Programs::start(script_alongside(&script, &game), &log);
    let text = std::fs::read_to_string(&log).unwrap();
    assert!(text.contains("Starting the script before launch"), "{text}");
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while !started.exists() && std::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(started.exists(), "the script never ran");
    session.end().await;
    let text = std::fs::read_to_string(&log).unwrap();
    assert!(
        text.contains("Stopping the script before launch: the game ended"),
        "{text}"
    );

    // A launch that fails after starting it stops it too.
    std::fs::remove_file(&started).unwrap();
    let session = Programs::start(script_alongside(&script, &game), &log);
    drop(session);
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        let text = std::fs::read_to_string(&log).unwrap();
        if text.matches("Stopping the script before launch").count() == 2 {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{text}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn cancel_token_stops_stop_with_game_programs_immediately() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("game.log");
    std::fs::write(&log, "").unwrap();

    let (bin, short_args, long_args) = if cfg!(windows) {
        (
            "powershell.exe",
            "-NoProfile -Command \"Start-Sleep -Milliseconds 300\"",
            "-NoProfile -Command \"Start-Sleep -Seconds 30\"",
        )
    } else {
        ("sleep", "0.3", "30")
    };

    let mut keep = program(bin);
    keep.name = "Kept".into();
    keep.args = short_args.into();
    keep.stop_with_game = false;

    let mut stop = program(bin);
    stop.name = "Stopped".into();
    stop.args = long_args.into();
    stop.stop_with_game = true;

    let mut delayed = program(bin);
    delayed.name = "Delayed".into();
    delayed.args = long_args.into();
    delayed.delay_seconds = 60;

    let env = LaunchEnvironment::default();
    let programs = [keep, stop, delayed];
    let mut plan_input = input(&programs, &env);
    plan_input.host = HostPlatform::current();
    let session = Programs::start(plan(&plan_input), &log);
    let token = session.cancel_token();
    tokio::time::sleep(Duration::from_millis(250)).await;
    // Simulates clicking Stop before `session.end().await` runs.
    token.cancel();
    session.end().await;

    let text = std::fs::read_to_string(&log).unwrap();
    assert!(text.contains("Stopping Stopped: the game ended"), "{text}");
    assert!(!text.contains("Stopping Kept"), "{text}");
    assert!(
        text.contains("Not starting Delayed: the game ended first"),
        "{text}"
    );
}

#[cfg(windows)]
#[tokio::test]
async fn early_exiting_companion_wrapper_still_stops_spawned_child_on_windows() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("game.log");
    std::fs::write(&log, "").unwrap();
    let pid_file = dir.path().join("companion_child.pid");
    let pid_str = pid_file.to_string_lossy().replace('\'', "''");

    let mut wrapper = program("powershell.exe");
    wrapper.name = "Wrapper".into();
    wrapper.args = format!(
        "-NoProfile -WindowStyle Hidden -Command \"$p = Start-Process -FilePath powershell.exe -ArgumentList '-NoProfile','-Command','Start-Sleep -Seconds 60' -WindowStyle Hidden -PassThru; Set-Content -Path '{pid_str}' -Value $p.Id -NoNewline\""
    );
    wrapper.stop_with_game = true;

    let env = LaunchEnvironment::default();
    let programs = [wrapper];
    let mut plan_input = input(&programs, &env);
    plan_input.host = HostPlatform::Windows;
    let session = Programs::start(plan(&plan_input), &log);

    // Wait until the wrapper wrote the child's PID and exited on its own.
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    let child_pid: u32 = loop {
        if let Ok(raw) = std::fs::read_to_string(&pid_file)
            && let Ok(pid) = raw.trim().parse::<u32>()
            && std::fs::read_to_string(&log)
                .unwrap_or_default()
                .contains("Wrapper exited with 0")
        {
            break pid;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "wrapper did not exit after spawning child; log={}",
            std::fs::read_to_string(&log).unwrap_or_default()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    };

    session.end().await;
    let text = std::fs::read_to_string(&log).unwrap();
    assert!(text.contains("Stopping Wrapper: the game ended"), "{text}");

    let end_deadline = std::time::Instant::now() + Duration::from_secs(5);
    while process::process_exe_path(child_pid).is_some() && std::time::Instant::now() < end_deadline
    {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(
        process::process_exe_path(child_pid).is_none(),
        "companion child {child_pid} survived session.end()"
    );
}
