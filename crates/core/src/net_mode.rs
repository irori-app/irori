//! Network mode enum shared between settings schema and network policy.

use serde::{Deserialize, Serialize};

/// How Irori decides whether it may use the network (`iroriNetworkMode`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NetworkMode {
    /// Probe the connection and follow what it finds.
    #[default]
    Auto,
    /// Take the connection as working without probing it (for networks
    /// that block the probe's address).
    Online,
    /// Never reach the internet: no store refreshes, downloads, update
    /// checks or lookups. Cached lists stand in.
    Offline,
}
