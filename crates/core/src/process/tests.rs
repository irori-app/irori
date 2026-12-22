use super::*;

#[test]
fn windows_scripts_get_their_interpreter() {
    let (ps, args) = windows_script_interpreter(Path::new(r"C:\g\Start.PS1")).unwrap();
    assert_eq!(ps, "powershell.exe");
    assert_eq!(args, ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"]);
    let (ws, args) = windows_script_interpreter(Path::new("run.vbs")).unwrap();
    assert_eq!((ws, args), ("wscript.exe", &["//NoLogo"][..]));
    for direct in ["game.exe", "start.bat", "start.cmd", "run.sh", "noext"] {
        assert!(
            windows_script_interpreter(Path::new(direct)).is_none(),
            "{direct}"
        );
    }
    let cmd = program_command(Path::new("/g/start.ps1"));
    if cfg!(windows) {
        assert_eq!(cmd.program, PathBuf::from("powershell.exe"));
        assert_eq!(cmd.args.last(), Some(&OsString::from("/g/start.ps1")));
    } else {
        assert_eq!(cmd.program, PathBuf::from("/g/start.ps1"));
        assert!(cmd.args.is_empty());
    }
}

#[test]
fn matches_wine_and_native_command_lines() {
    let folder = r"C:\Program Files (x86)\Diablo IV";
    assert!(runs_from(
        folder,
        None,
        &[r"C:\Program Files (x86)\Diablo IV\Diablo IV.exe".into()]
    ));
    assert!(runs_from(
        folder,
        Some(Path::new(
            "/home/u/pfx/drive_c/Program Files (x86)/Diablo IV/Diablo IV.exe"
        )),
        &[]
    ));
    assert!(!runs_from(
        folder,
        None,
        &[r"C:\Program Files (x86)\Battle.net\Battle.net.exe".into()]
    ));
    assert!(!runs_from("C:\\", None, &["C:\\anything".into()]));
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn mac_bundle_launch_tracks_exit_and_environment() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let bundle = dir.path().join("Game With Spaces.app");
    std::fs::create_dir_all(bundle.join("Contents/MacOS")).unwrap();
    let mut info = plist::Dictionary::new();
    info.insert(
        "CFBundleExecutable".into(),
        plist::Value::String("game".into()),
    );
    plist::Value::Dictionary(info)
        .to_file_xml(bundle.join("Contents/Info.plist"))
        .unwrap();
    let exe = bundle.join("Contents/MacOS/game");
    std::fs::write(
        &exe,
        b"#!/bin/sh\nprintf '%s|%s' \"$IRORI_TEST\" \"$1\"\nexit 7\n",
    )
    .unwrap();
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    let result = run(
        &CommandSpec::new(bundle)
            .arg("space value")
            .env("IRORI_TEST", "present")
            .cwd(dir.path()),
        RunOptions::default(),
    )
    .await
    .unwrap();
    assert_eq!(result.stdout.trim_end(), "present|space value");
    assert_eq!(result.code, Some(7));
}

#[test]
fn console_windows_only_for_spawned_programs() {
    assert!(hides_console(ConsoleWindow::Auto, Start::Run));
    assert!(!hides_console(ConsoleWindow::Auto, Start::Spawn));
    assert!(hides_console(ConsoleWindow::Hidden, Start::Spawn));
    assert!(!hides_console(ConsoleWindow::Shown, Start::Run));
    assert_eq!(CommandSpec::new("x").console, ConsoleWindow::Auto);
    // Builds on every system; Windows CI starts hidden programs in
    // `windows_native_run_and_cancel`.
    assert!(
        CommandSpec::new("x")
            .console(ConsoleWindow::Hidden)
            .to_command(Start::Spawn)
            .is_ok()
    );
}

#[cfg(windows)]
#[tokio::test]
async fn windows_native_run_and_cancel() {
    let result = run(
        &CommandSpec::new("cmd.exe").args(["/D", "/C", "exit 7"]),
        RunOptions::default(),
    )
    .await
    .unwrap();
    assert_eq!(result.code, Some(7));
    let token = CancellationToken::new();
    let cancel = token.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(150)).await;
        cancel.cancel();
    });
    let result = tokio::time::timeout(
        Duration::from_secs(10),
        run(
            &CommandSpec::new("powershell.exe").args([
                "-NoProfile",
                "-Command",
                "Start-Sleep -Seconds 30",
            ]),
            RunOptions::default().cancel(token),
        ),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(result.aborted);
}

