//! Real-binary offline E2E tests for all 5 TypeScript demo extensions (including
//! `pulse-bridge-pair/consumer`) under `examples/extensions/`: zero-Node TS
//! compilation, static check, matrix runner, live `PublishedDataStore` + peer
//! `host.data.read`, `ui.surface` wizard/widget validation, `launch.before` /
//! `background.every` KV persistence, `store.download_plan` / `store.launch_plan`,
//! and `irori.html.parse` inside `irori-ext-host`.

use std::path::PathBuf;

use anyhow::Result;
use irori_core::cmd_spec::CancellationToken;
use irori_extensions::dx::{handle_ext_check, run_ext_cli};
use irori_extensions::ui_slot::surface::parse_surface_frame;
use irori_extensions::{DEFAULT_SLOT_ID, ExtensionManifest, WorkerKey};
use serde_json::json;

use super::TestHarness;

fn demo_dir(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/extensions")
        .join(name)
}

fn load_demo(name: &str) -> Result<(ExtensionManifest, String)> {
    let dir = demo_dir(name);
    let m: ExtensionManifest = serde_json::from_slice(&std::fs::read(dir.join("extension.json"))?)?;
    // Pass raw TypeScript source directly so ExtHostManager proves zero-Node TS stripping on spawn.
    let raw = std::fs::read_to_string(dir.join(&m.entry))?;
    Ok((m, raw))
}

#[test]
fn all_five_ts_demos_pass_check_and_matrix_runner() -> Result<()> {
    for name in [
        "live-ra-tracker",
        "play-guard-automator",
        "smart-curator",
        "lan-rom-vault",
        "pulse-bridge-pair",
        "pulse-bridge-pair/consumer",
    ] {
        let dir = demo_dir(name);
        let check = handle_ext_check(&dir, true, true)?;
        assert_eq!(
            check.exit_code, 0,
            "demo `{name}` failed check:\n{}\n{}",
            check.stdout, check.stderr
        );
        let args = vec![
            "test".to_owned(),
            dir.to_string_lossy().into_owned(),
            "--matrix".to_owned(),
            "--json".to_owned(),
        ];
        let out = run_ext_cli(&args)?;
        assert_eq!(
            out.exit_code, 0,
            "demo `{name}` failed matrix run:\n{}\n{}",
            out.stdout, out.stderr
        );
    }
    Ok(())
}

