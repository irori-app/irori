use std::collections::BTreeMap;

use anyhow::bail;
use irori_core::{Runner, cmd_spec::CommandSpec};
use irori_settings_schema::FirewallMode;
use parking_lot::Mutex;

use super::windows_acl::{
    ACE_FLAG_CONTAINER_INHERIT, ACE_FLAG_INHERIT_ONLY, ACE_FLAG_OBJECT_INHERIT, ACE_TYPE_ALLOWED,
    ACE_TYPE_DENIED, ace_covers_grant, dacl_entries_cover_grant,
};
use super::windows_firewall::{
    IRORI_WFP_FILTER_CONNECT_V4_U128, IRORI_WFP_FILTER_CONNECT_V6_U128,
    IRORI_WFP_FILTER_RECV_ACCEPT_V4_U128, IRORI_WFP_FILTER_RECV_ACCEPT_V6_U128,
    IRORI_WFP_PROVIDER_KEY_U128, IRORI_WFP_SUBLAYER_KEY_U128, WFP_ACTION_BLOCK_CODE,
    WFP_ERR_FILTER_NOT_FOUND, WFP_ERR_NOT_FOUND, WFP_ERR_PROVIDER_NOT_FOUND,
    WFP_ERR_SUBLAYER_NOT_FOUND, WFP_FILTER_FLAG_PERSISTENT, WfpAleLayer, build_wfp_filter_specs,
    cleanup_for_removed_games, cleanup_on_mode_or_global_change, is_wfp_not_found,
};
use super::*;

#[derive(Default)]
struct FakeSystem {
    exists: Mutex<bool>,
    fail_provision: bool,
    fail_grant: bool,
    fail_firewall: bool,
    log: Arc<Mutex<Vec<String>>>,
}

impl SandboxSystem for FakeSystem {
    fn account_exists(&self) -> Result<bool> {
        Ok(*self.exists.lock())
    }

    fn provision(&self, password: &str) -> Result<()> {
        if self.fail_provision {
            bail!("Windows' permission prompt was declined");
        }
        assert!(
            password.len() >= 44,
            "expected high-entropy generated password"
        );
        *self.exists.lock() = true;
        self.log.lock().push("provision".into());
        Ok(())
    }

    fn grant(&self, paths: &[PathBuf]) -> Result<()> {
        if self.fail_grant {
            bail!("access denied");
        }
        for p in paths {
            self.log.lock().push(format!("grant {}", p.display()));
        }
        Ok(())
    }

    fn firewall_block(&self, persistent: bool, legacy_rules: &[String]) -> Result<()> {
        if self.fail_firewall {
            bail!("firewall refused");
        }
        let mode = if persistent {
            "persistent"
        } else {
            "temporary"
        };
        let suffix = if legacy_rules.is_empty() {
            String::new()
        } else {
            format!(" legacy={}", legacy_rules.join(","))
        };
        self.log
            .lock()
            .push(format!("firewall-block {mode}{suffix}"));
        Ok(())
    }

    fn firewall_clear(&self, legacy_rules: &[String]) -> Result<()> {
        let suffix = if legacy_rules.is_empty() {
            String::new()
        } else {
            format!(" legacy={}", legacy_rules.join(","))
        };
        self.log.lock().push(format!("firewall-clear{suffix}"));
        Ok(())
    }

    fn firewall_app_block(&self, exe: &Path, persistent: bool) -> Result<()> {
        if self.fail_firewall {
            bail!("firewall refused");
        }
        let mode = if persistent {
            "persistent"
        } else {
            "temporary"
        };
        self.log
            .lock()
            .push(format!("firewall-app-block {mode} {}", exe.display()));
        Ok(())
    }

    fn firewall_app_clear(&self, exes: &[PathBuf]) -> Result<()> {
        let list: Vec<String> = exes.iter().map(|p| p.display().to_string()).collect();
        let suffix = if list.is_empty() {
            String::new()
        } else {
            format!(" {}", list.join(","))
        };
        self.log.lock().push(format!("firewall-app-clear{suffix}"));
        Ok(())
    }

    fn teardown(&self, rules: &[String]) -> Result<()> {
        for r in rules {
            self.log.lock().push(format!("teardown-rule {r}"));
        }
        *self.exists.lock() = false;
        self.log.lock().push("teardown".into());
        Ok(())
    }
}

#[test]
fn generated_passwords_have_high_entropy_and_windows_complexity() {
    let p1 = generate_password();
    let p2 = generate_password();
    assert_ne!(p1, p2);
    for p in [&p1, &p2] {
        assert!(p.len() >= 47, "len was {}", p.len());
        assert!(p.chars().any(|c| c.is_ascii_uppercase()));
        assert!(p.chars().any(|c| c.is_ascii_lowercase()));
        assert!(p.chars().any(|c| c.is_ascii_digit()));
        assert!(p.chars().any(|c| "!@#$%^&*-_+=".contains(c)));
        assert!(!p.chars().any(|c| c.is_whitespace() || c == '"'));
    }
}

#[test]
fn credentials_roundtrip_and_debug_redacts_password() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("windows-sandbox.json");
    let secret = generate_password();
    save_credentials_at(&path, &secret).unwrap();

    let loaded = load_credentials_at(&path).unwrap().unwrap();
    assert_eq!(loaded.username, SANDBOX_USERNAME);
    assert_eq!(loaded.password, secret);

    let debug = format!("{loaded:?}");
    assert!(!debug.contains(&secret));
    assert!(debug.contains("***"));

    remove_credentials_at(&path).unwrap();
    assert!(load_credentials_at(&path).unwrap().is_none());
    remove_credentials_at(&path).unwrap();
}