/// Started by [`runs_from_non_latin_folders`] as a copy of this test
/// binary: reports what it was given to the file named in
/// `IRORI_ECHO_OUT`. Does nothing when run on its own.
#[test]
#[ignore = "helper started by runs_from_non_latin_folders"]
fn echo_helper() {
    let Some(out) = std::env::var_os("IRORI_ECHO_OUT") else {
        return;
    };
    let args: Vec<String> = std::env::args().collect();
    let skipped = args
        .iter()
        .position(|a| a == "--skip")
        .and_then(|i| args.get(i + 1))
        .cloned()
        .unwrap_or_default();
    let report = [
        std::env::var("IRORI_ECHO").unwrap_or_default(),
        skipped,
        std::env::current_dir().unwrap().display().to_string(),
        std::env::current_exe().unwrap().display().to_string(),
    ]
    .join("\n");
    std::fs::write(out, report).unwrap();
}

/// Games installed under Japanese, Chinese or Cyrillic folder names
/// must start, with such arguments, variables, working folder and log
/// file (Heroic #5418 broke exactly this on Windows).
#[tokio::test]
async fn runs_from_non_latin_folders() {
    let dir = tempfile::tempdir().unwrap();
    let games = dir.path().join("ゲーム フォルダ").join("游戏 Игра");
    std::fs::create_dir_all(&games).unwrap();
    let exe = games.join(if cfg!(windows) {
        "ゲーム.exe"
    } else {
        "ゲーム"
    });
    let current_exe = std::env::current_exe().unwrap();
    #[cfg(unix)]
    if std::fs::hard_link(&current_exe, &exe).is_err() {
        std::fs::copy(&current_exe, &exe).unwrap();
    }
    #[cfg(not(unix))]
    std::fs::copy(&current_exe, &exe).unwrap();
    let out = games.join("報告.txt");
    let log = dir.path().join("ログ").join("ゲーム.log");
    let spec = CommandSpec::new(&exe)
        .args([
            "process::tests::echo_helper",
            "--exact",
            "--ignored",
            "--test-threads=1",
            "--skip",
            "引数 аргумент",
        ])
        .env("IRORI_ECHO", "値 значение")
        .env("IRORI_ECHO_OUT", out.to_string_lossy().into_owned())
        .cwd(&games);
    let mut child = spawn(&spec, Some(&log)).unwrap();
    let status = tokio::time::timeout(Duration::from_secs(60), child.wait())
        .await
        .unwrap()
        .unwrap();
    assert!(
        status.success(),
        "{}",
        std::fs::read_to_string(&log).unwrap_or_default()
    );
    let report = std::fs::read_to_string(&out).unwrap();
    let lines: Vec<&str> = report.lines().collect();
    assert_eq!(lines[0], "値 значение");
    assert_eq!(lines[1], "引数 аргумент");
    let same =
        |a: &str, b: &Path| std::fs::canonicalize(a).unwrap() == std::fs::canonicalize(b).unwrap();
    assert!(same(lines[2], &games), "cwd {}", lines[2]);
    assert!(same(lines[3], &exe), "exe {}", lines[3]);
    assert!(log.is_file());
}

