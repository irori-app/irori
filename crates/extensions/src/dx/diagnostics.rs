//! Offline self-checks. A plain installation check never starts a worker.
use super::ExtCliOutput;
use crate::ext_host::{ExtHostManager, HostFailure};
use anyhow::Result;
use serde_json::json;

pub(super) fn run(args: &[String], capabilities: bool) -> Result<ExtCliOutput> {
    if args
        .iter()
        .any(|s| s != "--json" && (capabilities || s != "--probe"))
    {
        anyhow::bail!("expected --json or, for doctor only, --probe");
    }
    let json_mode = args.iter().any(|s| s == "--json");
    let probe = args.iter().any(|s| s == "--probe");
    let version = env!("CARGO_PKG_VERSION");
    if capabilities {
        let result = json!({
            "version": version,
            "api_version": "1",
            "templates": ["general", "ui-slot", "store-adapter", "collection", "artwork"],
            "events": ["metadata.resolve", "artwork.search", "feed.items", "collection.filter",
                "launch.before", "ui.slot", "ui.action", "store.*",
                "game.started","game.exited","game.installed","game.updated"],
            "library": ["host.library.list","host.library.get","host.library.update","host.collections.list","host.collections.update"],
            "history": ["host.sessions.list","host.sessions.add","host.achievements.list","host.achievements.import"],
            "downloads": ["host.downloads.list","host.downloads.pause","host.downloads.resume"],
            "store_pagination": true,
            "optional_peers":["host.peers.status","host.peers.publish","host.peers.read"],
            "inspector":["elapsed_us","worker_rss_kib","result_bytes","calls","script_bytes"],
            "desktop_replacements":["library","stats","downloads","add_game","game_widgets"],

            "palette_search_prefix":"search_",
            "visual_templates":["badge","collection","panel","request","import"],
            "test_scenarios":["normal","empty","unavailable","denied"],
            "command_targets": ["palette", "game_menu"],
            "sidebar_controls": ["list", "grid", "input", "toggle", "command","chart","table","summary","cover","shortcut","guide","transfer"],
            "collection_fields": ["game_keys", "series", "metric", "caption", "ranked", "sort_only", "public","value","values"],
            "slots": ["game_card_badge", "game_page_section", "sidebar_page", "bigpicture_shelf", "slot:<id>"],
            "section_controls": ["sparkline", "bar_chart", "stat_grid", "chip_list", "image", "tabs"],
            "limits": {
                "max_nodes": crate::ui_slot::MAX_SLOT_NODES,
                "depth": crate::ui_slot::MAX_SLOT_DEPTH,
                "workers": crate::ext_host::MAX_ACTIVE_WORKERS
            },
            "tools": ["new", "check", "build", "test", "doctor", "capabilities", "submit", "withdraw"]
        });
        return Ok(ExtCliOutput {
            exit_code: 0,
            stdout: format!("{}\n", serde_json::to_string_pretty(&result)?),
            stderr: String::new(),
        });
    }
    let host = ExtHostManager::new();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let check = rt.block_on(async {
        if probe {
            host.probe_mode().await
        } else {
            host.check_installation().await.map(|()| "not_probed")
        }
    });
    let isolation = check.as_ref().ok().copied();
    let failure = check.err().map(|e| {
        e.downcast_ref::<HostFailure>()
            .copied()
            .unwrap_or(HostFailure::Startup)
    });
    let output = if json_mode {
        json!({"version":version,"platform":std::env::consts::OS,"ok":failure.is_none(),"probe":probe,"failure":failure,"isolation":isolation}).to_string()
    } else if let Some(e) = failure {
        format!(
            "{e}. Install the complete Irori package for your platform, then run irori ext doctor --probe."
        )
    } else if isolation == Some("process_hardening") {
        "Warning: the helper answered using process hardening only. No OS sandbox wrapper was confirmed.".to_owned()
    } else if probe {
        "OK: irori-ext-host answered without loading any extension.".to_owned()
    } else {
        "OK: irori-ext-host is installed. Use --probe to check startup.".to_owned()
    };
    Ok(ExtCliOutput {
        exit_code: i32::from(failure.is_some()),
        stdout: format!("{output}\n"),
        stderr: String::new(),
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn reports_only_anonymous_installation_state() {
        let report = super::run(&["--json".into()], false).unwrap();
        let fields: serde_json::Value = serde_json::from_str(&report.stdout).unwrap();
        assert_eq!(fields["probe"], false);
        assert_eq!(fields.as_object().unwrap().len(), 6);
        assert!(super::run(&["--probe".into()], true).is_err());
        let caps = super::run(&[], true).unwrap();
        let data: serde_json::Value = serde_json::from_str(&caps.stdout).unwrap();
        for name in data["templates"].as_array().unwrap() {
            assert!(
                name.as_str()
                    .unwrap()
                    .parse::<crate::ExtensionKind>()
                    .is_ok()
            );
        }
    }
}