#[test]
fn pipe_and_firewall_rule_validation_rejects_injection() {
    assert!(valid_pipe_name(r"\\.\pipe\irori-sandbox-1234-0-abcdef"));
    assert!(!valid_pipe_name(r"\\.\pipe\other-1234"));
    assert!(!valid_pipe_name(r"\\.\pipe\irori-sandbox-"));
    assert!(!valid_pipe_name(r"\\.\pipe\irori-sandbox-1234;calc"));
    assert!(!valid_pipe_name(r"\\.\pipe\irori-sandbox-1234\..\x"));

    let id = GameId::new(Runner::Gog, "1207658924:special/name");
    let rule = firewall_rule_name(&id);
    assert!(valid_firewall_rule(&rule), "generated rule: {rule}");
    assert!(rule.starts_with(FIREWALL_RULE_PREFIX));
    assert!(!valid_firewall_rule("OtherRule-1"));
    assert!(!valid_firewall_rule("IroriSandbox-"));
    assert!(!valid_firewall_rule("IroriSandbox-foo bar"));
    assert!(!valid_firewall_rule("IroriSandbox-foo\"bar"));
}

#[test]
fn helper_arg_parser_enforces_strict_actions_and_fs_guard() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let protected = vec![tmp.path().join("config"), tmp.path().join("data")];
    let game_dir = tmp.path().join("games").join("Hades");
    std::fs::create_dir_all(&game_dir).unwrap();
    std::fs::create_dir_all(&home).unwrap();

    let prov = parse_helper_args(
        &["provision".into(), r"\\.\pipe\irori-sandbox-42-0".into()],
        Some(&home),
        &protected,
    )
    .unwrap();
    assert_eq!(
        prov,
        HelperAction::Provision {
            pipe: r"\\.\pipe\irori-sandbox-42-0".into()
        }
    );

    assert!(
        parse_helper_args(
            &[
                "provision".into(),
                r"\\.\pipe\irori-sandbox-42-0".into(),
                "secret".into()
            ],
            Some(&home),
            &protected,
        )
        .is_err()
    );

    let grant = parse_helper_args(
        &["grant".into(), game_dir.to_string_lossy().into_owned()],
        Some(&home),
        &protected,
    )
    .unwrap();
    assert!(matches!(grant, HelperAction::Grant { paths } if paths.len() == 1));

    for bad in [
        home.to_string_lossy().into_owned(),
        home.join("Downloads").to_string_lossy().into_owned(),
        protected[0].to_string_lossy().into_owned(),
        format!("{}/../escape", game_dir.display()),
        "relative/game".to_string(),
        "/usr/bin".to_string(),
        "/".to_string(),
    ] {
        assert!(
            parse_helper_args(&["grant".into(), bad.clone()], Some(&home), &protected).is_err(),
            "unsafe grant path should fail: {bad}"
        );
    }

    let block_persistent = parse_helper_args(
        &[
            "firewall-block".into(),
            "persistent".into(),
            "IroriSandbox-gog-123".into(),
        ],
        Some(&home),
        &protected,
    )
    .unwrap();
    assert_eq!(
        block_persistent,
        HelperAction::FirewallBlock {
            persistent: true,
            legacy_rules: vec!["IroriSandbox-gog-123".into()],
        }
    );

    let block_temp = parse_helper_args(
        &["firewall-block".into(), "temporary".into()],
        Some(&home),
        &protected,
    )
    .unwrap();
    assert_eq!(
        block_temp,
        HelperAction::FirewallBlock {
            persistent: false,
            legacy_rules: Vec::new(),
        }
    );

    assert!(
        parse_helper_args(&["firewall-block".into()], Some(&home), &protected).is_err(),
        "missing mode must fail"
    );
    assert!(
        parse_helper_args(
            &["firewall-block".into(), "always".into()],
            Some(&home),
            &protected,
        )
        .is_err()
    );
    assert!(
        parse_helper_args(
            &[
                "firewall-block".into(),
                "persistent".into(),
                "WindowsFirewallRule".into(),
            ],
            Some(&home),
            &protected,
        )
        .is_err()
    );

    assert_eq!(
        parse_helper_args(&["firewall-clear".into()], Some(&home), &protected).unwrap(),
        HelperAction::FirewallClear {
            legacy_rules: Vec::new()
        }
    );
    assert_eq!(
        parse_helper_args(
            &["firewall-clear".into(), "IroriSandbox-gog-123".into()],
            Some(&home),
            &protected,
        )
        .unwrap(),
        HelperAction::FirewallClear {
            legacy_rules: vec!["IroriSandbox-gog-123".into()]
        }
    );
    assert!(
        parse_helper_args(
            &["firewall-clear".into(), "NotIrori".into()],
            Some(&home),
            &protected,
        )
        .is_err()
    );
    assert!(
        parse_helper_args(
            &["teardown".into(), "IroriSandbox-gog-123".into()],
            Some(&home),
            &protected,
        )
        .is_ok()
    );
    assert!(parse_helper_args(&["unknown".into()], Some(&home), &protected).is_err());
}

