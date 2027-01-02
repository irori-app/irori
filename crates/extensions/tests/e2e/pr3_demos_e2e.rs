//! Real-binary offline E2E tests for all 5 TypeScript demo extensions under
//! `examples/extensions/`: zero-Node TS compilation, static check, matrix run,
//! live `PublishedDataStore` publishing, `ui.surface` frame validation, and
//! `irori.html.parse` catalog scraping inside `irori-ext-host`.

use std::path::PathBuf;

use anyhow::Result;
use irori_core::cmd_spec::CancellationToken;
use irori_extensions::dx::{compile_extension_source, handle_ext_check, run_ext_cli};
use irori_extensions::ui_slot::surface::parse_surface_frame;
use irori_extensions::{DEFAULT_SLOT_ID, ExtensionManifest, WorkerKey};
use serde_json::json;

use super::TestHarness;

fn demo_dir(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/extensions")
        .join(name)
}

#[test]
fn all_five_ts_demos_pass_check_and_matrix_runner() -> Result<()> {
    for name in [
        "live-ra-tracker",
        "play-guard-automator",
        "smart-curator",
        "lan-rom-vault",
        "pulse-bridge-pair",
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

    // 1. pulse-bridge-pair publishes live global + game data into PublishedDataStore.
    let pulse_dir = demo_dir("pulse-bridge-pair");
    let pulse_m: ExtensionManifest =
        serde_json::from_slice(&std::fs::read(pulse_dir.join("extension.json"))?)?;
    let pulse_js = compile_extension_source(
        &pulse_m.entry,
        &std::fs::read_to_string(pulse_dir.join(&pulse_m.entry))?,
    )?;
    h.install_and_register(pulse_m.clone(), &pulse_js)?;
    h.ext_host.set_enabled_extensions(vec![pulse_m.id.clone()]);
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

    // 2. smart-curator & live-ra-tracker return valid unified ui.surface frames.
    for (dir_name, expected_kind) in [("smart-curator", "page"), ("live-ra-tracker", "widget")] {
        let dir = demo_dir(dir_name);
        let m: ExtensionManifest =
            serde_json::from_slice(&std::fs::read(dir.join("extension.json"))?)?;
        let js = compile_extension_source(&m.entry, &std::fs::read_to_string(dir.join(&m.entry))?)?;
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

    // 3. lan-rom-vault scrapes catalog entries via irori.html.parse inside irori-ext-host.
    let vault_dir = demo_dir("lan-rom-vault");
    let vault_m: ExtensionManifest =
        serde_json::from_slice(&std::fs::read(vault_dir.join("extension.json"))?)?;
    let vault_js = compile_extension_source(
        &vault_m.entry,
        &std::fs::read_to_string(vault_dir.join(&vault_m.entry))?,
    )?;
    h.install_and_register(vault_m.clone(), &vault_js)?;
    h.ext_host.set_enabled_extensions(vec![vault_m.id.clone()]);
    let games = h
        .ext_host
        .invoke_hook_for_slot(
            &WorkerKey::new(&vault_m.id, DEFAULT_SLOT_ID),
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
    assert_eq!(arr[1].get("app_name"), Some(&json!("gba-lantern")));
    Ok(())
}
