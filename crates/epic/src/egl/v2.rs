//! Install records of the second Epic Games Launcher (EGL 2, rolled out on
//! Windows in December 2026).
//!
//! EGL 2 lives in `%LOCALAPPDATA%\com.epicgames.eglv2` and, on its first run,
//! imports the v1 launcher's installs and uninstalls v1, which deletes the
//! `ProgramData\Epic\EpicGamesLauncher\Data\Manifests` folder v1 kept its
//! `.item` records in. Its installs are listed in `installations.jsonl`
//! instead: an append-only log whose first line is a header
//! (`{"version":1,"writtenAt":…,"entries":N}`) followed by one full snapshot
//! of an install per line. The same `installationId` appears once per change
//! (install, update, repair), so only its last line counts, and a line with
//! `complete: false` is an install or update in progress. The game files
//! keep v1's layout, including `.egstore/<installationId>.manifest`.
//!
//! The format is undocumented: Irori only reads it and never writes into the
//! EGL 2 folder.

use std::collections::HashMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use serde::Deserialize;

/// File name of EGL 2's install log.
pub const V2_INSTALLATIONS: &str = "installations.jsonl";

/// Name of EGL 2's data folder under `%LOCALAPPDATA%`.
pub const V2_DATA_DIR: &str = "com.epicgames.eglv2";

/// Larger logs are refused rather than read whole (a line is ~5 KB, so
/// this is thousands of changes).
const MAX_V2_LOG_BYTES: u64 = 32 * 1024 * 1024;

/// The install log in `dir` (EGL 2's data folder), if there is one. Blocking.
pub fn v2_installations_file(dir: &Path) -> Option<PathBuf> {
    let file = dir.join(V2_INSTALLATIONS);
    file.is_file().then_some(file)
}

/// One install in EGL 2's log.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct V2Install {
    /// The `.egstore/<id>.manifest` name, like v1's `InstallationGuid`.
    pub installation_id: String,
    #[serde(default)]
    pub complete: bool,
    /// Windows path of the install.
    pub dir: String,
    #[serde(default)]
    pub platform: String,
    #[serde(default)]
    pub namespace: String,
    /// Catalog item id.
    #[serde(default)]
    pub item_id: String,
    /// The app name (`Fortnite`).
    pub artifact_id: String,
    /// Installed build version.
    pub version: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub launch_command: String,
    #[serde(default)]
    pub launch_executable: String,
}

/// The finished installs in the text of an EGL 2 log, the last line of each
/// install winning. The header and unreadable lines are skipped.
pub fn parse_v2_installations(text: &str) -> Vec<V2Install> {
    let mut order: Vec<String> = Vec::new();
    let mut latest: HashMap<String, V2Install> = HashMap::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let Ok(install) = serde_json::from_str::<V2Install>(line) else {
            continue;
        };
        if install.installation_id.is_empty() || install.artifact_id.is_empty() {
            continue;
        }
        if !latest.contains_key(&install.installation_id) {
            order.push(install.installation_id.clone());
        }
        latest.insert(install.installation_id.clone(), install);
    }
    order
        .into_iter()
        .filter_map(|id| latest.remove(&id))
        .filter(|i| i.complete)
        .collect()
}

/// The finished installs in EGL 2's log at `path`. Blocking.
pub fn read_v2_installations(path: &Path) -> Result<Vec<V2Install>> {
    let file = std::fs::File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let mut text = String::new();
    file.take(MAX_V2_LOG_BYTES + 1)
        .read_to_string(&mut text)
        .with_context(|| format!("reading {}", path.display()))?;
    if text.len() as u64 > MAX_V2_LOG_BYTES {
        bail!("{} is larger than {MAX_V2_LOG_BYTES} bytes", path.display());
    }
    Ok(parse_v2_installations(&text))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(id: &str, app: &str, version: &str, complete: bool) -> String {
        serde_json::json!({
            "installationId": id,
            "complete": complete,
            "dir": format!("C:\\Games\\{app}"),
            "platform": "Windows",
            "namespace": "ns",
            "itemId": "cat",
            "artifactId": app,
            "version": version,
            "tags": ["", "Lang"],
            "sidecar": {"revision": 0},
            "launchCommand": "-x",
            "launchExecutable": "Bin/Game.exe",
            "writtenAt": "2026-12-10T17:55:59Z"
        })
        .to_string()
    }

    #[test]
    fn keeps_the_last_finished_line_of_each_install() {
        let text = [
            r#"{"version":1,"writtenAt":"2026-12-17T16:52:54Z","entries":5}"#.to_string(),
            line("A", "Alpha", "1.0", true),
            line("B", "Beta", "1.0", true),
            line("A", "Alpha", "1.0", false),
            line("A", "Alpha", "1.1", true),
            "{not json".to_string(),
            line("B", "Beta", "2.0", false),
            line("C", "Gamma", "1.0", false),
        ]
        .join("\n");
        let installs = parse_v2_installations(&text);
        assert_eq!(installs.len(), 1, "Beta and Gamma are mid-install");
        let alpha = &installs[0];
        assert_eq!(
            (alpha.artifact_id.as_str(), alpha.version.as_str()),
            ("Alpha", "1.1")
        );
        assert_eq!(alpha.dir, r"C:\Games\Alpha");
        assert_eq!(alpha.launch_executable, "Bin/Game.exe");
        assert_eq!(alpha.tags, ["", "Lang"]);
        assert_eq!(
            (alpha.namespace.as_str(), alpha.item_id.as_str()),
            ("ns", "cat")
        );
    }

    #[test]
    fn reads_the_log_from_the_data_folder() {
        let dir = tempfile::tempdir().unwrap();
        assert!(v2_installations_file(dir.path()).is_none());
        std::fs::write(
            dir.path().join(V2_INSTALLATIONS),
            line("A", "Alpha", "1.0", true),
        )
        .unwrap();
        let file = v2_installations_file(dir.path()).unwrap();
        assert_eq!(read_v2_installations(&file).unwrap().len(), 1);
    }
}