#[test]
fn sandbox_env_filters_secrets_and_redirects_home() {
    let host = [
        ("SYSTEMROOT", r"C:\Windows"),
        ("PATH", r"C:\Windows\System32"),
        ("DXVK_HUD", "fps"),
        ("GITHUB_TOKEN", "ghp_secret"),
        ("AWS_SECRET_ACCESS_KEY", "secret"),
        ("MY_PASSWORD", "hunter2"),
        ("SSH_AUTH_SOCK", "/tmp/ssh"),
        ("RANDOM_USER_VAR", "drop-me"),
    ]
    .map(|(k, v)| (k.to_string(), v.to_string()));
    let mut launch = BTreeMap::new();
    launch.insert("GAME_FLAG".into(), "1".into());
    launch.insert("REMOVE_ME".into(), "gone".into());

    let home = Path::new("/tmp/irori-sandbox-home");
    let env = sandbox_env(host, &launch, &["REMOVE_ME".into()], Some(home));

    assert_eq!(
        env.get("SYSTEMROOT").map(String::as_str),
        Some(r"C:\Windows")
    );
    assert_eq!(env.get("DXVK_HUD").map(String::as_str), Some("fps"));
    assert_eq!(env.get("GAME_FLAG").map(String::as_str), Some("1"));
    assert_eq!(env.get("IRORI_SANDBOX").map(String::as_str), Some("1"));
    assert_eq!(
        env.get("USERPROFILE").map(String::as_str),
        Some("/tmp/irori-sandbox-home")
    );
    assert!(env.get("APPDATA").is_some_and(|v| v.contains("Roaming")));
    assert!(env.get("LOCALAPPDATA").is_some_and(|v| v.contains("Local")));
    assert!(env.get("TEMP").is_some_and(|v| v.contains("Temp")));
    assert!(!env.contains_key("GITHUB_TOKEN"));
    assert!(!env.contains_key("AWS_SECRET_ACCESS_KEY"));
    assert!(!env.contains_key("MY_PASSWORD"));
    assert!(!env.contains_key("SSH_AUTH_SOCK"));
    assert!(!env.contains_key("RANDOM_USER_VAR"));
    assert!(!env.contains_key("REMOVE_ME"));

    let block = encode_environment_block(&env);
    assert!(block.ends_with(&[0, 0]));
    assert_eq!(
        env.get("USERNAME").map(String::as_str),
        Some(SANDBOX_USERNAME)
    );
    assert!(!env.contains_key("HOMEDRIVE"));
    assert!(!env.contains_key("HOMEPATH"));

    // Windows drive-rooted paths (including verbatim `\\?\` prefix) populate
    // HOMEDRIVE, HOMEPATH, COMPUTERNAME, and USERDOMAIN without leaking host USERNAME.
    let win_host = [
        ("SYSTEMROOT", r"C:\Windows"),
        ("COMPUTERNAME", "GAMING-PC"),
        ("USERNAME", "real-host-user"),
        ("USERDOMAIN", "CORP-DOMAIN"),
    ]
    .map(|(k, v)| (k.to_string(), v.to_string()));
    let win_home = Path::new(r"\\?\C:\Users\real-host-user\AppData\Local\irori\sandbox\gog\tomb");
    let win_env = sandbox_env(win_host, &BTreeMap::new(), &[], Some(win_home));
    assert_eq!(
        win_env.get("USERPROFILE").map(String::as_str),
        Some(r"C:\Users\real-host-user\AppData\Local\irori\sandbox\gog\tomb")
    );
    assert_eq!(win_env.get("HOMEDRIVE").map(String::as_str), Some("C:"));
    assert_eq!(
        win_env.get("HOMEPATH").map(String::as_str),
        Some(r"\Users\real-host-user\AppData\Local\irori\sandbox\gog\tomb")
    );
    assert_eq!(
        win_env.get("USERNAME").map(String::as_str),
        Some(SANDBOX_USERNAME)
    );
    assert_eq!(
        win_env.get("COMPUTERNAME").map(String::as_str),
        Some("GAMING-PC")
    );
    assert_eq!(
        win_env.get("USERDOMAIN").map(String::as_str),
        Some("GAMING-PC")
    );
}