#[test]
fn splits_like_a_shell() {
    assert_eq!(
        split_unix_args(r#"-a "b c" 'd e' f\ g "h\"i""#),
        vec!["-a", "b c", "d e", "f g", "h\"i"]
    );
    assert!(split_args("   ").is_empty());
    assert_eq!(split_unix_args("''"), vec![""]);
}

#[test]
fn windows_paths_and_crt_examples() {
    assert_eq!(
        split_windows_args(r#"C:\Games\Game.exe "C:\My Games\"folder" \\server\share """#),
        [
            r"C:\Games\Game.exe",
            r#"C:\My Games"folder"#,
            r"\\server\share",
            ""
        ]
    );
    assert_eq!(
        split_windows_args(r#"a\\\b d"e f"g h"#),
        [r"a\\\b", "de fg", "h"]
    );
    assert_eq!(split_windows_args(r#"a"b"" c d"#), ["ab\" c d"]);
}

#[test]
fn the_launch_env_marker_becomes_the_commands_variables() {
    let spec = CommandSpec::new("bwrap")
        .args(["--clearenv", LAUNCH_ENV, "--", "game", LAUNCH_ENV])
        .env("B", "2")
        .env("A", "1 x");
    let args: Vec<String> = spec
        .expanded_args()
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        args,
        [
            "--clearenv",
            "--setenv",
            "A",
            "1 x",
            "--setenv",
            "B",
            "2",
            "--",
            "game",
            LAUNCH_ENV
        ]
    );
    assert_eq!(CommandSpec::new("x").arg("y").expanded_args(), ["y"]);
}

#[test]
fn launch_env_emits_unsetenv_before_setenv() {
    let spec = CommandSpec::new("bwrap")
        .args(["--clearenv", LAUNCH_ENV, "--", "game"])
        .env_removes(["MANGOHUD_CONFIG", "DISABLE_MANGOHUD"])
        .env("MANGOHUD", "1")
        .env("MANGOHUD_CONFIGFILE", "/data/mangohud/global.conf");
    let args: Vec<String> = spec
        .expanded_args()
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        args,
        [
            "--clearenv",
            "--unsetenv",
            "MANGOHUD_CONFIG",
            "--unsetenv",
            "DISABLE_MANGOHUD",
            "--setenv",
            "MANGOHUD",
            "1",
            "--setenv",
            "MANGOHUD_CONFIGFILE",
            "/data/mangohud/global.conf",
            "--",
            "game",
        ]
    );
}

#[test]
fn empty_json_deserializes_app_and_game_settings_with_hud_defaults() {
    let app: crate::AppSettings = serde_json::from_str("{}").unwrap();
    assert_eq!(app.hud.mode, crate::GlobalHudMode::Off);
    assert_eq!(app.hud.mangohud.toggle_hud, crate::hud::DEFAULT_TOGGLE_HUD);
    assert_eq!(app.hud.metal.alignment, crate::MetalHudAlignment::TopRight);

    let game: crate::GameSettings = serde_json::from_str("{}").unwrap();
    assert_eq!(game.game_hud.mode, crate::GameHudMode::InheritGlobal);
    assert!(game.game_hud.custom_mangohud.is_none());
    assert!(game.game_hud.custom_metal.is_none());
}

#[test]
fn resolve_effective_hud_covers_inheritance_cloning_and_legacy_fallbacks() {
    use crate::hud::resolve_effective_hud;
    use crate::{
        GameHudMode, GameHudSettings, GlobalHudMode, GlobalHudSettings, HudBackend,
        MetalHudAlignment, MetalHudSettings, ResolvedHud,
    };

    let mut global = GlobalHudSettings {
        mode: GlobalHudMode::IroriProfile,
        ..Default::default()
    };
    global.mangohud.fps_limit = Some(90);
    global.metal.alignment = MetalHudAlignment::BottomRight;

    // Inherit global profile on Linux & macOS
    let inherit = GameHudSettings::default();
    match resolve_effective_hud(&global, &inherit, false, false, HudBackend::MangoHud) {
        ResolvedHud::MangoHudProfile(p) => assert_eq!(p.fps_limit, Some(90)),
        other => panic!("expected profile, got {other:?}"),
    }
    assert_eq!(
        resolve_effective_hud(&global, &inherit, false, false, HudBackend::MetalHud),
        ResolvedHud::MetalHud(MetalHudSettings {
            alignment: MetalHudAlignment::BottomRight
        })
    );

    // Disabled overrides global active profile
    let disabled = GameHudSettings {
        mode: GameHudMode::Disabled,
        ..Default::default()
    };
    assert_eq!(
        resolve_effective_hud(&global, &disabled, true, true, HudBackend::MangoHud),
        ResolvedHud::Disabled
    );
    assert_eq!(
        resolve_effective_hud(&global, &disabled, true, true, HudBackend::MetalHud),
        ResolvedHud::Disabled
    );

    // Custom mode clones global when custom profiles are None
    let mut custom = GameHudSettings {
        mode: GameHudMode::Custom,
        ..Default::default()
    };
    custom.ensure_custom_from(&global);
    assert_eq!(custom.custom_mangohud.as_ref().unwrap().fps_limit, Some(90));
    assert_eq!(
        custom.custom_metal.as_ref().unwrap().alignment,
        MetalHudAlignment::BottomRight
    );

    // Legacy fallbacks when global mode is Off and game inherits global
    let off_global = GlobalHudSettings::default();
    assert_eq!(
        resolve_effective_hud(&off_global, &inherit, true, false, HudBackend::MangoHud),
        ResolvedHud::MangoHudProfile(Box::new(off_global.mangohud.clone()))
    );
    assert_eq!(
        resolve_effective_hud(&off_global, &inherit, false, true, HudBackend::MetalHud),
        ResolvedHud::MetalHud(MetalHudSettings::default())
    );
    assert_eq!(
        resolve_effective_hud(&off_global, &inherit, false, false, HudBackend::MangoHud),
        ResolvedHud::Off
    );
    assert_eq!(
        resolve_effective_hud(&global, &inherit, true, true, HudBackend::Unsupported),
        ResolvedHud::Off
    );
}

#[test]
fn windows_programs_keep_backslashes_on_every_system() {
    let line = r"-save C:\Users\me\saves -name a\b";
    assert_eq!(
        split_program_args(true, line),
        ["-save", r"C:\Users\me\saves", "-name", r"a\b"]
    );
    assert_eq!(split_program_args(false, line), split_args(line));
}

#[test]
fn windows_argument_roundtrip_exhaustive() {
    // Exhaust the short strings over characters with special meaning, plus
    // Unicode and metacharacters. No test-only dependency is needed.
    let alphabet = ['a', ' ', '\t', '\\', '"', '\'', 'é', '$', '%'];
    let mut values = vec![String::new()];
    for _ in 0..4 {
        let previous = values.clone();
        values = previous
            .iter()
            .flat_map(|s| alphabet.iter().map(move |c| format!("{s}{c}")))
            .collect();
        for value in &values {
            let command = format!(
                "{} {} {}",
                windows_arg("before"),
                windows_arg(value),
                windows_arg("after")
            );
            assert_eq!(split_windows_args(&command), ["before", value, "after"]);
        }
    }
    assert_eq!(split_windows_args(&windows_arg("")), [""]);
}

#[test]
fn masks_secret_flags() {
    let spec = CommandSpec::new("legendary").args([
        "auth",
        "--code",
        "abc",
        "--token=xyz",
        "--rpc-secret",
        "aria-secret-1",
        "--rpc-secret=aria-secret-2",
    ]);
    let shown = spec.to_string();
    for secret in ["abc", "xyz", "aria-secret-1", "aria-secret-2"] {
        assert!(!shown.contains(secret), "{shown}");
    }
    assert!(shown.contains("--rpc-secret ***"), "{shown}");
    assert!(shown.contains("--rpc-secret=***"), "{shown}");
}

#[test]
fn raw_arg_is_retained_and_buildable() {
    let spec = CommandSpec::new("setup.exe")
        .arg("/S")
        .raw_arg(r"/D=C:\Games\My Game");
    assert_eq!(spec.args, vec![OsString::from("/S")]);
    assert_eq!(spec.raw_args, vec![OsString::from(r"/D=C:\Games\My Game")]);
    let shown = spec.to_string();
    assert!(shown.contains("/S"), "{shown}");
    assert!(shown.contains(r"/D=C:\Games\My Game"), "{shown}");
    assert!(spec.to_command(Start::Run).is_ok());
}

#[test]
fn masks_epic_launch_parameters() {
    let spec = CommandSpec::new("game.exe").args([
        "-AUTH_PASSWORD=code1",
        "-epicusername=Player",
        "-epicuserid=abc123",
        "link2ea://launchgame/1?platform=epic&theme=x&AUTH_PASSWORD=code2&epicuserid=abc123",
    ]);
    let shown = spec.to_string();
    for secret in ["code1", "code2", "Player", "abc123"] {
        assert!(!shown.contains(secret), "{shown}");
    }
    assert!(shown.contains("platform=epic"), "{shown}");
}

#[test]
fn masks_secret_looking_variables() {
    let spec = CommandSpec::new("game")
        .env("MY_API_KEY", "k1")
        .env("AMAZON_GAMES_FUEL_ENTITLEMENT_ID", "k2")
        .env("XODUS_XSTS_PLAYFAB", "XBL3.0 x=1;k3")
        .env("XODUS_ACCOUNT_HASH", "k4")
        .env("DXVK_HUD", "fps");
    let shown = spec.to_string();
    for secret in ["k1", "k2", "k3", "k4"] {
        assert!(!shown.contains(secret), "{shown}");
    }
    assert!(shown.contains("DXVK_HUD=fps"), "{shown}");
}

#[test]
fn wraps_commands() {
    let spec = CommandSpec::new("/bin/game").arg("--x").wrapped(&[
        vec!["gamemoderun".into()],
        vec!["mangohud".into(), "--dlsym".into()],
    ]);
    assert_eq!(spec.program, PathBuf::from("gamemoderun"));
    assert_eq!(
        spec.args,
        vec!["mangohud", "--dlsym", "/bin/game", "--x"]
            .into_iter()
            .map(OsString::from)
            .collect::<Vec<_>>()
    );
}

#[cfg(unix)]
#[tokio::test]
async fn streams_and_captures() {
    let spec = CommandSpec::new("sh").args(["-c", "printf 'a\\rb\\n'; echo err >&2; exit 3"]);
    let lines = std::sync::Arc::new(parking_lot::Mutex::new(Vec::new()));
    let l2 = lines.clone();
    let res = run(
        &spec,
        RunOptions::default().on_line(move |s, l| l2.lock().push((s, l.to_string()))),
    )
    .await
    .unwrap();
    assert_eq!(res.code, Some(3));
    assert_eq!(res.stderr.trim(), "err");
    let got = lines.lock().clone();
    assert!(got.contains(&(Stream::Stdout, "a".into())));
    assert!(got.contains(&(Stream::Stdout, "b".into())));
}

#[cfg(unix)]
#[tokio::test]
async fn cancellation_kills_group() {
    let token = CancellationToken::new();
    let t2 = token.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(100)).await;
        t2.cancel();
    });
    let spec = CommandSpec::new("sh").args(["-c", "sleep 30 & sleep 30"]);
    let res = run(&spec, RunOptions::default().cancel(token))
        .await
        .unwrap();
    assert!(res.aborted);
}

