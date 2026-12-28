//! Offline regression tests for Issue #907 Bug #8: Windows default sandbox
//! `{no_network: true, no_home: true}` with per-game `no_home: false` override
//! must run as the normal Windows user with per-executable WFP blocking
//! (`FWPM_CONDITION_ALE_APP_ID`) instead of `irori-sandbox` + `sandbox_home`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Result, bail};
use irori_core::{GameId, Runner, cmd_spec::CommandSpec};
use irori_core_io::json_store;
use irori_settings_schema::{FirewallMode, SandboxSettings};
use parking_lot::Mutex;

use super::windows_firewall::{
    IRORI_WFP_APP_SUBLAYER_KEY_U128, IRORI_WFP_FILTER_CONNECT_V4_U128,
    IRORI_WFP_FILTER_CONNECT_V6_U128, IRORI_WFP_FILTER_RECV_ACCEPT_V4_U128,
    IRORI_WFP_FILTER_RECV_ACCEPT_V6_U128, IRORI_WFP_PROVIDER_KEY_U128, IRORI_WFP_SUBLAYER_KEY_U128,
    WFP_ACTION_BLOCK_CODE, WFP_FILTER_FLAG_PERSISTENT, WfpAleLayer, app_wfp_filter_key,
    build_app_wfp_filter_specs, cleanup_for_removed_games, cleanup_for_removed_games_split,
    cleanup_on_mode_or_global_change_split, normalize_app_exe_key,
};
use super::*;

#[derive(Default)]
struct RecordingSystem {
    exists: Mutex<bool>,
    fail_app_firewall: bool,
    log: Arc<Mutex<Vec<String>>>,
}

impl SandboxSystem for RecordingSystem {
    fn account_exists(&self) -> Result<bool> {
        Ok(*self.exists.lock())
    }

    fn provision(&self, _password: &str) -> Result<()> {
        *self.exists.lock() = true;
        self.log.lock().push("provision".into());
        Ok(())
    }

    fn grant(&self, paths: &[PathBuf]) -> Result<()> {
        for p in paths {
            self.log.lock().push(format!("grant {}", p.display()));
        }
        Ok(())
    }

    fn firewall_block(&self, persistent: bool, _legacy_rules: &[String]) -> Result<()> {
        let mode = if persistent {
            "persistent"
        } else {
            "temporary"
        };
        self.log.lock().push(format!("firewall-block {mode}"));
        Ok(())
    }

    fn firewall_clear(&self, _legacy_rules: &[String]) -> Result<()> {
        self.log.lock().push("firewall-clear".into());
        Ok(())
    }

