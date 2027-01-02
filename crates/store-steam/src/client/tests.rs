use super::*;

fn argv(spec: &CommandSpec) -> Vec<String> {
    spec.args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect()
}

#[tokio::test]
async fn launches_through_links_or_the_program() {
    let dir = tempfile::tempdir().unwrap();
    let plain = launch_commands(dir.path(), "620", &[], false, &[]).await;
    assert_eq!(
        argv(&plain[0].spec).last().unwrap(),
        "steam://rungameid/620"
    );
    assert!(!plain[0].direct);

    let silent_plain = launch_commands(dir.path(), "620", &[], true, &[]).await;
    let v = argv(&silent_plain[0].spec);
    if steam_program(dir.path()).await.is_some() {
        assert!(silent_plain[0].direct);
        assert_eq!(&v[v.len() - 3..], ["-silent", "-applaunch", "620"]);
        assert!(!silent_plain[1].direct);
        assert_eq!(
            argv(&silent_plain[1].spec).last().unwrap(),
            "steam://rungameid/620"
        );
    } else {
        assert!(!silent_plain[0].direct);
        assert_eq!(v.last().unwrap(), "steam://rungameid/620");
    }

    let args = vec!["-novid".to_string(), "+map test".to_string()];
    let with_args = launch_commands(dir.path(), "620", &args, false, &[]).await;
    let v = argv(&with_args[0].spec);
    if steam_program(dir.path()).await.is_some() {
        assert!(with_args[0].direct);
        assert_eq!(
            &v[v.len() - 4..],
            ["-applaunch", "620", "-novid", "+map test"]
        );
    } else {
        assert_eq!(
            v.last().unwrap(),
            "steam://run/620//-novid%20%22%2Bmap%20test%22/"
        );
    }

    let silent_with_args = launch_commands(dir.path(), "620", &args, true, &[]).await;
    let v = argv(&silent_with_args[0].spec);
    if steam_program(dir.path()).await.is_some() {
        assert!(silent_with_args[0].direct);
        assert_eq!(
            &v[v.len() - 5..],
            ["-silent", "-applaunch", "620", "-novid", "+map test"]
        );
    } else {
        assert_eq!(
            v.last().unwrap(),
            "steam://run/620//-novid%20%22%2Bmap%20test%22/"
        );
    }
}

/// An opener that can't open `steam://` links (Zorin OS with a broken
/// default handler: `xdg-open` exits 4) leaves the link to Steam's own
/// program, as Steam's desktop entry would run it.
#[tokio::test]
async fn a_link_the_opener_refuses_goes_to_steams_program() {
    let steam = CommandSpec::new("/usr/bin/steam");
    let opener = open_url("steam://x").program;
    let tried = std::sync::Arc::new(Mutex::new(Vec::new()));
    // A fake opener refusing every command of `refused`, noting each.
    let refusing = |refused: std::path::PathBuf| {
        let tried = tried.clone();
        move |command: HandoverCommand| -> BoxFuture<'static, Result<()>> {
            tried.lock().push(command.clone());
            let refuses = command.spec.program == refused;
            Box::pin(async move {
                if refuses {
                    anyhow::bail!("it couldn't open it (exit status: 4)")
                }
                Ok(())
            })
        }
    };

    let commands = launch_commands_with(Some(steam.clone()), "620", &[], false, &[]);
    let used = hand_over(refusing(opener.clone()), commands).await.unwrap();
    assert_eq!(used.program, steam.program);
    assert_eq!(argv(&used), ["steam://rungameid/620"]);
    assert_eq!(tried.lock().len(), 2);

    // A working opener is the only one asked when silent is off.
    tried.lock().clear();
    let commands = launch_commands_with(Some(steam.clone()), "620", &[], false, &[]);
    let used = hand_over(refusing("nothing".into()), commands)
        .await
        .unwrap();
    assert_eq!(used.program, opener);
    assert_eq!(tried.lock().len(), 1);

    // Silent mode tries Steam directly with `-silent -applaunch` first, and
    // falls back to `steam://rungameid/<id>` when Steam's program refuses.
    tried.lock().clear();
    let commands = launch_commands_with(Some(steam.clone()), "620", &[], true, &[]);
    let used = hand_over(refusing("nothing".into()), commands)
        .await
        .unwrap();
    assert_eq!(used.program, steam.program);
    assert_eq!(argv(&used), ["-silent", "-applaunch", "620"]);
    assert_eq!(tried.lock().len(), 1);
    assert!(tried.lock()[0].direct);

    tried.lock().clear();
    let commands = launch_commands_with(Some(steam.clone()), "620", &[], true, &[]);
    let used = hand_over(refusing(steam.program.clone()), commands)
        .await
        .unwrap();
    assert_eq!(used.program, opener);
    assert_eq!(argv(&used).last().unwrap(), "steam://rungameid/620");
    assert_eq!(tried.lock().len(), 2);
    assert!(!tried.lock()[1].direct);

    // Without Steam's program the opener's refusal is the error.
    let commands = launch_commands_with(None, "620", &[], false, &[]);
    let e = hand_over(refusing(opener.clone()), commands)
        .await
        .unwrap_err();
    assert!(format!("{e:#}").contains("exit status: 4"), "{e:#}");

    // `-applaunch` that fails falls back to the `run` link (silent on and off).
    let args = ["-novid".to_string()];
    for silent in [false, true] {
        let commands = launch_commands_with(Some(steam.clone()), "620", &args, silent, &[]);
        let used = hand_over(refusing(steam.program.clone()), commands)
            .await
            .unwrap();
        assert_eq!(argv(&used).last().unwrap(), "steam://run/620//-novid/");
    }

    // Every link has the same fallback.
    let link = link_commands("steam://validate/70", Some(steam.clone()), &[]);
    assert_eq!(link.len(), 2);
    assert!(!link[0].direct);
    assert!(link[1].direct);
    assert_eq!(argv(&link[1].spec), ["steam://validate/70"]);
}