#[cfg(target_os = "linux")]
#[test]
fn wait_pids_exit_wakes_when_process_terminates() {
    let mut child = std::process::Command::new("sh")
        .args(["-c", "sleep 0.05"])
        .spawn()
        .unwrap();
    let started = std::time::Instant::now();
    let waited = wait_pids_exit(&[child.id()], Duration::from_secs(5));
    let elapsed = started.elapsed();
    let _ = child.wait();
    assert!(waited);
    assert!(elapsed < Duration::from_secs(1), "took {elapsed:?}");
}

#[cfg(target_os = "linux")]
#[test]
fn wait_pid_exit_distinguishes_exit_timeout_and_gone() {
    let mut short = std::process::Command::new("sh")
        .args(["-c", "sleep 0.05"])
        .spawn()
        .unwrap();
    let started = std::time::Instant::now();
    let exited = wait_pid_exit(short.id(), Duration::from_secs(5));
    let elapsed = started.elapsed();
    let _ = short.wait();
    assert_eq!(exited, Some(true));
    assert!(elapsed < Duration::from_secs(1), "took {elapsed:?}");

    let mut running = std::process::Command::new("sh")
        .args(["-c", "sleep 10"])
        .spawn()
        .unwrap();
    let pid = running.id();
    assert_eq!(wait_pid_exit(pid, Duration::from_millis(40)), Some(false));
    let _ = running.kill();
    let _ = running.wait();
    assert_eq!(wait_pid_exit(pid, Duration::from_millis(40)), Some(true));
}

