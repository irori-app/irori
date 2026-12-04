use std::collections::BTreeMap;

use anyhow::bail;
use irori_core::Runner;
use irori_core::process::CommandSpec;
use parking_lot::Mutex;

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

    fn firewall_block(&self, rule: &str, program: &Path) -> Result<()> {
        if self.fail_firewall {
            bail!("firewall refused");
        }
        self.log
            .lock()
            .push(format!("firewall-block {rule} {}", program.display()));
        Ok(())
    }

    fn firewall_clear(&self, rule: &str) -> Result<()> {
        self.log.lock().push(format!("firewall-clear {rule}"));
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
    // Idempotent removal when missing.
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

    // Valid provision.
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

    // Extra arg (e.g. accidental password on CLI) is rejected.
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

    // Valid grant.
    let grant = parse_helper_args(
        &["grant".into(), game_dir.to_string_lossy().into_owned()],
        Some(&home),
        &protected,
    )
    .unwrap();
    assert!(matches!(grant, HelperAction::Grant { paths } if paths.len() == 1));

    // Unsafe grant paths rejected via fs_guard and traversal checks.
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

    // Valid firewall block & clear.
    let exe = game_dir.join("Hades.exe");
    let block = parse_helper_args(
        &[
            "firewall-block".into(),
            "IroriSandbox-gog-123".into(),
            exe.to_string_lossy().into_owned(),
        ],
        Some(&home),
        &protected,
    )
    .unwrap();
    assert_eq!(
        block,
        HelperAction::FirewallBlock {
            rule: "IroriSandbox-gog-123".into(),
            program: exe.clone(),
        }
    );
    assert!(
        parse_helper_args(
            &[
                "firewall-block".into(),
                "WindowsFirewallRule".into(),
                exe.to_string_lossy().into_owned(),
            ],
            Some(&home),
            &protected,
        )
        .is_err()
    );
    assert!(
        parse_helper_args(
            &["firewall-clear".into(), "IroriSandbox-gog-123".into()],
            Some(&home),
            &protected,
        )
        .is_ok()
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
fn lifecycle_status_provision_prepare_cleanup_and_teardown() {
    let tmp = tempfile::tempdir().unwrap();
    let creds = tmp.path().join("config").join("windows-sandbox.json");
    let journal = tmp.path().join("state").join("sandbox-firewall.json");
    let home = tmp.path().join("home");
    let protected = vec![tmp.path().join("config"), tmp.path().join("data")];
    let game_dir = tmp.path().join("games").join("Hades");
    let sandbox_home = tmp.path().join("sandbox").join("gog").join("hades");
    let exe = game_dir.join("Hades.exe");
    std::fs::create_dir_all(&game_dir).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    let id = GameId::new(Runner::Gog, "hades");

    let fake = Arc::new(FakeSystem::default());
    let sys: Arc<dyn SandboxSystem> = fake.clone();

    // Initially not provisioned.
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
        &exe,
        Some(&home),
        &protected,
    )
    .err()
    .unwrap();
    assert_eq!(
        SandboxUnavailable::of(&err).unwrap().problem,
        SandboxProblem::NotProvisioned
    );

    // Provision makes it Ready and saves encrypted credentials.
    provision_account(&*sys, &creds).unwrap();
    assert_eq!(query_status(&*sys, &creds), SandboxStatus::Ready);

    // Missing credentials reports CredentialsMissing.
    remove_credentials_at(&creds).unwrap();
    assert_eq!(
        query_status(&*sys, &creds),
        SandboxStatus::CredentialsMissing
    );
    let err = prepare_launch(
        &sys,
        &creds,
        &journal,
        &id,
        Some(&game_dir),
        sandbox_home.clone(),
        SandboxSettings {
            no_network: false,
            no_home: true,
        },
        &exe,
        Some(&home),
        &protected,
    )
    .err()
    .unwrap();
    assert_eq!(
        SandboxUnavailable::of(&err).unwrap().problem,
        SandboxProblem::CredentialsMissing
    );

    // Re-provision restores Ready.
    provision_account(&*sys, &creds).unwrap();
    assert_eq!(query_status(&*sys, &creds), SandboxStatus::Ready);

    // Prepare with no_network=true grants ACLs and installs a firewall rule.
    let prepared = prepare_launch(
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
        &exe,
        Some(&home),
        &protected,
    )
    .unwrap();
    assert!(sandbox_home.join("AppData").join("Roaming").is_dir());
    assert!(sandbox_home.join("Temp").is_dir());
    let j: FirewallJournal = json_store::read_or_default(&journal);
    assert_eq!(j.rules.len(), 1);
    let rule_name = j.rules[0].rule.clone();

    // Releasing guard clears firewall rule and journal.
    prepared.firewall.unwrap().end().unwrap();
    let j: FirewallJournal = json_store::read_or_default(&journal);
    assert!(j.rules.is_empty());
    assert!(
        fake.log
            .lock()
            .iter()
            .any(|l| l == &format!("firewall-clear {rule_name}"))
    );

    // Simulate crash with leftover journal entry, then recover on startup.
    update_firewall_journal(&journal, |j| {
        j.rules.push(FirewallEntry {
            rule: "IroriSandbox-gog-crashed".into(),
            game: id.key(),
            since: 1,
        });
    })
    .unwrap();
    assert!(recover_firewall_rules(&*sys, &journal).is_empty());
    assert!(
        json_store::read_or_default::<FirewallJournal>(&journal)
            .rules
            .is_empty()
    );

    // Teardown removes account and credentials.
    teardown_account(&*sys, &creds, &journal).unwrap();
    assert_eq!(query_status(&*sys, &creds), SandboxStatus::NotProvisioned);
    assert!(load_credentials_at(&creds).unwrap().is_none());
}

#[test]
fn failed_provision_never_writes_credentials_and_drop_clears_firewall() {
    let tmp = tempfile::tempdir().unwrap();
    let creds = tmp.path().join("config").join("windows-sandbox.json");
    let journal = tmp.path().join("state").join("sandbox-firewall.json");
    let home = tmp.path().join("home");
    let protected = vec![tmp.path().join("config"), tmp.path().join("data")];
    let game_dir = tmp.path().join("games").join("Celeste");
    let sandbox_home = tmp.path().join("sandbox").join("itch").join("celeste");
    let exe = game_dir.join("Celeste.exe");
    std::fs::create_dir_all(&game_dir).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    let id = GameId::new(Runner::Itch, "celeste");

    let declined = FakeSystem {
        fail_provision: true,
        ..FakeSystem::default()
    };
    assert!(provision_account(&declined, &creds).is_err());
    assert!(load_credentials_at(&creds).unwrap().is_none());

    let fake = Arc::new(FakeSystem::default());
    let sys: Arc<dyn SandboxSystem> = fake.clone();
    provision_account(&*sys, &creds).unwrap();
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
        &exe,
        Some(&home),
        &protected,
    )
    .unwrap();
    let rule = firewall_rule_name(&id);
    // Dropping the firewall guard triggers background cleanup.
    drop(prepared.firewall);
    for _ in 0..200 {
        if fake
            .log
            .lock()
            .iter()
            .any(|l| l == &format!("firewall-clear {rule}"))
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(
        fake.log
            .lock()
            .iter()
            .any(|l| l == &format!("firewall-clear {rule}"))
    );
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