#[test]
fn client_args_precede_flags_and_prefer_direct_steam_invocation() {
    let steam = CommandSpec::new("/usr/bin/steam");
    let china = client_args("-steamchina");
    assert_eq!(china, ["-steamchina"]);

    // Non-silent plain launch with client args uses direct `-applaunch` first.
    let plain = launch_commands_with(Some(steam.clone()), "620", &[], false, &china);
    assert_eq!(plain.len(), 2);
    assert!(plain[0].direct);
    assert_eq!(argv(&plain[0].spec), ["-steamchina", "-applaunch", "620"]);
    assert!(!plain[1].direct);
    assert_eq!(
        argv(&plain[1].spec).last().unwrap(),
        "steam://rungameid/620"
    );

    // Silent launch places client args before `-silent -applaunch`.
    let silent = launch_commands_with(
        Some(steam.clone()),
        "620",
        &["-novid".to_string()],
        true,
        &china,
    );
    assert!(silent[0].direct);
    assert_eq!(
        argv(&silent[0].spec),
        ["-steamchina", "-silent", "-applaunch", "620", "-novid"]
    );

    // User-supplied `-silent` is not duplicated.
    let china_silent = client_args("-steamchina -SILENT");
    let dedup = launch_commands_with(Some(steam.clone()), "620", &[], true, &china_silent);
    assert_eq!(
        argv(&dedup[0].spec),
        ["-steamchina", "-SILENT", "-applaunch", "620"]
    );

    // Silent relaunch prepends client args and deduplicates `-silent`.
    assert_eq!(
        argv(&relaunch_silent_command(steam.clone(), &[])),
        ["-silent"]
    );
    assert_eq!(
        argv(&relaunch_silent_command(steam.clone(), &china)),
        ["-steamchina", "-silent"]
    );
    assert_eq!(
        argv(&relaunch_silent_command(steam.clone(), &china_silent)),
        ["-steamchina", "-SILENT"]
    );

    // Non-silent launch with game args places client args before `-applaunch`.
    let with_args = launch_commands_with(
        Some(steam.clone()),
        "620",
        &["-novid".to_string()],
        false,
        &china,
    );
    assert!(with_args[0].direct);
    assert_eq!(
        argv(&with_args[0].spec),
        ["-steamchina", "-applaunch", "620", "-novid"]
    );

    // Links try Steam directly first when client args are set.
    let link = link_commands("steam://validate/70", Some(steam), &china);
    assert_eq!(link.len(), 2);
    assert!(link[0].direct);
    assert_eq!(argv(&link[0].spec), ["-steamchina", "steam://validate/70"]);
    assert!(!link[1].direct);

    // Missing Steam binary still falls back to the URL opener.
    let missing = launch_commands_with(None, "620", &[], false, &china);
    assert_eq!(missing.len(), 1);
    assert!(!missing[0].direct);
    assert_eq!(
        argv(&missing[0].spec).last().unwrap(),
        "steam://rungameid/620"
    );
}

