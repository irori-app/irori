//! Real production hibernation deadlines. Run separately in a new test process.
#![cfg(target_os = "linux")]

use anyhow::{Context, Result};
use irori_extensions::{DEFAULT_IDLE_TTL, DEFAULT_SLOT_ID, ExtHostManager, UI_ONLY_IDLE_TTL};
use serde_json::json;
use std::time::{Duration, Instant};

fn children() -> Result<usize> {
    // Some Linux kernels omit task/<tid>/children. Count live child PIDs
    // using the PPID in /proc/<pid>/stat instead of mistaking missing
    // procfs support for zero workers. Ignore processes that already exited.
    let pid = std::process::id();
    Ok(std::fs::read_dir("/proc")?
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().parse::<u32>().is_ok())
        .filter_map(|e| std::fs::read_to_string(e.path().join("stat")).ok())
        .filter(|stat| {
            stat.rsplit_once(')')
                .and_then(|(_, rest)| rest.split_whitespace().nth(1))
                .and_then(|p| p.parse::<u32>().ok())
                == Some(pid)
        })
        .count())
}

fn ticks() -> Result<u64> {
    let stat = std::fs::read_to_string("/proc/self/stat")?;
    Ok(stat
        .rsplit_once(')')
        .context("task name")?
        .1
        .split_whitespace()
        .skip(11)
        .take(2)
        .map(|v| v.parse::<u64>())
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .sum())
}

#[tokio::test]
#[ignore = "production idle deadlines, requires matching irori-ext-host and Linux procfs"]
async fn workers_retire_after_real_idle_deadlines() -> Result<()> {
    let helper = irori_helper_ipc::bin_locate::find_workspace_binary(
        "irori-ext-host",
        option_env!("CARGO_BIN_EXE_irori-ext-host"),
    )?;
    let host = ExtHostManager::with_binary_path(helper);
    let counts = |phase: &str| -> Result<usize> {
        let children = children()?;
        let descriptors = std::fs::read_dir("/proc/self/fd")?.count();
        eprintln!(
            "phase={phase} workers={} children={children} descriptors={descriptors}",
            host.active_worker_count()
        );
        Ok(children)
    };
    for (id, event, perms, result) in [
        (
            "community.badge",
            "ui.slot",
            json!({"ui_slots":["game_card_badge"]}),
            json!({"type":"badge","label":"Ready"}),
        ),
        (
            "community.description",
            "metadata.resolve",
            json!({"library_read":true}),
            json!({"summary":"Ready"}),
        ),
    ] {
        let manifest = serde_json::from_value(json!({
            "manifest_version":1,"api_version":"1","version":"1.0.0","entry":"index.js",
            "name":"Idle test","id":id,"permissions":perms
        }))?;
        host.register_extension(
            DEFAULT_SLOT_ID,
            manifest,
            format!("irori.registerHook(\"{event}\", () => ({result}));"),
        );
    }
    assert_eq!(counts("registered")?, 0);
    for id in ["community.badge", "community.description"] {
        if id == "community.badge" {
            host.invoke_hook_with_options(
                id,
                "ui.slot",
                json!({"slot":"game_card_badge"}),
                Some("game_card_badge"),
                Some(3000),
            )
            .await?;
        } else {
            host.invoke_hook(
                id,
                "metadata.resolve",
                json!({"runner":"steam","app_name":"42","title":"Lantern"}),
            )
            .await?;
        }
    }
    let start = Instant::now();
    assert_eq!(host.active_worker_count(), 2);
    assert!(counts("active")? >= 2);
    for (ttl, expected) in [(UI_ONLY_IDLE_TTL, 1), (DEFAULT_IDLE_TTL, 0)] {
        tokio::time::sleep((ttl + Duration::from_secs(2)).saturating_sub(start.elapsed())).await;
        let live = counts(&format!("{}s", start.elapsed().as_secs()))?;
        assert_eq!(host.active_worker_count(), expected);
        assert_eq!(live, expected);
    }
    let initial = ticks()?;
    tokio::time::sleep(Duration::from_secs(2)).await;
    eprintln!(
        "post_hibernation_ticks={}",
        ticks()?.saturating_sub(initial)
    );
    host.invoke_hook(
        "community.description",
        "metadata.resolve",
        json!({"title":"Lantern"}),
    )
    .await?;
    assert_eq!(host.active_worker_count(), 1);
    host.shutdown().await;
    Ok(())
}