#[test]
fn windows_command_line_quotes_paths_and_preserves_raw_args() {
    let spec = CommandSpec::new(r"C:\My Games\Hades\Hades.exe")
        .arg("--windowed")
        .arg(r"--save-dir=C:\My Saves\Slot 1")
        .raw_arg(r"/D=C:\Raw Path");
    let cmd = windows_command_line(&spec);
    assert!(cmd.starts_with(r#""C:\My Games\Hades\Hades.exe" --windowed "#));
    assert!(cmd.contains(r#""--save-dir=C:\My Saves\Slot 1""#));
    assert!(cmd.ends_with(r"/D=C:\Raw Path"));
}

#[test]
fn ace_covers_grant_checks_mask_flags_inherit_only_and_deny() {
    let needed_mask = 0x0013_01bf; // Modify
    let needed_flags = ACE_FLAG_OBJECT_INHERIT | ACE_FLAG_CONTAINER_INHERIT;

    // Exact match and superset mask are accepted.
    assert!(ace_covers_grant(
        ACE_TYPE_ALLOWED,
        needed_mask,
        needed_flags,
        needed_mask,
        needed_flags
    ));
    assert!(ace_covers_grant(
        ACE_TYPE_ALLOWED,
        0x001f_01ff,
        needed_flags | 0x10,
        needed_mask,
        needed_flags
    ));

    // Missing DELETE (0x0001_0000), FILE_GENERIC_WRITE (0x0012_0116 bits such as FILE_WRITE_DATA 0x2),
    // or missing inheritance flag is rejected.
    assert!(!ace_covers_grant(
        ACE_TYPE_ALLOWED,
        needed_mask & !0x0001_0000,
        needed_flags,
        needed_mask,
        needed_flags
    ));
    assert!(!ace_covers_grant(
        ACE_TYPE_ALLOWED,
        needed_mask & !0x0000_0002,
        needed_flags,
        needed_mask,
        needed_flags
    ));
    assert!(!ace_covers_grant(
        ACE_TYPE_ALLOWED,
        needed_mask,
        ACE_FLAG_OBJECT_INHERIT,
        needed_mask,
        needed_flags
    ));

    // INHERIT_ONLY_ACE does not grant access to the folder itself.
    assert!(!ace_covers_grant(
        ACE_TYPE_ALLOWED,
        needed_mask,
        needed_flags | ACE_FLAG_INHERIT_ONLY,
        needed_mask,
        needed_flags
    ));

    // Non-allow ACE types are rejected.
    assert!(!ace_covers_grant(
        ACE_TYPE_DENIED,
        needed_mask,
        needed_flags,
        needed_mask,
        needed_flags
    ));

    // Any ACCESS_DENIED_ACE for the sandbox SID short-circuits DACL check to false,
    // whether before or after a covering ACCESS_ALLOWED_ACE.
    assert!(!dacl_entries_cover_grant(
        [
            (ACE_TYPE_ALLOWED, needed_mask, needed_flags, true),
            (ACE_TYPE_DENIED, 0x0002_0000, 0, true),
        ],
        needed_mask,
        needed_flags
    ));
    assert!(!dacl_entries_cover_grant(
        [
            (ACE_TYPE_DENIED, 0x0002_0000, 0, true),
            (ACE_TYPE_ALLOWED, needed_mask, needed_flags, true),
        ],
        needed_mask,
        needed_flags
    ));
    // INHERIT_ONLY_ACE for sandbox SID alone does not cover the directory itself.
    assert!(!dacl_entries_cover_grant(
        [(
            ACE_TYPE_ALLOWED,
            needed_mask,
            needed_flags | ACE_FLAG_INHERIT_ONLY,
            true
        )],
        needed_mask,
        needed_flags
    ));
    // Covering ACE for an unrelated SID is ignored.
    assert!(!dacl_entries_cover_grant(
        [(ACE_TYPE_ALLOWED, needed_mask, needed_flags, false)],
        needed_mask,
        needed_flags
    ));
    // Deny for a different SID does not invalidate our allow ACE.
    assert!(dacl_entries_cover_grant(
        [
            (ACE_TYPE_DENIED, needed_mask, 0, false),
            (ACE_TYPE_ALLOWED, needed_mask, needed_flags, true),
        ],
        needed_mask,
        needed_flags
    ));
}

#[test]
fn wfp_guids_and_four_layer_filter_specs_are_unique_and_complete() {
    let keys = [
        IRORI_WFP_PROVIDER_KEY_U128,
        IRORI_WFP_SUBLAYER_KEY_U128,
        IRORI_WFP_FILTER_CONNECT_V4_U128,
        IRORI_WFP_FILTER_CONNECT_V6_U128,
        IRORI_WFP_FILTER_RECV_ACCEPT_V4_U128,
        IRORI_WFP_FILTER_RECV_ACCEPT_V6_U128,
    ];
    let unique: std::collections::BTreeSet<u128> = keys.into_iter().collect();
    assert_eq!(unique.len(), 6);
    assert!(keys.iter().all(|&k| k != 0));

    let persistent = build_wfp_filter_specs(true);
    let layers: Vec<WfpAleLayer> = persistent.iter().map(|s| s.layer).collect();
    assert_eq!(
        layers,
        vec![
            WfpAleLayer::AuthConnectV4,
            WfpAleLayer::AuthConnectV6,
            WfpAleLayer::AuthRecvAcceptV4,
            WfpAleLayer::AuthRecvAcceptV6,
        ]
    );
    for spec in persistent {
        assert_eq!(spec.flags, WFP_FILTER_FLAG_PERSISTENT);
        assert_eq!(spec.action_type, WFP_ACTION_BLOCK_CODE);
        assert_eq!(spec.weight, 15);
    }

    let temporary = build_wfp_filter_specs(false);
    for spec in temporary {
        assert_eq!(spec.flags, 0);
        assert_eq!(spec.action_type, WFP_ACTION_BLOCK_CODE);
    }

    assert!(is_wfp_not_found(
        WFP_ERR_FILTER_NOT_FOUND,
        WFP_ERR_FILTER_NOT_FOUND
    ));
    assert!(is_wfp_not_found(
        WFP_ERR_PROVIDER_NOT_FOUND,
        WFP_ERR_PROVIDER_NOT_FOUND
    ));
    assert!(is_wfp_not_found(
        WFP_ERR_SUBLAYER_NOT_FOUND,
        WFP_ERR_SUBLAYER_NOT_FOUND
    ));
    assert!(is_wfp_not_found(
        WFP_ERR_NOT_FOUND,
        WFP_ERR_FILTER_NOT_FOUND
    ));
    assert!(!is_wfp_not_found(
        WFP_ERR_PROVIDER_NOT_FOUND,
        WFP_ERR_FILTER_NOT_FOUND
    ));
    assert!(!is_wfp_not_found(0x8032_0035, WFP_ERR_FILTER_NOT_FOUND));
    assert!(!is_wfp_not_found(5, WFP_ERR_FILTER_NOT_FOUND));
}

#[test]
fn firewall_journal_serialization_round_trips_and_defaults_safely() {
    let default_journal: FirewallJournal = serde_json::from_str("{}").unwrap();
    assert!(!default_journal.sid_blocked);
    assert!(default_journal.blocked_games.is_empty());
    assert_eq!(default_journal.mode, FirewallMode::Persistent);

    let mut journal = FirewallJournal {
        sid_blocked: true,
        mode: FirewallMode::Temporary,
        ..Default::default()
    };
    journal.blocked_games.insert("gog:hades".into());
    let json = serde_json::to_string(&journal).unwrap();
    let round: FirewallJournal = serde_json::from_str(&json).unwrap();
    assert_eq!(round, journal);

    let snake_json = r#"{"sid_blocked":true,"blocked_games":["itch:celeste"],"mode":"persistent"}"#;
    let snake: FirewallJournal = serde_json::from_str(snake_json).unwrap();
    assert!(snake.sid_blocked);
    assert!(snake.blocked_games.contains("itch:celeste"));
    assert_eq!(snake.mode, FirewallMode::Persistent);

    // Legacy netsh rules extracted from journal are capped at MAX_TEARDOWN_RULES (64).
    let mut big = FirewallJournal::default();
    for i in 0..80 {
        big.rules.push(FirewallEntry {
            rule: format!("IroriSandbox-gog-game{i}"),
            game: format!("gog:game{i}"),
            since: 1,
        });
    }
    assert_eq!(valid_legacy_rules(&big).len(), 64);
}

#[test]
fn persistent_mode_uses_single_uac_and_zero_on_repeat_launches_and_exits() {
    let tmp = tempfile::tempdir().unwrap();
    let creds = tmp.path().join("config").join("windows-sandbox.json");
    let journal = tmp.path().join("state").join("sandbox-firewall.json");
    let home = tmp.path().join("home");
    let protected = vec![tmp.path().join("config"), tmp.path().join("data")];
    let game_dir = tmp.path().join("games").join("Hades");
    let sandbox_home = tmp.path().join("sandbox").join("gog").join("hades");
    std::fs::create_dir_all(&game_dir).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    let id1 = GameId::new(Runner::Gog, "hades");
    let id2 = GameId::new(Runner::Itch, "celeste");

    let fake = Arc::new(FakeSystem::default());
    let sys: Arc<dyn SandboxSystem> = fake.clone();
    provision_account(&*sys, &creds).unwrap();
    fake.log.lock().clear();

    // First persistent noNetwork=true launch installs WFP filters once.
    let p1 = prepare_launch(
        &sys,
        &creds,
        &journal,
        &id1,
        Some(&game_dir),
        sandbox_home.clone(),
        SandboxSettings {
            no_network: true,
            no_home: true,
        },
        FirewallMode::Persistent,
        None,
        Some(&home),
        &protected,
    )
    .unwrap();
    for expected in [
        sandbox_home.join("Documents"),
        sandbox_home.join("Saved Games"),
        sandbox_home.join("AppData").join("Roaming"),
        sandbox_home.join("AppData").join("Local"),
        sandbox_home.join("AppData").join("LocalLow"),
        sandbox_home.join("Temp"),
    ] {
        assert!(
            expected.is_dir(),
            "missing sandbox subdir: {}",
            expected.display()
        );
    }
    assert_eq!(
        fake.log
            .lock()
            .iter()
            .filter(|l| l.starts_with("firewall-block"))
            .count(),
        1
    );
    p1.firewall.unwrap().end().unwrap();
    assert!(
        !fake
            .log
            .lock()
            .iter()
            .any(|l| l.starts_with("firewall-clear")),
        "persistent exit must not clear WFP filters"
    );

    // Second persistent noNetwork=true, noHome=true launch triggers zero firewall helper calls.
    fake.log.lock().clear();
    let p2 = prepare_launch(
        &sys,
        &creds,
        &journal,
        &id2,
        Some(&game_dir),
        sandbox_home,
        SandboxSettings {
            no_network: true,
            no_home: true,
        },
        FirewallMode::Persistent,
        None,
        Some(&home),
        &protected,
    )
    .unwrap();
    assert!(
        !fake.log.lock().iter().any(|l| l.starts_with("firewall-")),
        "repeat persistent launch must require zero UAC firewall calls"
    );
    p2.firewall.unwrap().end().unwrap();

    let state: FirewallJournal = json_store::read_or_default(&journal);
    assert!(state.sid_blocked);
    assert_eq!(state.mode, FirewallMode::Persistent);
    assert!(state.blocked_games.contains(&id1.key()));
    assert!(state.blocked_games.contains(&id2.key()));
}

#[test]
fn temporary_mode_conflict_check_and_cleanup_triggers_work_end_to_end() {
    let tmp = tempfile::tempdir().unwrap();
    let creds = tmp.path().join("config").join("windows-sandbox.json");
    let journal = tmp.path().join("state").join("sandbox-firewall.json");
    let home = tmp.path().join("home");
    let protected = vec![tmp.path().join("config"), tmp.path().join("data")];
    let game_dir = tmp.path().join("games").join("Celeste");
    let sandbox_home = tmp.path().join("sandbox").join("itch").join("celeste");
    std::fs::create_dir_all(&game_dir).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    let id1 = GameId::new(Runner::Itch, "celeste");
    let id2 = GameId::new(Runner::Gog, "hades");

    let fake = Arc::new(FakeSystem::default());
    let sys: Arc<dyn SandboxSystem> = fake.clone();
    provision_account(&*sys, &creds).unwrap();

    // Temporary mode installs temporary WFP filters and removes them on exit.
    let prepared = prepare_launch(
        &sys,
        &creds,
        &journal,
        &id1,
        Some(&game_dir),
        sandbox_home.clone(),
        SandboxSettings {
            no_network: true,
            no_home: true,
        },
        FirewallMode::Temporary,
        None,
        Some(&home),
        &protected,
    )
    .unwrap();
    assert!(
        fake.log
            .lock()
            .iter()
            .any(|l| l == "firewall-block temporary")
    );
    prepared.firewall.unwrap().end().unwrap();
    assert!(fake.log.lock().iter().any(|l| l == "firewall-clear"));
    let state: FirewallJournal = json_store::read_or_default(&journal);
    assert!(!state.sid_blocked);
    assert!(state.blocked_games.is_empty());

    // Persistent launch sets sid_blocked = true.
    let p_persist = prepare_launch(
        &sys,
        &creds,
        &journal,
        &id1,
        Some(&game_dir),
        sandbox_home.clone(),
        SandboxSettings {
            no_network: true,
            no_home: true,
        },
        FirewallMode::Persistent,
        None,
        Some(&home),
        &protected,
    )
    .unwrap();
    p_persist.firewall.unwrap().end().unwrap();

    // Launching noNetwork=false while an active noNetwork=true game is running refuses
    // with an actionable error (not SandboxProblem::ProvisionFailed, since the
    // account is already provisioned).
    let conflict_err = prepare_launch(
        &sys,
        &creds,
        &journal,
        &id2,
        Some(&game_dir),
        sandbox_home.clone(),
        SandboxSettings {
            no_network: false,
            no_home: true,
        },
        FirewallMode::Persistent,
        Some("Celeste"),
        Some(&home),
        &protected,
    )
    .err()
    .unwrap();
    assert!(SandboxUnavailable::of(&conflict_err).is_none());
    assert!(conflict_err.to_string().contains("Celeste"));

    // When no active noNetwork=true game is running, launching noNetwork=false clears SID filter.
    fake.log.lock().clear();
    let open_launch = prepare_launch(
        &sys,
        &creds,
        &journal,
        &id2,
        Some(&game_dir),
        sandbox_home.clone(),
        SandboxSettings {
            no_network: false,
            no_home: true,
        },
        FirewallMode::Persistent,
        None,
        Some(&home),
        &protected,
    )
    .unwrap();
    assert!(open_launch.firewall.is_none());
    assert!(fake.log.lock().iter().any(|l| l == "firewall-clear"));
    assert!(!json_store::read_or_default::<FirewallJournal>(&journal).sid_blocked);

    // Re-block id1 and id2, then verify partial removal keeps filters active until last game leaves.
    for gid in [&id1, &id2] {
        prepare_launch(
            &sys,
            &creds,
            &journal,
            gid,
            Some(&game_dir),
            sandbox_home.clone(),
            SandboxSettings {
                no_network: true,
                no_home: true,
            },
            FirewallMode::Persistent,
            None,
            Some(&home),
            &protected,
        )
        .unwrap()
        .firewall
        .unwrap()
        .end()
        .unwrap();
    }
    fake.log.lock().clear();
    // Removing id1 while id2 remains must not clear WFP filters.
    cleanup_for_removed_games(&*sys, &journal, &[id1.key()], false).unwrap();
    assert!(!fake.log.lock().iter().any(|l| l == "firewall-clear"));
    let after_first_remove: FirewallJournal = json_store::read_or_default(&journal);
    assert!(after_first_remove.sid_blocked);
    assert!(!after_first_remove.blocked_games.contains(&id1.key()));
    assert!(after_first_remove.blocked_games.contains(&id2.key()));

    // Removing the last game while another noNetwork=true game is active in memory keeps WFP active.
    cleanup_for_removed_games(&*sys, &journal, &[id2.key()], true).unwrap();
    assert!(!fake.log.lock().iter().any(|l| l == "firewall-clear"));

    // Removing the last game when idle clears WFP filters.
    update_firewall_journal(&journal, |j| {
        j.sid_blocked = true;
        j.blocked_games.insert(id2.key());
    })
    .unwrap();
    fake.log.lock().clear();
    cleanup_for_removed_games(&*sys, &journal, &[id2.key()], false).unwrap();
    assert!(fake.log.lock().iter().any(|l| l == "firewall-clear"));
    assert!(!json_store::read_or_default::<FirewallJournal>(&journal).sid_blocked);

    // Global noNetwork toggle-off retains games that still block network, and clears only when empty.
    update_firewall_journal(&journal, |j| {
        j.sid_blocked = true;
        j.mode = FirewallMode::Persistent;
        j.blocked_games.insert(id1.key());
        j.blocked_games.insert(id2.key());
    })
    .unwrap();
    fake.log.lock().clear();
    cleanup_on_mode_or_global_change(
        &*sys,
        &journal,
        FirewallMode::Persistent,
        |k| k == id2.key(),
        false,
    )
    .unwrap();
    assert!(!fake.log.lock().iter().any(|l| l == "firewall-clear"));
    let partial_global: FirewallJournal = json_store::read_or_default(&journal);
    assert!(partial_global.sid_blocked);
    assert_eq!(partial_global.blocked_games, BTreeSet::from([id2.key()]));

    cleanup_on_mode_or_global_change(&*sys, &journal, FirewallMode::Persistent, |_| false, false)
        .unwrap();
    assert!(fake.log.lock().iter().any(|l| l == "firewall-clear"));
    assert!(!json_store::read_or_default::<FirewallJournal>(&journal).sid_blocked);

    // Mode switch from Persistent to Temporary clears idle filters.
    update_firewall_journal(&journal, |j| {
        j.sid_blocked = true;
        j.mode = FirewallMode::Persistent;
        j.blocked_games.insert(id1.key());
    })
    .unwrap();
    fake.log.lock().clear();
    cleanup_on_mode_or_global_change(&*sys, &journal, FirewallMode::Temporary, |_| true, false)
        .unwrap();
    assert!(fake.log.lock().iter().any(|l| l == "firewall-clear"));
    let switched: FirewallJournal = json_store::read_or_default(&journal);
    assert!(!switched.sid_blocked);
    assert_eq!(switched.mode, FirewallMode::Temporary);
    assert!(switched.blocked_games.is_empty());
}

#[test]
fn lifecycle_status_provision_crash_recovery_drop_and_teardown() {
    let tmp = tempfile::tempdir().unwrap();
    let creds = tmp.path().join("config").join("windows-sandbox.json");
    let journal = tmp.path().join("state").join("sandbox-firewall.json");
    let home = tmp.path().join("home");
    let protected = vec![tmp.path().join("config"), tmp.path().join("data")];
    let game_dir = tmp.path().join("games").join("Hades");
    let sandbox_home = tmp.path().join("sandbox").join("gog").join("hades");
    std::fs::create_dir_all(&game_dir).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    let id = GameId::new(Runner::Gog, "hades");

    let fake = Arc::new(FakeSystem::default());
    let sys: Arc<dyn SandboxSystem> = fake.clone();

    assert_eq!(query_status(&*sys, &creds), SandboxStatus::NotProvisioned);
    let err = prepare_launch(
        &sys,
        &creds,
        &journal,
        &id,
        Some(&game_dir),
        sandbox_home.clone(),
        SandboxSettings {
            no_network: true,
            no_home: true,
        },
        FirewallMode::Persistent,
        None,
        Some(&home),
        &protected,
    )
    .err()
    .unwrap();
    assert_eq!(
        SandboxUnavailable::of(&err).unwrap().problem,
        SandboxProblem::NotProvisioned
    );

    provision_account(&*sys, &creds).unwrap();
    assert_eq!(query_status(&*sys, &creds), SandboxStatus::Ready);

    remove_credentials_at(&creds).unwrap();
    assert_eq!(
        query_status(&*sys, &creds),
        SandboxStatus::CredentialsMissing
    );

    provision_account(&*sys, &creds).unwrap();
    assert_eq!(query_status(&*sys, &creds), SandboxStatus::Ready);

    // Crash recovery in Temporary mode clears WFP and legacy netsh rules.
    update_firewall_journal(&journal, |j| {
        j.sid_blocked = true;
        j.mode = FirewallMode::Temporary;
        j.blocked_games.insert(id.key());
        j.rules.push(FirewallEntry {
            rule: "IroriSandbox-gog-crashed".into(),
            game: id.key(),
            since: 1,
        });
    })
    .unwrap();
    fake.log.lock().clear();
    recover_firewall_rules(&*sys, &journal).unwrap();
    assert!(
        fake.log
            .lock()
            .iter()
            .any(|l| l == "firewall-clear legacy=IroriSandbox-gog-crashed")
    );
    let recovered: FirewallJournal = json_store::read_or_default(&journal);
    assert!(!recovered.sid_blocked);
    assert!(recovered.rules.is_empty());

    // Persistent recovery with valid and invalid legacy rules forwards only valid IroriSandbox-* names.
    update_firewall_journal(&journal, |j| {
        j.sid_blocked = true;
        j.mode = FirewallMode::Persistent;
        j.blocked_games.insert(id.key());
        j.rules.push(FirewallEntry {
            rule: "IroriSandbox-gog-legacy".into(),
            game: id.key(),
            since: 1,
        });
        j.rules.push(FirewallEntry {
            rule: "MaliciousRule;calc".into(),
            game: id.key(),
            since: 2,
        });
    })
    .unwrap();
    fake.log.lock().clear();
    recover_firewall_rules(&*sys, &journal).unwrap();
    assert!(
        fake.log
            .lock()
            .iter()
            .any(|l| l == "firewall-block persistent legacy=IroriSandbox-gog-legacy")
    );
    let persistent_recovered: FirewallJournal = json_store::read_or_default(&journal);
    assert!(persistent_recovered.sid_blocked);
    assert!(persistent_recovered.rules.is_empty());

    // Dropping a Temporary guard triggers background cleanup.
    fake.log.lock().clear();
    let prepared = prepare_launch(
        &sys,
        &creds,
        &journal,
        &id,
        Some(&game_dir),
        sandbox_home,
        SandboxSettings {
            no_network: true,
            no_home: true,
        },
        FirewallMode::Temporary,
        None,
        Some(&home),
        &protected,
    )
    .unwrap();
    drop(prepared.firewall);
    for _ in 0..200 {
        if fake
            .log
            .lock()
            .iter()
            .any(|l| l.starts_with("firewall-clear"))
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(
        fake.log
            .lock()
            .iter()
            .any(|l| l.starts_with("firewall-clear"))
    );

    teardown_account(&*sys, &creds, &journal).unwrap();
    assert_eq!(query_status(&*sys, &creds), SandboxStatus::NotProvisioned);
    assert!(load_credentials_at(&creds).unwrap().is_none());
}

#[test]
fn failed_provision_never_writes_credentials() {
    let tmp = tempfile::tempdir().unwrap();
    let creds = tmp.path().join("config").join("windows-sandbox.json");
    let declined = FakeSystem {
        fail_provision: true,
        ..FakeSystem::default()
    };
    assert!(provision_account(&declined, &creds).is_err());
    assert!(load_credentials_at(&creds).unwrap().is_none());
}

#[cfg(unix)]
#[test]
fn validate_grant_path_rejects_symlinks_to_home_or_protected_dirs() {
    use std::os::unix::fs::symlink;

    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let downloads = home.join("Downloads");
    let config = tmp.path().join("config");
    let games = tmp.path().join("games");
    let hades = games.join("Hades");
    for dir in [&home, &downloads, &config, &hades] {
        std::fs::create_dir_all(dir).unwrap();
    }
    let protected = vec![config.clone(), tmp.path().join("data")];

    let link_home = games.join("link-home");
    let link_downloads = games.join("link-downloads");
    let link_config = games.join("link-config");
    let link_hades = games.join("link-hades");
    symlink(&home, &link_home).unwrap();
    symlink(&downloads, &link_downloads).unwrap();
    symlink(&config, &link_config).unwrap();
    symlink(&hades, &link_hades).unwrap();

    for bad in [
        link_home.clone(),
        link_downloads,
        link_config,
        link_home.join("FutureChild"),
    ] {
        assert!(
            validate_grant_path(&bad, Some(&home), &protected).is_err(),
            "symlinked unsafe target should be rejected: {}",
            bad.display()
        );
        assert!(
            parse_helper_args(
                &["grant".into(), bad.to_string_lossy().into_owned()],
                Some(&home),
                &protected,
            )
            .is_err(),
            "grant helper should reject symlinked unsafe target: {}",
            bad.display()
        );
    }

    let resolved = validate_grant_path(&link_hades, Some(&home), &protected).unwrap();
    assert_eq!(resolved, std::fs::canonicalize(&hades).unwrap());
}

#[test]
fn format_sandbox_spawn_error_explains_elevation_required() {
    let elev = super::format_sandbox_spawn_error(std::io::Error::from_raw_os_error(740));
    let msg = format!("{elev:#}");
    assert!(msg.contains("administrator privileges"), "{msg}");
    assert!(msg.contains("Turn off the sandbox"), "{msg}");

    let other = super::format_sandbox_spawn_error(std::io::Error::from_raw_os_error(5));
    let other_msg = format!("{other:#}");
    assert!(
        other_msg.contains("Could not launch game under Windows sandbox account"),
        "{other_msg}"
    );
}

#[test]
fn ext_worker_sandbox_config_defaults_and_job_limits_enforce_zero_uac_caps() {
    let mut cfg =
        ExtWorkerSandboxConfig::new(PathBuf::from(r"C:\Program Files\Irori\irori-ext-host.exe"));
    cfg.args = vec!["--worker".into(), "slot 1".into()];
    cfg.cwd = Some(PathBuf::from(r"C:\Program Files\Irori"));
    cfg.env = ext_worker_env(
        [
            ("SYSTEMROOT".into(), r"C:\Windows".into()),
            ("WINDIR".into(), r"C:\Windows".into()),
            ("GITHUB_TOKEN".into(), "ghp_secret".into()),
            ("AWS_SECRET_ACCESS_KEY".into(), "secret".into()),
            ("RANDOM_VAR".into(), "drop".into()),
        ],
        &BTreeMap::from([
            ("IRORI_EXT_SLOT".into(), "default".into()),
            ("MY_PASSWORD".into(), "should-strip".into()),
        ]),
    );
    cfg.validate().unwrap();

    assert_eq!(LOW_INTEGRITY_SID, "S-1-16-4096");
    let limits = cfg.job_limits();
    assert_eq!(
        limits.limit_flags,
        JOB_LIMIT_KILL_ON_JOB_CLOSE
            | JOB_LIMIT_ACTIVE_PROCESS
            | JOB_LIMIT_PROCESS_MEMORY
            | JOB_LIMIT_JOB_MEMORY
            | JOB_LIMIT_DIE_ON_UNHANDLED_EXCEPTION
    );
    assert_eq!(limits.active_process_limit, 1);
    assert_eq!(limits.process_memory_limit, 128 * 1024 * 1024);
    assert_eq!(limits.job_memory_limit, 128 * 1024 * 1024);
    assert_eq!(limits.ui_restrictions_class, JOB_UILIMIT_ALL);

    assert_eq!(
        cfg.env.get("SYSTEMROOT").map(String::as_str),
        Some(r"C:\Windows")
    );
    assert_eq!(
        cfg.env.get("WINDIR").map(String::as_str),
        Some(r"C:\Windows")
    );
    assert_eq!(
        cfg.env.get("IRORI_EXT_SLOT").map(String::as_str),
        Some("default")
    );
    assert!(!cfg.env.contains_key("GITHUB_TOKEN"));
    assert!(!cfg.env.contains_key("AWS_SECRET_ACCESS_KEY"));
    assert!(!cfg.env.contains_key("MY_PASSWORD"));
    assert!(!cfg.env.contains_key("RANDOM_VAR"));

    let cmd = cfg.command_line();
    assert_eq!(
        cmd,
        r#""C:\Program Files\Irori\irori-ext-host.exe" --worker "slot 1""#
    );
    assert!(cfg.environment_block().ends_with(&[0, 0]));
}

#[test]
fn ext_worker_sandbox_config_rejects_invalid_paths_secrets_and_caps() {
    let base = || ExtWorkerSandboxConfig::new(PathBuf::from(r"C:\Irori\irori-ext-host.exe"));

    // Relative and parent-traversal executables fail.
    for bad in [
        PathBuf::from("irori-ext-host.exe"),
        PathBuf::from(r"C:\Irori\..\evil.exe"),
        PathBuf::from("C:\\Irori\\bad\0.exe"),
        PathBuf::from(r#"C:\Irori\bad".exe"#),
    ] {
        let cfg = ExtWorkerSandboxConfig::new(bad);
        assert!(cfg.validate().is_err());
    }

    // Invalid cwd fails.
    let mut bad_cwd = base();
    bad_cwd.cwd = Some(PathBuf::from(r"relative\dir"));
    assert!(bad_cwd.validate().is_err());

    // NUL in args fails.
    let mut bad_arg = base();
    bad_arg.args.push("bad\0arg".into());
    assert!(bad_arg.validate().is_err());

    // Secret env var fails defense-in-depth validation.
    let mut bad_env = base();
    bad_env.env.insert("API_TOKEN".into(), "secret".into());
    assert!(bad_env.validate().is_err());

    // Out-of-range memory caps and zero process limit fail.
    let mut tiny_mem = base();
    tiny_mem.memory_limit_bytes = MIN_EXT_WORKER_MEMORY_BYTES - 1;
    assert!(tiny_mem.validate().is_err());

    let mut huge_mem = base();
    huge_mem.memory_limit_bytes = MAX_EXT_WORKER_MEMORY_BYTES + 1;
    assert!(huge_mem.validate().is_err());

    let mut zero_proc = base();
    zero_proc.active_process_limit = 0;
    assert!(zero_proc.validate().is_err());
}

#[test]
fn ext_worker_handle_list_validation_allows_only_three_valid_stdio_handles() {
    assert_eq!(
        validate_inheritable_handle_list(&[0x10, 0x20, 0x30]).unwrap(),
        vec![0x10, 0x20, 0x30]
    );
    // Duplicate handle (e.g. merged stdout/stderr) deduplicates cleanly.
    assert_eq!(
        validate_inheritable_handle_list(&[0x10, 0x20, 0x20]).unwrap(),
        vec![0x10, 0x20]
    );
    assert!(validate_inheritable_handle_list(&[]).is_err());
    assert!(validate_inheritable_handle_list(&[0, 0x20, 0x30]).is_err());
    assert!(validate_inheritable_handle_list(&[0x10, usize::MAX, 0x30]).is_err());
    // Refuses leaking a 4th handle (such as `instance.lock` or SQLite FD).
    assert!(validate_inheritable_handle_list(&[0x10, 0x20, 0x30, 0x40]).is_err());
}