/// What an opener starts may outlive it and hold whatever it was given:
/// Irori neither waits for that nor hands it a pipe, and it runs in a
/// process group of its own.
#[cfg(unix)]
#[tokio::test]
async fn opens_detached_without_pipes_or_waiting() {
    let started = std::time::Instant::now();
    let holds_output = CommandSpec::new("sh").args(["-c", "sleep 30 & exit 0"]);
    open_detached(&holds_output).await.unwrap();
    assert!(started.elapsed() < Duration::from_secs(10));

    let no_pipes = CommandSpec::new("sh").args([
        "-c",
        "for fd in 0 1 2; do [ -p /dev/fd/$fd ] && exit 9; done; \
             [ \"$(ps -o pgid= -p $$ | tr -d ' ')\" = \"$$\" ] || exit 8; exit 0",
    ]);
    open_detached(&no_pipes).await.unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn an_opener_that_refuses_is_an_error() {
    let refuses = CommandSpec::new("sh").args(["-c", "exit 4"]);
    let e = open_detached(&refuses).await.unwrap_err();
    let msg = format!("{e:#}");
    assert!(msg.contains('4'), "{msg}");
    assert!(!msg.ends_with(':'), "{msg}");

    let refuses_with_stderr = CommandSpec::new("sh").args([
        "-c",
        "echo 'xdg-open: no method available for opening steam://install/407530' >&2; exit 4",
    ]);
    let e = open_detached(&refuses_with_stderr).await.unwrap_err();
    let msg = format!("{e:#}");
    assert!(msg.contains("exit status: 4"), "{msg}");
    assert!(
        msg.contains("no method available for opening steam://install/407530"),
        "{msg}"
    );

    let noisy_stderr = CommandSpec::new("sh").args([
        "-c",
        "printf '%05000d\\nfinal failure detail\\n' 0 >&2; exit 4",
    ]);
    let e = open_detached(&noisy_stderr).await.unwrap_err();
    let msg = format!("{e:#}");
    assert!(msg.contains("final failure detail"), "{msg}");

    assert!(
        open_detached(&CommandSpec::new("/nonexistent/opener"))
            .await
            .is_err()
    );
    // One still running when the wait ends started what opens the link.
    let foreground = CommandSpec::new("sh").args(["-c", "sleep 30"]);
    open_detached_within(&foreground, Duration::from_millis(200))
        .await
        .unwrap();
}

#[cfg(windows)]
#[tokio::test]
async fn an_opener_that_refuses_includes_stderr_on_windows() {
    let refuses = CommandSpec::new("cmd.exe").args(["/d", "/c", "exit /b 4"]);
    let msg = format!("{:#}", open_detached(&refuses).await.unwrap_err());
    assert!(msg.contains('4'), "{msg}");
    assert!(!msg.ends_with(':'), "{msg}");

    let refuses_with_stderr = CommandSpec::new("cmd.exe").args([
        "/d",
        "/c",
        "echo no handler registered for steam:// 1>&2 & exit /b 4",
    ]);
    let msg = format!(
        "{:#}",
        open_detached(&refuses_with_stderr).await.unwrap_err()
    );
    assert!(msg.contains('4'), "{msg}");
    assert!(msg.contains("no handler registered for steam://"), "{msg}");
}

#[test]
fn opener_stderr_reads_bounded_utf8_tail() {
    use std::io::Write as _;
    let mut capture = OpenerStderr::create().unwrap();
    let padding = "x".repeat(OPEN_STDERR_LIMIT as usize + 128);
    writeln!(capture.0, "{padding}").unwrap();
    writeln!(capture.0, "final reason: missing handler").unwrap();
    assert_eq!(
        capture.read_summary().as_deref(),
        Some("final reason: missing handler")
    );

    let mut long_line = OpenerStderr::create().unwrap();
    write!(long_line.0, "{}", "é".repeat(OPEN_STDERR_MAX_CHARS + 50)).unwrap();
    let summary = long_line.read_summary().unwrap();
    assert!(summary.ends_with("..."), "{summary}");
    assert_eq!(summary.chars().count(), OPEN_STDERR_MAX_CHARS + 3);
}

#[test]
fn retries_spawn_on_executable_file_busy_and_stops_on_other_errors() {
    let mut attempts = 0;
    let mut sleeps = Vec::new();
    let value = retry_on_executable_file_busy(
        || {
            attempts += 1;
            if attempts <= 2 {
                Err(std::io::Error::from(std::io::ErrorKind::ExecutableFileBusy))
            } else {
                Ok(42)
            }
        },
        |d| sleeps.push(d.as_millis() as u64),
    )
    .unwrap();
    assert_eq!(value, 42);
    assert_eq!(attempts, 3);
    assert_eq!(sleeps, vec![2, 4]);

    let mut not_found_attempts = 0;
    let mut not_found_sleeps = Vec::new();
    let err = retry_on_executable_file_busy::<()>(
        || {
            not_found_attempts += 1;
            Err(std::io::Error::from(std::io::ErrorKind::NotFound))
        },
        |d| not_found_sleeps.push(d.as_millis() as u64),
    )
    .unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::NotFound);
    assert_eq!(not_found_attempts, 1);
    assert!(not_found_sleeps.is_empty());

    let mut exhausted_attempts = 0;
    let mut exhausted_sleeps = Vec::new();
    let err = retry_on_executable_file_busy::<()>(
        || {
            exhausted_attempts += 1;
            Err(std::io::Error::from(std::io::ErrorKind::ExecutableFileBusy))
        },
        |d| exhausted_sleeps.push(d.as_millis() as u64),
    )
    .unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::ExecutableFileBusy);
    assert_eq!(exhausted_attempts, 6);
    assert_eq!(exhausted_sleeps, vec![2, 4, 8, 16, 32]);
}