    fn firewall_app_block(&self, exe: &Path, persistent: bool) -> Result<()> {
        if self.fail_app_firewall {
            bail!("WFP app block refused");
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
        self.log
            .lock()
            .push(format!("firewall-app-clear {}", list.join(",")));
        Ok(())
    }

    fn teardown(&self, _rules: &[String]) -> Result<()> {
        *self.exists.lock() = false;
        self.log.lock().push("teardown".into());
        Ok(())
    }
}

#[test]
fn windows_sandbox_mode_routes_all_four_flag_combinations() {
    assert_eq!(
        WindowsSandboxMode::from_settings(SandboxSettings {
            no_network: false,
            no_home: false,
        }),
        WindowsSandboxMode::Disabled
    );
    assert!(!WindowsSandboxMode::Disabled.uses_sandbox_account());

    assert_eq!(
        WindowsSandboxMode::from_settings(SandboxSettings {
            no_network: true,
            no_home: false,
        }),
        WindowsSandboxMode::NormalUserAppFirewall
    );
    assert!(!WindowsSandboxMode::NormalUserAppFirewall.uses_sandbox_account());

    assert_eq!(
        WindowsSandboxMode::from_settings(SandboxSettings {
            no_network: false,
            no_home: true,
        }),
        WindowsSandboxMode::RestrictedAccount {
            block_network: false,
        }
    );
    assert!(
        WindowsSandboxMode::RestrictedAccount {
            block_network: false
        }
        .uses_sandbox_account()
    );

    assert_eq!(
        WindowsSandboxMode::from_settings(SandboxSettings {
            no_network: true,
            no_home: true,
        }),
        WindowsSandboxMode::RestrictedAccount {
            block_network: true,
        }
    );
    assert!(
        WindowsSandboxMode::RestrictedAccount {
            block_network: true
        }
        .uses_sandbox_account()
    );
}

#[test]
fn env_construction_never_injects_sandbox_home_when_no_home_is_false() {
    let sandbox_home = Path::new(r"C:\Users\alice\AppData\Local\irori\sandbox\gog\hades");
    let net_only = SandboxSettings {
        no_network: true,
        no_home: false,
    };
    assert_eq!(sandbox_home_for_env(net_only, sandbox_home), None);

    let full = SandboxSettings {
        no_network: true,
        no_home: true,
    };
    assert_eq!(sandbox_home_for_env(full, sandbox_home), Some(sandbox_home));

    let host = [
        ("SYSTEMROOT", r"C:\Windows"),
        ("COMPUTERNAME", "GAMING-PC"),
        ("USERNAME", "alice"),
    ]
    .map(|(k, v)| (k.to_string(), v.to_string()));
    let env = sandbox_env(
        host,
        &BTreeMap::new(),
        &[],
        sandbox_home_for_env(net_only, sandbox_home),
    );
    for forbidden in [
        "USERPROFILE",
        "HOME",
        "APPDATA",
        "LOCALAPPDATA",
        "TEMP",
        "TMP",
        "HOMEDRIVE",
        "HOMEPATH",
        "USERNAME",
    ] {
        assert!(
            !env.contains_key(forbidden),
            "{forbidden} must not be redirected to sandbox_home when no_home == false"
        );
    }
}

#[test]
fn prepare_launch_rejects_no_home_false_without_touching_account_or_disk() {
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

    let fake = Arc::new(RecordingSystem::default());
    let sys: Arc<dyn SandboxSystem> = fake.clone();
    provision_account(&*sys, &creds).unwrap();
    fake.log.lock().clear();

    let err = prepare_launch(
        &sys,
        &creds,
        &journal,
        &id,
        Some(&game_dir),
        sandbox_home.clone(),
        SandboxSettings {
            no_network: true,
            no_home: false,
        },
        FirewallMode::Persistent,
        None,
        Some(&home),
        &protected,
    )
    .err()
    .expect("prepare_launch must refuse no_home == false");
    assert!(
        err.to_string().contains("noHome"),
        "error should explain noHome guard: {err:#}"
    );
    assert!(
        !sandbox_home.exists(),
        "sandbox_home must not be created when no_home == false"
    );
    assert!(
        fake.log.lock().is_empty(),
        "no ACL grants or SID firewall calls may happen when no_home == false: {:?}",
        fake.log.lock()
    );
}

#[test]
fn app_wfp_filter_specs_are_deterministic_normalized_and_disjoint_from_sid_keys() {
    let exe_a = Path::new(r"C:\Games\Hades\Hades.exe");
    let exe_a_mixed = Path::new(r"\\?\c:/games/hades/HADES.EXE");
    let exe_b = Path::new(r"C:\Games\Celeste\Celeste.exe");

    assert_eq!(normalize_app_exe_key(exe_a), r"c:\games\hades\hades.exe");
    assert_eq!(
        normalize_app_exe_key(exe_a),
        normalize_app_exe_key(exe_a_mixed)
    );

    let specs_a = build_app_wfp_filter_specs(exe_a, true);
    let specs_a_mixed = build_app_wfp_filter_specs(exe_a_mixed, true);
    assert_eq!(specs_a, specs_a_mixed);

    let specs_b = build_app_wfp_filter_specs(exe_b, false);
    let reserved = [
        IRORI_WFP_PROVIDER_KEY_U128,
        IRORI_WFP_SUBLAYER_KEY_U128,
        IRORI_WFP_APP_SUBLAYER_KEY_U128,
        IRORI_WFP_FILTER_CONNECT_V4_U128,
        IRORI_WFP_FILTER_CONNECT_V6_U128,
        IRORI_WFP_FILTER_RECV_ACCEPT_V4_U128,
        IRORI_WFP_FILTER_RECV_ACCEPT_V6_U128,
    ];
    let mut all_keys = std::collections::BTreeSet::from(reserved);
    for (spec_a, spec_b) in specs_a.iter().zip(specs_b.iter()) {
        assert_ne!(spec_a.filter_key, 0);
        assert_ne!(spec_b.filter_key, 0);
        assert!(all_keys.insert(spec_a.filter_key));
        assert!(all_keys.insert(spec_b.filter_key));
        assert_eq!(spec_a.flags, WFP_FILTER_FLAG_PERSISTENT);
        assert_eq!(spec_b.flags, 0);
        assert_eq!(spec_a.action_type, WFP_ACTION_BLOCK_CODE);
        assert_eq!(spec_b.action_type, WFP_ACTION_BLOCK_CODE);
        assert_eq!(spec_a.weight, 15);
    }
    assert_eq!(
        specs_a.map(|s| s.layer),
        [
            WfpAleLayer::AuthConnectV4,
            WfpAleLayer::AuthConnectV6,
            WfpAleLayer::AuthRecvAcceptV4,
            WfpAleLayer::AuthRecvAcceptV6,
        ]
    );
    assert_eq!(
        app_wfp_filter_key(exe_a, WfpAleLayer::AuthConnectV4),
        specs_a[0].filter_key
    );
}

#[test]
fn app_firewall_helper_args_and_exe_resolution_validate_strictly() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let protected = vec![tmp.path().join("config"), tmp.path().join("data")];
    let game_dir = tmp.path().join("games").join("Hades");
    std::fs::create_dir_all(&game_dir).unwrap();
    let exe = game_dir.join("Hades.exe");
    std::fs::write(&exe, b"MZ").unwrap();

