//! Opt-in, machine-local links for portable controller layouts.
mod profile;
mod session;
use anyhow::{Context, Result, ensure};
use irori_core::Paths;
use irori_core_io::json_store;
use irori_platform::controller_link::{self, Change};
use irori_settings_schema::controller_prefs::universal::{Layout, MAX_BYTES};
use serde::{Deserialize, Serialize};
use serde_json::Value;
pub use session::{Route, Session, recover};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::time::timeout;

#[derive(Default, Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Local {
    pub beta: bool,
    pub links: BTreeMap<String, Link>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Link {
    pub layout: Layout,
    pub target: String,
    pub output: String,
}

fn local_file() -> PathBuf {
    Paths::get()
        .controller_dir()
        .join(format!("local-{}.json", std::env::consts::OS))
}
pub fn local() -> Result<Local> {
    Ok(json_store::read(&local_file())?.unwrap_or_default())
}
static LOCAL_WRITE: parking_lot::Mutex<()> = parking_lot::Mutex::new(());
fn update(f: impl FnOnce(&mut Local)) -> Result<Local> {
    let _guard = LOCAL_WRITE.lock();
    let mut prefs = local()?;
    f(&mut prefs);
    json_store::write(&local_file(), &prefs)?;
    Ok(prefs)
}
pub fn unlink(id: &str) -> Result<Local> {
    update(|p| {
        p.links.remove(id);
    })
}
pub fn opt_in(beta: bool) -> Result<Local> {
    update(|p| p.beta = beta)
}

pub fn import_file(path: &Path) -> Result<Value> {
    use std::io::Read;
    let file = std::fs::File::open(path)?;
    ensure!(file.metadata()?.is_file(), "not a regular file");
    let mut bytes = Vec::new();
    file.take((MAX_BYTES + 1) as u64).read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= MAX_BYTES, "profile too large");
    let value = serde_json::from_slice(&bytes)?;
    Layout::preview(&value).context("unsupported profile")?;
    Ok(value)
}
pub fn export_file(path: &Path, layout: &Layout) -> Result<()> {
    json_store::write(path, layout)
}

const TIMEOUT: Duration = Duration::from_secs(3);
fn allowed(prefs: &Local) -> bool {
    !cfg!(target_os = "macos") || prefs.beta
}
async fn inspect(layout: &Layout, target: &str, output: &str) -> Result<Change> {
    let config = profile::configuration(layout);
    timeout(TIMEOUT, controller_link::inspect(target, &config, output)).await?
}
/// Only an explicit local action can grant a layout a link. A copied file or
/// per-game override alone can never switch the user's external application.
pub async fn link(layout: Layout, mut target: String, output: String) -> Result<Local> {
    ensure!(allowed(&local()?), "beta disabled");
    let change = inspect(&layout, &target, &output).await?;
    if cfg!(target_os = "linux") {
        target = change.after.device
    }
    if cfg!(target_os = "macos") {
        target = change.after.profile
    }
    update(|p| {
        p.links.insert(
            layout.id.clone(),
            Link {
                layout,
                target,
                output,
            },
        );
    })
}

pub use irori_platform::controller_link::Choices;

/// Catalog discovery never writes a profile, activates a device or changes consent.
pub async fn choices() -> Result<Choices> {
    ensure!(allowed(&local()?), "beta disabled");
    timeout(TIMEOUT, controller_link::choices()).await?
}

impl Local {
    pub fn matching(&self, layout: &Layout) -> Option<&Link> {
        self.links
            .get(&layout.id)
            .filter(|l| l.layout == *layout && allowed(self))
    }
}
pub async fn check(layout: &Layout) -> Result<Change> {
    let prefs = local()?;
    let linked = prefs
        .matching(layout)
        .context("missing local association")?;
    inspect(layout, &linked.target, &linked.output).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_settings_schema::controller_prefs::universal::{DESK, Preferences};
    #[test]
    fn portable_file_never_grants_local_access() {
        let mut layout = Preferences::default().resolve(DESK).unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("portable.json");
        let mut local = Local {
            beta: true,
            ..Default::default()
        };
        local.links.insert(
            layout.id.clone(),
            Link {
                layout: layout.clone(),
                target: "private-id".into(),
                output: String::new(),
            },
        );
        assert!(local.matching(&layout).is_some());
        export_file(&path, &layout).unwrap();
        let raw = import_file(&path).unwrap();
        assert_eq!(Layout::decode(&raw), Some(layout.clone()));
        assert!(!raw.to_string().contains("private-id"));
        layout.revision += 1;
        assert!(local.matching(&layout).is_none());
        std::fs::write(&path, vec![b' '; MAX_BYTES + 1]).unwrap();
        assert!(import_file(&path).is_err());
    }
}