#[test]
fn reinjects_saved_host_mangohud_unless_overridden_or_removed() {
    let saved = Some(OsStr::new("1"));

    // Neither set nor removed: re-injects host MANGOHUD.
    let inherited = CommandSpec::new("game")
        .to_command_with_host_mangohud(Start::Spawn, saved)
        .unwrap();
    let inherited_envs: Vec<_> = inherited.as_std().get_envs().collect();
    assert!(
        inherited_envs.contains(&(OsStr::new("MANGOHUD"), Some(OsStr::new("1")))),
        "{inherited_envs:?}"
    );

    // Explicitly set (e.g. HUD off): spec's value takes precedence.
    let overridden = CommandSpec::new("game")
        .env("MANGOHUD", "0")
        .to_command_with_host_mangohud(Start::Spawn, saved)
        .unwrap();
    let overridden_envs: Vec<_> = overridden.as_std().get_envs().collect();
    assert!(
        overridden_envs.contains(&(OsStr::new("MANGOHUD"), Some(OsStr::new("0")))),
        "{overridden_envs:?}"
    );
    assert!(
        !overridden_envs.contains(&(OsStr::new("MANGOHUD"), Some(OsStr::new("1")))),
        "{overridden_envs:?}"
    );

    // Explicitly removed (e.g. gamescope --mangoapp): stays removed.
    let removed = CommandSpec::new("game")
        .env_remove("MANGOHUD")
        .to_command_with_host_mangohud(Start::Spawn, saved)
        .unwrap();
    let removed_envs: Vec<_> = removed.as_std().get_envs().collect();
    assert!(
        removed_envs.contains(&(OsStr::new("MANGOHUD"), None)),
        "{removed_envs:?}"
    );
    assert!(
        !removed_envs.contains(&(OsStr::new("MANGOHUD"), Some(OsStr::new("1")))),
        "{removed_envs:?}"
    );

    // No saved value: MANGOHUD is not touched.
    let untouched = CommandSpec::new("game")
        .to_command_with_host_mangohud(Start::Spawn, None)
        .unwrap();
    let untouched_envs: Vec<_> = untouched.as_std().get_envs().collect();
    assert!(
        !untouched_envs
            .iter()
            .any(|(k, _)| *k == OsStr::new("MANGOHUD")),
        "{untouched_envs:?}"
    );
}