    // Relative program resolves against absolute cwd without a `\\?\` verbatim prefix.
    let spec = CommandSpec::new("Hades.exe").cwd(&game_dir);
    let resolved = resolve_app_firewall_exe(&spec).unwrap();
    let expected = PathBuf::from(crate::config::strip_verbatim_prefix(
        &std::fs::canonicalize(&exe).unwrap(),
    ));
    assert_eq!(resolved, expected);

    // Relative program without cwd fails.
    assert!(resolve_app_firewall_exe(&CommandSpec::new("Hades.exe")).is_err());

    let exe_str = exe.to_string_lossy().into_owned();
    let block = parse_helper_args(
        &[
            "firewall-app-block".into(),
            "persistent".into(),
            exe_str.clone(),
        ],
        Some(&home),
        &protected,
    )
    .unwrap();
    assert_eq!(
        block,
        HelperAction::FirewallAppBlock {
            persistent: true,
            exe: exe.clone(),
        }
    );

    let block_temp = parse_helper_args(
        &[
            "firewall-app-block".into(),
            "temporary".into(),
            exe_str.clone(),
        ],
        Some(&home),
        &protected,
    )
    .unwrap();
    assert_eq!(
        block_temp,
        HelperAction::FirewallAppBlock {
            persistent: false,
            exe: exe.clone(),
        }
    );

    // Invalid modes, counts, relative paths, traversal, and quotes must be rejected.
    for bad in [
        vec!["firewall-app-block".into()],
        vec!["firewall-app-block".into(), "persistent".into()],
        vec![
            "firewall-app-block".into(),
            "invalid".into(),
            exe_str.clone(),
        ],
        vec![
            "firewall-app-block".into(),
            "persistent".into(),
            "relative.exe".into(),
        ],
        vec![
            "firewall-app-block".into(),
            "persistent".into(),
            format!("{}/../escape.exe", game_dir.display()),
        ],
        vec![
            "firewall-app-block".into(),
            "persistent".into(),
            format!("{}\"calc.exe", game_dir.display()),
        ],
    ] {
        assert!(
            parse_helper_args(&bad, Some(&home), &protected).is_err(),
            "expected failure for {bad:?}"
        );
    }

    assert_eq!(
        parse_helper_args(&["firewall-app-clear".into()], Some(&home), &protected).unwrap(),
        HelperAction::FirewallAppClear { exes: Vec::new() }
    );
    assert_eq!(
        parse_helper_args(
            &["firewall-app-clear".into(), exe_str.clone()],
            Some(&home),
            &protected,
        )
        .unwrap(),
        HelperAction::FirewallAppClear {
            exes: vec![exe.clone()]
        }
    );
    assert!(
        parse_helper_args(
            &["firewall-app-clear".into(), "relative.exe".into()],
            Some(&home),
            &protected,
        )
        .is_err()
    );
}

