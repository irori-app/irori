use std::sync::Arc;

use irori_core::{EventBus, Store as _};
use irori_settings_schema::{AppSettings, OpContext};

use super::external_inputs::write_sh_manifest;
use super::test_launch_request;
use crate::{ByodState, FileMode, Layout, LinkKind, RecompFilesMissing, RecompStore};

#[tokio::test]
async fn repairs_already_imported_legacy_171_records_on_init_and_refresh_and_preserves_user_byod() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("irori-test").join("repair-legacy");
    let rl_data = root.join("rl-data");
    let dir_ok = root.join("games/sh-ok");
    let dir_missing = root.join("games/sh-missing");
    let dir_user = root.join("games/sh-user");
    let roms = root.join("roms");
    for d in [&rl_data, &dir_ok, &dir_missing, &dir_user, &roms] {
        std::fs::create_dir_all(d).unwrap();
    }
    for d in [&dir_ok, &dir_missing, &dir_user] {
        std::fs::write(d.join("SilentHillPC"), b"\x7fELFsh").unwrap();
        write_sh_manifest(d);
    }

    let cue = roms.join("Silent Hill (USA).cue");
    let bin = roms.join("Silent Hill (USA).bin");
    std::fs::write(&bin, b"DISC").unwrap();
    std::fs::write(&cue, "FILE \"Silent Hill (USA).bin\" BINARY\n").unwrap();

    let user_bin = roms.join("My Custom Silent Hill.bin");
    std::fs::write(&user_bin, b"USER_DISC").unwrap();

    std::fs::write(
        rl_data.join("library.json"),
        serde_json::json!({
            "installed": {
                "sh-ok": {
                    "name": "Silent Hill OK",
                    "path": dir_ok,
                    "exe": "SilentHillPC",
                    "setup_inputs": { "game": cue },
                    "args": "--fps 60"
                },
                "sh-missing": {
                    "name": "Silent Hill Missing",
                    "path": dir_missing,
                    "exe": "SilentHillPC",
                    "setup_inputs": { "game": roms.join("deleted.cue") }
                },
                "sh-user": {
                    "name": "Silent Hill User",
                    "path": dir_user,
                    "exe": "SilentHillPC",
                    "setup_inputs": { "game": cue }
                }
            }
        })
        .to_string(),
    )
    .unwrap();

    let layout = Layout {
        config: root.join("config"),
        cache: root.join("cache"),
        data: root.join("data"),
        ..Layout::default()
    };
    std::fs::create_dir_all(&layout.config).unwrap();

    // Seed an exact 1.7.1-era `installed.json` (no `input_paths`, no `launch_options_imported`,
    // `boot: null`, `byod: not_needed` for the two broken imports, and one user-linked entry).
    std::fs::write(
        layout.installed_file(),
        serde_json::json!({
            "sh-ok": {
                "installed": true,
                "title": "Silent Hill OK",
                "version": "v1.0",
                "tag": "v1.0",
                "asset_name": "",
                "brought": {
                    "launcher": "recomplauncher",
                    "data_dir": rl_data,
                    "external_id": "sh-ok"
                },
                "platform": "Linux",
                "install_path": dir_ok,
                "executable": "SilentHillPC",
                "size": 100,
                "boot": null,
                "byod": { "state": "not_needed" },
                "first_run_shown": true,
                "pinned_version": false
            },
            "sh-missing": {
                "installed": true,
                "title": "Silent Hill Missing",
                "version": "v1.0",
                "tag": "v1.0",
                "asset_name": "",
                "brought": {
                    "launcher": "recomplauncher",
                    "data_dir": rl_data,
                    "external_id": "sh-missing"
                },
                "platform": "Linux",
                "install_path": dir_missing,
                "executable": "SilentHillPC",
                "size": 100,
                "boot": null,
                "byod": { "state": "not_needed" },
                "first_run_shown": true,
                "pinned_version": false
            },
            "sh-user": {
                "installed": true,
                "title": "Silent Hill User",
                "version": "v1.0",
                "tag": "v1.0",
                "asset_name": "",
                "brought": {
                    "launcher": "recomplauncher",
                    "data_dir": rl_data,
                    "external_id": "sh-user"
                },
                "platform": "Linux",
                "install_path": dir_user,
                "executable": "SilentHillPC",
                "size": 100,
                "boot": null,
                "byod": {
                    "state": "linked",
                    "source": user_bin,
                    "link_kind": "flag_or_env"
                },
                "first_run_shown": true,
                "pinned_version": false
            }
        })
        .to_string(),
    )
    .unwrap();

    let store = RecompStore::with_layout(
        EventBus::new(),
        Arc::new(|| Arc::new(AppSettings::default())),
        layout.clone(),
    );
    let rx = store.subscribe_pending_launch_options();
    store.init().await.unwrap();

    // Watch receiver was notified and pending launch options contain `sh-ok`.
    assert!(rx.has_changed().unwrap());
    let pending = store.drain_pending_launch_options();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].0, "sh-ok");
    assert_eq!(pending[0].1.args.as_deref(), Some("--fps 60"));

    // Entry 1 repaired & launches with resolved `.bin`.
    let rec_ok = store.record("sh-ok").unwrap();
    assert_eq!(rec_ok.file_mode(), FileMode::Flag);
    assert_eq!(
        rec_ok.byod,
        ByodState::Linked {
            source: cue.to_string_lossy().into_owned(),
            relative_target: None,
            link_kind: LinkKind::FlagOrEnv,
        }
    );
    let plan = store
        .launch("sh-ok", &test_launch_request(), OpContext::detached())
        .await
        .unwrap();
    let args: Vec<String> = plan
        .command
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(args, vec![format!("--game={}", bin.display())]);

    // Entry 2 transitions to Pending and blocks launch with RecompFilesMissing.
    assert_eq!(store.record("sh-missing").unwrap().byod, ByodState::Pending);
    let err = store
        .launch("sh-missing", &test_launch_request(), OpContext::detached())
        .await
        .unwrap_err();
    assert!(RecompFilesMissing::of(&err).is_some());

    // Entry 3 keeps user's linked file untouched.
    assert_eq!(
        store.record("sh-user").unwrap().byod,
        ByodState::Linked {
            source: user_bin.to_string_lossy().into_owned(),
            relative_target: None,
            link_kind: LinkKind::FlagOrEnv,
        }
    );

    // Marking imported prevents duplicate queueing on subsequent init/refresh.
    store
        .mark_launch_options_imported(&["sh-ok".into()])
        .await
        .unwrap();
    let store2 = RecompStore::with_layout(
        EventBus::new(),
        Arc::new(|| Arc::new(AppSettings::default())),
        layout,
    );
    store2.init().await.unwrap();
    assert!(store2.drain_pending_launch_options().is_empty());

    // Adding args later to `sh-missing` (still not imported) wakes the watch on `refresh()`.
    let rx2 = store2.subscribe_pending_launch_options();
    std::fs::write(
        rl_data.join("library.json"),
        serde_json::json!({
            "installed": {
                "sh-ok": {
                    "name": "Silent Hill OK",
                    "path": dir_ok,
                    "exe": "SilentHillPC",
                    "setup_inputs": { "game": cue },
                    "args": "--fps 60"
                },
                "sh-missing": {
                    "name": "Silent Hill Missing",
                    "path": dir_missing,
                    "exe": "SilentHillPC",
                    "setup_inputs": { "game": cue },
                    "args": "--windowed"
                }
            }
        })
        .to_string(),
    )
    .unwrap();
    store2.refresh(false).await.unwrap();
    assert!(rx2.has_changed().unwrap());
    let pending2 = store2.drain_pending_launch_options();
    assert_eq!(pending2.len(), 1);
    assert_eq!(pending2[0].0, "sh-missing");
    assert_eq!(pending2[0].1.args.as_deref(), Some("--windowed"));
    assert!(matches!(
        store2.record("sh-missing").unwrap().byod,
        ByodState::Linked { .. }
    ));
}