#[test]
fn error_summary_preserves_multiline_7zip_context_and_skips_wine_noise() {
    let res = ExecResult {
        stdout: String::new(),
        stderr: "0123:fixme:ntdll:NtQuerySystemInformation info_class\n\
                 Command Line Error:\n\
                 Multiple instances for switch:\n\
                 -y\n\
                 [MANGOHUD] ignored\n"
            .into(),
        code: Some(7),
        aborted: false,
    };
    let summary = res.error_summary();
    assert!(summary.contains("Command Line Error:"), "{summary}");
    assert!(
        summary.contains("Multiple instances for switch:"),
        "{summary}"
    );
    assert!(summary.contains("-y"), "{summary}");
    assert!(!summary.contains("fixme"), "{summary}");
    assert!(!summary.contains("[MANGOHUD]"), "{summary}");
}

#[test]
fn error_summary_skips_wine_sync_startup_chatter() {
    for chatter in [
        "ntsync: up and running.",
        "fsync: up and running.",
        "esync: up and running.",
    ] {
        let res = ExecResult {
            stdout: String::new(),
            stderr: format!("wine: failed to initialize graphics subsystem\n{chatter}\n"),
            code: Some(1),
            aborted: false,
        };
        assert_eq!(
            res.error_summary(),
            "wine: failed to initialize graphics subsystem"
        );
    }

    // If startup chatter is the only stderr line, fall back to it rather than failing empty.
    let only_chatter = ExecResult {
        stdout: String::new(),
        stderr: "ntsync: up and running.\n".into(),
        code: Some(1),
        aborted: false,
    };
    assert_eq!(only_chatter.error_summary(), "ntsync: up and running.");
}

#[test]
fn resolve_process_exe_prefers_non_empty_sysinfo_and_falls_back_when_empty() {
    let mut fallback_called = false;
    let direct = resolve_process_exe_with(Some(Path::new(r"C:\Games\App\game.exe")), || {
        fallback_called = true;
        Some(PathBuf::from(r"C:\Fallback\game.exe"))
    });
    assert!(!fallback_called);
    assert_eq!(direct.as_deref(), Some(Path::new(r"C:\Games\App\game.exe")));

    let from_empty = resolve_process_exe_with(Some(Path::new("")), || {
        Some(PathBuf::from(r"C:\Games\AdminGame\game.exe"))
    });
    assert_eq!(
        from_empty.as_deref(),
        Some(Path::new(r"C:\Games\AdminGame\game.exe"))
    );

    let from_none =
        resolve_process_exe_with(None, || Some(PathBuf::from(r"C:\Games\AdminGame\game.exe")));
    assert_eq!(
        from_none.as_deref(),
        Some(Path::new(r"C:\Games\AdminGame\game.exe"))
    );

    assert_eq!(
        resolve_process_exe_with(Some(Path::new("")), || Some(PathBuf::from(""))),
        None
    );
    assert_eq!(resolve_process_exe_with(None, || None), None);
}