#[test]
fn app_firewall_lifecycle_persistent_temporary_recovery_and_cleanup() {
    let tmp = tempfile::tempdir().unwrap();
    let journal = tmp.path().join("state").join("sandbox-firewall.json");
    let exe1 = tmp.path().join("games").join("Hades").join("Hades.exe");
    let exe1_alt = tmp.path().join("games").join("Hades").join("Hades64.exe");
    let exe2 = tmp.path().join("games").join("Celeste").join("Celeste.exe");
    let id1 = GameId::new(Runner::Gog, "hades");
    let id2 = GameId::new(Runner::Itch, "celeste");

    // Works even when `irori-sandbox` account is NOT provisioned at all!
    let fake = Arc::new(RecordingSystem::default());
    let sys: Arc<dyn SandboxSystem> = fake.clone();
    assert!(!sys.account_exists().unwrap());

    // 1. First Persistent launch installs per-app WFP once; exit keeps it (0 UAC).
    let p1 =
        prepare_app_firewall_launch(&sys, &journal, &id1, &exe1, FirewallMode::Persistent).unwrap();
    assert!(p1.note.contains("normal user"));
    assert_eq!(
        *fake.log.lock(),
        vec![format!("firewall-app-block persistent {}", exe1.display())]
    );
    fake.log.lock().clear();
    p1.firewall.end().unwrap();
    assert!(
        fake.log.lock().is_empty(),
        "persistent app firewall exit must require zero UAC"
    );

    // 2. Repeat Persistent launch for the same exe requires zero UAC.
    let p1_repeat =
        prepare_app_firewall_launch(&sys, &journal, &id1, &exe1, FirewallMode::Persistent).unwrap();
    assert!(
        fake.log.lock().is_empty(),
        "repeat persistent app launch must be idempotent with zero UAC"
    );
    p1_repeat.firewall.end().unwrap();

    // 3. Changing targetExe installs new exe filter and clears replaced old exe filter.
    let p1_new =
        prepare_app_firewall_launch(&sys, &journal, &id1, &exe1_alt, FirewallMode::Persistent)
            .unwrap();
    assert_eq!(
        *fake.log.lock(),
        vec![
            format!("firewall-app-block persistent {}", exe1_alt.display()),
            format!("firewall-app-clear {}", exe1.display()),
        ]
    );
    p1_new.firewall.end().unwrap();

    // 4. Temporary mode installs temporary rule and clears it on exit.
    fake.log.lock().clear();
    let p2_temp =
        prepare_app_firewall_launch(&sys, &journal, &id2, &exe2, FirewallMode::Temporary).unwrap();
    assert_eq!(
        *fake.log.lock(),
        vec![format!("firewall-app-block temporary {}", exe2.display())]
    );
    fake.log.lock().clear();
    p2_temp.firewall.end().unwrap();
    assert_eq!(
        *fake.log.lock(),
        vec![format!("firewall-app-clear {}", exe2.display())]
    );
    let after_temp: FirewallJournal = json_store::read_or_default(&journal);
    assert!(!after_temp.app_blocks.contains_key(&id2.key()));
    assert!(after_temp.app_blocks.contains_key(&id1.key()));

    // 5. Startup crash recovery clears orphaned temporary app rules while keeping persistent ones.
    update_firewall_journal(&journal, |j| {
        j.mode = FirewallMode::Persistent;
        j.app_blocks.insert(
            id2.key(),
            AppFirewallRecord {
                exe: exe2.to_string_lossy().into_owned(),
                persistent: false,
            },
        );
    })
    .unwrap();
    fake.log.lock().clear();
    recover_firewall_rules(&*sys, &journal).unwrap();
    assert_eq!(
        *fake.log.lock(),
        vec![format!("firewall-app-clear {}", exe2.display())]
    );
    let after_recover: FirewallJournal = json_store::read_or_default(&journal);
    assert!(!after_recover.app_blocks.contains_key(&id2.key()));
    assert!(after_recover.app_blocks.contains_key(&id1.key()));

    // 6. Launching id1 with network allowed clears its persistent app rule (and refuses if active).
    let conflict =
        clear_app_firewall_if_needed(&*sys, &journal, &id1, &exe1_alt, Some("Hades")).unwrap_err();
    assert!(conflict.to_string().contains("Hades"));

    fake.log.lock().clear();
    clear_app_firewall_if_needed(&*sys, &journal, &id1, &exe1_alt, None).unwrap();
    assert_eq!(
        *fake.log.lock(),
        vec![format!("firewall-app-clear {}", exe1_alt.display())]
    );
    assert!(
        json_store::read_or_default::<FirewallJournal>(&journal)
            .app_blocks
            .is_empty()
    );

    // 7. Re-add both games and verify cleanup_for_removed_games + split mode reconciliation.
    prepare_app_firewall_launch(&sys, &journal, &id1, &exe1, FirewallMode::Persistent)
        .unwrap()
        .firewall
        .end()
        .unwrap();
    prepare_app_firewall_launch(&sys, &journal, &id2, &exe2, FirewallMode::Persistent)
        .unwrap()
        .firewall
        .end()
        .unwrap();

    fake.log.lock().clear();
    cleanup_for_removed_games(&*sys, &journal, &[id1.key()], false).unwrap();
    assert_eq!(
        *fake.log.lock(),
        vec![format!("firewall-app-clear {}", exe1.display())]
    );
    assert!(
        !json_store::read_or_default::<FirewallJournal>(&journal)
            .app_blocks
            .contains_key(&id1.key())
    );
    assert!(
        json_store::read_or_default::<FirewallJournal>(&journal)
            .app_blocks
            .contains_key(&id2.key())
    );

    // Switching FirewallMode to Temporary clears remaining persistent app blocks.
    fake.log.lock().clear();
    cleanup_on_mode_or_global_change_split(
        &*sys,
        &journal,
        FirewallMode::Temporary,
        |_| true,
        |_| true,
        false,
        false,
    )
    .unwrap();
    assert_eq!(
        *fake.log.lock(),
        vec![format!("firewall-app-clear {}", exe2.display())]
    );
    assert!(
        json_store::read_or_default::<FirewallJournal>(&journal)
            .app_blocks
            .is_empty()
    );
}