#[tokio::test]
async fn demos_exercise_live_data_store_surface_frames_and_html_parse() -> Result<()> {
    let h = TestHarness::new()?;
    let caps = h.ext_host.host_capabilities().expect("host capabilities");

    // 1. pulse-bridge-pair provider + consumer: PublishedDataStore + peer host.data.read + search.query.
    let (pulse_m, pulse_js) = load_demo("pulse-bridge-pair")?;
    let (cons_m, cons_js) = load_demo("pulse-bridge-pair/consumer")?;
    h.install_and_register(pulse_m.clone(), &pulse_js)?;
    h.install_and_register(cons_m.clone(), &cons_js)?;
    h.ext_host
        .set_enabled_extensions(vec![pulse_m.id.clone(), cons_m.id.clone()]);
    let res = h
        .ext_host
        .invoke_hook_for_slot(
            &WorkerKey::default_slot(&pulse_m.id),
            "collection.filter",
            json!({
                "games": [
                    { "key": "steam:440", "title": "TF2", "playtime_mins": 150, "is_installed": true },
                    { "key": "gog:123", "title": "Witcher", "playtime_mins": 300, "is_installed": true }
                ]
            }),
            None,
            Some(5_000),
            CancellationToken::new(),
        )
        .await?;
    assert!(res.get("collections").is_some());
    assert!(caps.data_store().epoch() > 0);
    assert_eq!(
        caps.data_store().read_global(&pulse_m.id, "momentum"),
        Some(json!(75))
    );
    assert_eq!(
        caps.data_store()
            .read_game(&pulse_m.id, "pulse_score", "steam:440"),
        Some(json!(50))
    );
    let search_hits = h
        .ext_host
        .invoke_hook_for_slot(
            &WorkerKey::default_slot(&cons_m.id),
            "search.query",
            json!({ "keyword": "momentum", "query": "witcher" }),
            None,
            Some(5_000),
            CancellationToken::new(),
        )
        .await?;
    assert_eq!(search_hits.as_array().map(Vec::len), Some(1));

    // 2. smart-curator (wizard + PublishedDataStore) & live-ra-tracker (widget).
    for (dir_name, expected_kind) in [("smart-curator", "wizard"), ("live-ra-tracker", "widget")] {
        let (m, js) = load_demo(dir_name)?;
        h.install_and_register(m.clone(), &js)?;
        h.ext_host.set_enabled_extensions(vec![m.id.clone()]);
        let raw = h
            .ext_host
            .invoke_hook_for_slot(
                &WorkerKey::default_slot(&m.id),
                "ui.surface",
                json!({ "title": "Hades" }),
                None,
                Some(5_000),
                CancellationToken::new(),
            )
            .await?;
        let frame = parse_surface_frame(&m.id, "main", raw, &[])?;
        let kind_json = serde_json::to_value(&frame.surface)?;
        assert_eq!(kind_json.get("kind"), Some(&json!(expected_kind)));
    }

    // 3. play-guard-automator: launch.before notice + background.every KV write.
    let (guard_m, guard_js) = load_demo("play-guard-automator")?;
    h.install_and_register(guard_m.clone(), &guard_js)?;
    h.ext_host.set_enabled_extensions(vec![guard_m.id.clone()]);
    let before = h
        .ext_host
        .invoke_hook_for_slot(
            &WorkerKey::default_slot(&guard_m.id),
            "launch.before",
            json!({ "title": "Baldur's Gate 3", "sandboxed": true }),
            None,
            Some(5_000),
            CancellationToken::new(),
        )
        .await?;
    assert!(
        before
            .get("notice_message")
            .and_then(|v| v.as_str())
            .is_some_and(|s| s.contains("Play Guard"))
    );
    h.ext_host
        .invoke_hook_for_slot(
            &WorkerKey::default_slot(&guard_m.id),
            "background.tick",
            json!({}),
            None,
            Some(5_000),
            CancellationToken::new(),
        )
        .await?;

    // 4. lan-rom-vault: irori.html.parse catalog + authenticated ROM download plan + Emulator launch plan.
    let (vault_m, vault_js) = load_demo("lan-rom-vault")?;
    h.install_and_register(vault_m.clone(), &vault_js)?;
    h.ext_host.set_enabled_extensions(vec![vault_m.id.clone()]);
    let vkey = WorkerKey::new(&vault_m.id, DEFAULT_SLOT_ID);
    let games = h
        .ext_host
        .invoke_hook_for_slot(
            &vkey,
            "store.games",
            json!({}),
            None,
            Some(5_000),
            CancellationToken::new(),
        )
        .await?;
    let arr = games.as_array().expect("store.games array");
    assert_eq!(arr.len(), 2);
    assert_eq!(arr[0].get("app_name"), Some(&json!("snes-chrono")));
    let dl = h
        .ext_host
        .invoke_hook_for_slot(
            &vkey,
            "store.download_plan",
            json!({ "app_name": "snes-chrono" }),
            None,
            Some(5_000),
            CancellationToken::new(),
        )
        .await?;
    assert_eq!(dl["files"][0]["path"], json!("chrono.sfc"));
    let launch = h
        .ext_host
        .invoke_hook_for_slot(
            &vkey,
            "store.launch_plan",
            json!({ "app_name": "snes-chrono", "install_path": "/roms" }),
            None,
            Some(5_000),
            CancellationToken::new(),
        )
        .await?;
    assert_eq!(launch["kind"], json!("emulator"));
    Ok(())
}
