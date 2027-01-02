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
        let hui = crate::ui_slot::surface::surface_capabilities();
        let result = json!({
            "version": version,
            "api_version": "1",
            "typescript_zero_node": true,
            "templates": ["general", "ui-slot", "store-adapter", "collection", "artwork"],
            "events": [
                "startup", "shutdown", "library.loaded", "games.changed", "game.status_changed",
                "game.installed", "game.uninstalled", "game.started", "game.stopped", "game.exited",
                "game.updated", "session.recorded", "achievement.unlocked", "selection.changed",
                "settings.changed", "uri", "mode.changed", "page.changed", "view.changed",
                "downloads.changed", "peer.data_changed", "ext.topic",
                "metadata.resolve", "metadata.find", "metadata.fetch", "metadata.test",
                "artwork.search", "feed.items", "collection.filter",
                "launch.before", "launch.after", "ui.slot", "ui.action", "ui.surface", "store.*"
            ],
            "library": ["host.library.list","host.library.get","host.library.query","host.library.selected","host.library.stats_period","host.library.find_by_path","host.library.update","host.library.apply_batch","host.library.undo","host.library.add_local","host.library.remove_game","host.collections.list","host.collections.update","host.categories.create","host.categories.rename","host.categories.delete","host.smart_categories.list","host.smart_categories.create","host.smart_categories.delete","host.statuses.list","host.statuses.create"],
            "history": ["host.sessions.list","host.sessions.add","host.sessions.add_batch","host.achievements.list","host.achievements.import","host.achievements.get_set","host.achievements.set_set","host.achievements.update_live"],
            "downloads": ["host.downloads.list","host.downloads.pause","host.downloads.resume"],
            "store_pagination": true,
            "optional_peers":["host.peers.status","host.peers.publish","host.peers.read","host.data.set","host.data.set_game","host.data.set_many","host.data.publish_list","host.data.read","host.ext.capabilities","host.ext.run","host.ext.emit"],
            "gestureOperations": [
                "host.files.pick", "host.files.save_as", "host.files.move_dir", "host.files.trash",
                "host.launch.start", "host.launch.stop", "host.launch.install", "host.launch.uninstall",
                "host.categories.rename", "host.categories.delete",
                "host.library.add_local", "host.library.remove_game",
                "host.app.open_metadata_editor", "host.app.open_covers", "host.app.open_game_settings",
                "host.app.fetch_metadata", "host.ui.navigate", "host.ui.run_action", "host.ui.set_view",
                "host.auth.web_login", "host.auth.oauth", "host.auth.open_browser",
                "host.ui.open_surface", "host.ui.confirm", "host.ui.prompt", "host.ui.choose", "host.ui.copy"
            ],
            "huiControls": hui,
            "huiFeatures": hui["features"],
            "widgetTargets": ["focus", "drawer", "toolbar", "footer", "shell", "bigpicture", "bp_overlay"],
            "actionReplacements": ["library.add", "library.scanFolder", "library.categories", "library.statuses", "library.fields"],
            "widgetReplacements": ["game.overview", "game.details", "game.related", "game.hltb"],
            "pageReplacements": ["downloads", "stats", "wine", "emulators"],
            "hide": ["nav.downloads", "nav.stats", "nav.wine", "nav.emulators", "game.overview", "game.details", "game.related", "game.hltb"],
            "desktopActions": ["view.grid", "view.list", "view.focus", "view.rows", "nav.library", "nav.downloads", "nav.stats", "nav.stores", "settings.extensions"],
            "view": {
                "modes": ["grid", "focus", "list"],
                "list": ["rows", "compact", "cards"],
                "install": ["all", "installed", "not_installed"],
                "sort": ["title", "playtime", "recent", "added", "release_date", "score"],
                "group": ["none", "store", "status", "category", "platform"]
            },
            "inspector":["elapsed_us","worker_rss_kib","result_bytes","calls","script_bytes"],
            "desktop_replacements":["library","stats","downloads","add_game","game_widgets"],
            "palette_search_prefix":"search_",
            "visual_templates":["badge","collection","panel","request","import"],
            "test_scenarios":["normal","empty","unavailable","denied"],
            "command_targets": ["palette", "game_menu", "header_actions", "library_add_menu"],
            "sidebar_controls": ["list", "grid", "input", "toggle", "command","chart","table","summary","cover","shortcut","guide","transfer"],
            "collection_fields": ["game_keys", "series", "metric", "caption", "ranked", "sort_only", "public","value","values"],
            "slots": ["game_card_badge", "game_page_section", "sidebar_page", "bigpicture_shelf", "bp_overlay", "slot:<id>"],
            "section_controls": ["sparkline", "bar_chart", "stat_grid", "chip_list", "image", "tabs"],
            "limits": {
                "max_nodes": crate::ui_slot::MAX_SLOT_NODES,
                "depth": crate::ui_slot::MAX_SLOT_DEPTH,
                "surface_max_nodes": crate::ui_slot::surface::MAX_SURFACE_NODES,
                "surface_depth": crate::ui_slot::surface::MAX_SURFACE_DEPTH,
                "surface_state_bytes": crate::ui_slot::surface::MAX_SURFACE_STATE_BYTES,
                "keybindings": crate::dx::lint::MAX_KEYBINDINGS,
                "search_providers": crate::dx::lint::MAX_SEARCH_PROVIDERS,
                "workers": crate::ext_host::MAX_ACTIVE_WORKERS
            },
            "tools": ["new", "check", "build", "test", "doctor", "capabilities", "ai-context", "submit", "withdraw"]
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