#[test]
fn mode_switch_to_temporary_while_app_game_runs_clears_on_exit_and_recovery() {
    let tmp = tempfile::tempdir().unwrap();
    let journal = tmp.path().join("state").join("sandbox-firewall.json");
    let exe = tmp.path().join("games").join("Hades").join("Hades.exe");
    let id = GameId::new(Runner::Gog, "hades");
    let fake = Arc::new(RecordingSystem::default());
    let sys: Arc<dyn SandboxSystem> = fake.clone();

    // Start in Persistent mode -> record has `persistent: true`.
    let running =
        prepare_app_firewall_launch(&sys, &journal, &id, &exe, FirewallMode::Persistent).unwrap();

    // User switches FirewallMode to Temporary while the game is still running:
    // journal mode flips to Temporary while active_app defers clearing.
    fake.log.lock().clear();
    cleanup_on_mode_or_global_change_split(
        &*sys,
        &journal,
        FirewallMode::Temporary,
        |_| true,
        |_| true,
        false,
        true,
    )
    .unwrap();
    assert!(fake.log.lock().is_empty());
    let mid: FirewallJournal = json_store::read_or_default(&journal);
    assert_eq!(mid.mode, FirewallMode::Temporary);
    assert!(mid.app_blocks.get(&id.key()).is_some_and(|r| r.persistent));

    // (a) Exiting the game clears the per-app WFP filter even though rec.persistent was true.
    running.firewall.end().unwrap();
    assert_eq!(
        *fake.log.lock(),
        vec![format!("firewall-app-clear {}", exe.display())]
    );
    assert!(
        json_store::read_or_default::<FirewallJournal>(&journal)
            .app_blocks
            .is_empty()
    );

    // (b) If the app crashed instead of exiting cleanly, startup recovery also clears it.
    update_firewall_journal(&journal, |j| {
        j.mode = FirewallMode::Temporary;
        j.app_blocks.insert(
            id.key(),
            AppFirewallRecord {
                exe: exe.to_string_lossy().into_owned(),
                persistent: true,
            },
        );
    })
    .unwrap();
    fake.log.lock().clear();
    recover_firewall_rules(&*sys, &journal).unwrap();
    assert_eq!(
        *fake.log.lock(),
        vec![format!("firewall-app-clear {}", exe.display())]
    );
    assert!(
        json_store::read_or_default::<FirewallJournal>(&journal)
            .app_blocks
            .is_empty()
    );
}

