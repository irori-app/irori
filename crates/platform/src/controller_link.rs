//! Optional local controller endpoints. No service is started on discovery.
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

#[cfg(target_os = "linux")]
#[path = "controller_link/linux.rs"]
mod host;
#[cfg(target_os = "macos")]
#[path = "controller_link/mac.rs"]
mod host;
#[cfg(windows)]
#[path = "controller_link/windows.rs"]
mod host;
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod host {
    use super::*;
    pub async fn inspect(_: &str, _: &str, _: &str) -> Result<Change> {
        anyhow::bail!("unsupported")
    }
    pub async fn read(_: &Snapshot) -> Result<Snapshot> {
        anyhow::bail!("unsupported")
    }
    pub async fn set(_: &Snapshot, _: &Snapshot) -> Result<()> {
        anyhow::bail!("unsupported")
    }
}
#[cfg(all(unix, test, not(target_os = "macos")))]
#[path = "controller_link/mac.rs"]
mod mac_tests;
#[cfg(any(test, windows))]
#[path = "controller_link/padforge.rs"]
mod padforge;

/// A different client owns the endpoint. Do not stack native remaps on top.
#[derive(Debug)]
pub struct Occupied;
impl std::fmt::Display for Occupied {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("controller is busy")
    }
}
impl std::error::Error for Occupied {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub device: String,
    pub profile: String,
    pub outputs: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Change {
    pub before: Snapshot,
    pub after: Snapshot,
}

/// A read-only snapshot for the setup picker. IDs stay local to this machine.
#[derive(Default, Clone, Debug)]
pub struct Choices {
    pub targets: Vec<(String, String)>,
    pub capabilities: std::collections::BTreeMap<String, Vec<String>>,
    pub outputs: Vec<String>,
}

pub async fn choices() -> Result<Choices> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        host::choices().await
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        Ok(Choices::default())
    }
}

#[derive(Debug)]
pub struct Rejected;
impl std::fmt::Display for Rejected {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("controller switch declined")
    }
}
impl std::error::Error for Rejected {}

pub async fn inspect(link: &str, configuration: &str, output: &str) -> Result<Change> {
    ensure!(
        link.len() <= 256 && !link.chars().any(char::is_control),
        "invalid device or profile"
    );
    host::inspect(link, configuration, output).await
}

pub async fn read(expected: &Snapshot) -> Result<Snapshot> {
    host::read(expected).await
}

pub async fn set(from: &Snapshot, snapshot: &Snapshot) -> Result<()> {
    ensure!(
        from.device == snapshot.device,
        "controller identity mismatch"
    );
    host::set(from, snapshot).await
}
