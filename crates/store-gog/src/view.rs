//! Pure view composition merging owned GOG catalogue entries with install state.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use irori_core::{GameInfo, InstallPlatform, Runner};

use crate::installed::InstalledRecord;
use crate::library;
use crate::paths::GogPaths;

/// Return a catalogue-only copy of `g` without install metadata, reusing the
/// `Arc` without cloning when `g` is already uninstalled.
pub(crate) fn strip_install_state(g: &Arc<GameInfo>) -> Arc<GameInfo> {
    if !g.is_installed && g.install.is_none() && g.dlcs.iter().all(|d| !d.is_installed) {
        return Arc::clone(g);
    }
    let mut clean = (**g).clone();
    clean.is_installed = false;
    clean.install = None;
    for d in &mut clean.dlcs {
        d.is_installed = false;
    }
    Arc::new(clean)
}

/// Merge owned entries and install state into what the UI sees.
pub(crate) fn compose_view(
    base_entries: &HashMap<String, Arc<GameInfo>>,
    prev_synthetic: &HashSet<String>,
    installed: &HashMap<String, InstalledRecord>,
    paths: &GogPaths,
) -> (HashMap<String, Arc<GameInfo>>, HashSet<String>) {
    let installed_dlcs: HashSet<&str> = installed
        .values()
        .flat_map(|r| r.installed_dlcs.iter().map(String::as_str))
        .collect();
    let mut view: HashMap<String, Arc<GameInfo>> = HashMap::with_capacity(base_entries.len() + 1);
    for (app, base) in base_entries {
        if app == library::REDIST_APP || prev_synthetic.contains(app) {
            continue;
        }
        let rec = installed.get(app);
        let dlc_installed = base.is_dlc && installed_dlcs.contains(app.as_str());
        let any_dlc = base
            .dlcs
            .iter()
            .any(|d| installed_dlcs.contains(d.app_name.as_str()));
        if rec.is_none() && !dlc_installed && !any_dlc {
            view.insert(app.clone(), strip_install_state(base));
            continue;
        }
        let mut g = (**base).clone();
        for d in &mut g.dlcs {
            d.is_installed = installed_dlcs.contains(d.app_name.as_str());
        }
        if let Some(r) = rec {
            g.is_installed = true;
            g.install = Some(r.to_info());
        } else if dlc_installed {
            g.is_installed = true;
            g.install = None;
        } else {
            g.is_installed = false;
            g.install = None;
        }
        view.insert(app.clone(), Arc::new(g));
    }
    let mut synthetic = HashSet::new();
    for (app, rec) in installed {
        if view.contains_key(app) {
            continue;
        }
        let title = rec
            .rest
            .get("title")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .unwrap_or_else(|| app.clone());
        let g = GameInfo {
            runner: Some(Runner::Gog),
            app_name: app.clone(),
            title,
            is_installed: true,
            installable: true,
            can_run_offline: true,
            is_linux_native: rec.platform == InstallPlatform::Linux,
            platforms: vec![rec.platform],
            install: Some(rec.to_info()),
            ..Default::default()
        };
        synthetic.insert(app.clone());
        view.insert(app.clone(), Arc::new(g.finalize()));
    }
    view.insert(
        library::REDIST_APP.to_string(),
        Arc::new(library::redist_game_info(&paths.redist)),
    );
    (view, synthetic)
}