#[test]
fn restricted_account_without_network_block_clears_lingering_app_firewall_first() {
    let mode = WindowsSandboxMode::from_settings(SandboxSettings {
        no_network: false,
        no_home: true,
    });
    assert!(mode.clears_app_firewall_on_launch());
    assert!(WindowsSandboxMode::Disabled.clears_app_firewall_on_launch());
    assert!(!WindowsSandboxMode::NormalUserAppFirewall.clears_app_firewall_on_launch());
    assert!(
        !WindowsSandboxMode::RestrictedAccount {
            block_network: true
        }
        .clears_app_firewall_on_launch()
    );

    let tmp = tempfile::tempdir().unwrap();
    let journal = tmp.path().join("state").join("sandbox-firewall.json");
    let exe = tmp.path().join("games").join("Hades").join("Hades.exe");
    let id = GameId::new(Runner::Gog, "hades");
    let fake = Arc::new(RecordingSystem::default());
    let sys: Arc<dyn SandboxSystem> = fake.clone();

    prepare_app_firewall_launch(&sys, &journal, &id, &exe, FirewallMode::Persistent)
        .unwrap()
        .firewall
        .end()
        .unwrap();
    fake.log.lock().clear();

    // Launching under `{no_network: false, no_home: true}` clears the lingering
    // per-executable WFP rule so `irori-sandbox` is not silently blocked.
    clear_app_firewall_if_needed(&*sys, &journal, &id, &exe, None).unwrap();
    assert_eq!(
        *fake.log.lock(),
        vec![format!("firewall-app-clear {}", exe.display())]
    );
    assert!(
        json_store::read_or_default::<FirewallJournal>(&journal)
            .app_blocks
            .is_empty()
    );
}

#[test]
fn split_removed_game_cleanup_decouples_sid_and_app_active_scopes_without_orphaning() {
    let tmp = tempfile::tempdir().unwrap();
    let journal = tmp.path().join("state").join("sandbox-firewall.json");
    let exe = tmp.path().join("games").join("Hades").join("Hades.exe");
    let sid_game = GameId::new(Runner::Itch, "celeste");
    let app_game = GameId::new(Runner::Gog, "hades");
    let fake = Arc::new(RecordingSystem::default());
    let sys: Arc<dyn SandboxSystem> = fake.clone();

    update_firewall_journal(&journal, |j| {
        j.mode = FirewallMode::Persistent;
        j.sid_blocked = true;
        j.blocked_games.insert(sid_game.key());
        j.app_blocks.insert(
            app_game.key(),
            AppFirewallRecord {
                exe: exe.to_string_lossy().into_owned(),
                persistent: true,
            },
        );
    })
    .unwrap();

    // 1. Active SID game must NOT block clearing an unrelated disabled app-firewalled game.
    cleanup_for_removed_games_split(&*sys, &journal, &[app_game.key()], true, false).unwrap();
    assert_eq!(
        *fake.log.lock(),
        vec![format!("firewall-app-clear {}", exe.display())]
    );
    let after_app: FirewallJournal = json_store::read_or_default(&journal);
    assert!(after_app.sid_blocked);
    assert!(after_app.blocked_games.contains(&sid_game.key()));
    assert!(after_app.app_blocks.is_empty());

    // 2. Removing the last SID game while a SID game is active must NOT orphan
    // `sid_blocked = true` with an empty `blocked_games` set.
    fake.log.lock().clear();
    cleanup_for_removed_games_split(&*sys, &journal, &[sid_game.key()], true, false).unwrap();
    assert!(fake.log.lock().is_empty());
    let deferred: FirewallJournal = json_store::read_or_default(&journal);
    assert!(deferred.sid_blocked);
    assert!(
        deferred.blocked_games.contains(&sid_game.key()),
        "blocked_games must not be emptied while sid_blocked cleanup is deferred"
    );

    // 3. Active app game must NOT prevent clearing an idle SID game's filter.
    update_firewall_journal(&journal, |j| {
        j.app_blocks.insert(
            app_game.key(),
            AppFirewallRecord {
                exe: exe.to_string_lossy().into_owned(),
                persistent: true,
            },
        );
    })
    .unwrap();
    fake.log.lock().clear();
    cleanup_for_removed_games_split(&*sys, &journal, &[sid_game.key()], false, true).unwrap();
    assert_eq!(*fake.log.lock(), vec!["firewall-clear".to_string()]);
    let after_sid: FirewallJournal = json_store::read_or_default(&journal);
    assert!(!after_sid.sid_blocked);
    assert!(after_sid.blocked_games.is_empty());
    assert!(after_sid.app_blocks.contains_key(&app_game.key()));
}