#[test]
fn snap_steam_dir_detection_matches_only_snap_steam() {
    assert!(is_snap_steam_dir(Path::new(
        "/home/u/snap/steam/common/.local/share/Steam"
    )));
    assert!(!is_snap_steam_dir(Path::new("/home/u/.local/share/Steam")));
    assert!(!is_snap_steam_dir(Path::new(
        "/home/u/.var/app/com.valvesoftware.Steam/data/Steam"
    )));
}

/// Launch options with a Windows path and a quoted value, as a user
/// types them for a Windows build.
const OPTIONS: &str = r#"-savedir C:\Users\me\saves "+connect 10.0.0.2:27015""#;

fn expected() -> Vec<String> {
    [
        "-savedir",
        r"C:\Users\me\saves",
        "+connect 10.0.0.2:27015",
        "-novid",
    ]
    .map(String::from)
    .to_vec()
}

#[test]
fn windows_builds_get_their_launch_options_as_written_everywhere() {
    let extra = ["-novid".to_string()];
    let args = game_args(OPTIONS, &extra, true);
    assert_eq!(args, expected());
    // The command line steam.exe gets on Windows, and the one Steam's
    // program gets elsewhere, carry the same arguments (with `-silent`
    // placed before `-applaunch` so it stays a Steam client flag).
    let windows = launch_commands_with(
        Some(CommandSpec::new(r"C:\Program Files (x86)\Steam\steam.exe")),
        "620",
        &args,
        true,
        &[],
    )
    .remove(0)
    .spec;
    let linux = launch_commands_with(
        Some(CommandSpec::new("/usr/bin/steam")),
        "620",
        &args,
        true,
        &[],
    )
    .remove(0)
    .spec;
    assert_eq!(
        windows.program,
        std::path::PathBuf::from(r"C:\Program Files (x86)\Steam\steam.exe")
    );
    let mut want = vec![
        "-silent".to_string(),
        "-applaunch".to_string(),
        "620".to_string(),
    ];
    want.extend(expected());
    assert_eq!(argv(&windows), want);
    assert_eq!(argv(&linux), want);
    // Quoted the way Windows programs read their command line, each
    // argument comes back whole.
    let command_line = argv(&windows)
        .iter()
        .map(|a| irori_core::cmd_spec::windows_arg(a))
        .collect::<Vec<_>>()
        .join(" ");
    assert_eq!(
        irori_core::cmd_spec::split_program_args(true, &command_line),
        want
    );
    // A native build reads this system's quoting.
    if !cfg!(windows) {
        assert_eq!(game_args("-x 'two words'", &[], false), ["-x", "two words"]);
    }
}

#[test]
fn the_link_keeps_each_argument_whole() {
    let link = launch_commands_with(None, "620", &expected(), true, &[])
        .remove(0)
        .spec;
    let link = argv(&link).last().unwrap().clone();
    let encoded = link
        .strip_prefix("steam://run/620//")
        .and_then(|l| l.strip_suffix('/'))
        .unwrap();
    let joined: String = url::form_urlencoded::parse(format!("a={encoded}").as_bytes())
        .next()
        .unwrap()
        .1
        .into_owned();
    assert_eq!(
        irori_core::cmd_spec::split_program_args(true, &joined),
        expected()
    );
}

#[test]
fn links_name_the_app() {
    assert_eq!(ClientLink::Install.url("70"), "steam://install/70");
    assert_eq!(ClientLink::Uninstall.url("70"), "steam://uninstall/70");
    assert_eq!(ClientLink::Verify.url("70"), "steam://validate/70");
    assert_eq!(
        ClientLink::Details.url("70"),
        "steam://nav/games/details/70"
    );
}

#[test]
fn launch_args_match_complete_groups_only_after_the_command() {
    let args = vec!["-title".into(), "two words".into()];
    assert!(contains_launch_args(
        "MANGOHUD=1 %command% -title \"two words\" -novid",
        &args,
        false
    ));
    assert!(!contains_launch_args(
        "wrapper -title \"two words\" %command% -novid",
        &args,
        false
    ));
    assert!(!contains_launch_args("-title two words", &args, false));
}
