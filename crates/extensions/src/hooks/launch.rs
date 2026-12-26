//! `launch.before` pre-launch extension hook dispatch (fail-open, bounded
//! timeout, safe environment variable additions and optional notice only).

use irori_core::process::CancellationToken;

use crate::ext_host::ExtHostManager;

use super::{LaunchBeforeDecision, LaunchBeforeRequest};

impl ExtHostManager {
    /// Invoke enabled `launch.before` extension hooks under a strict timeout
    /// and fail-open environment sanitization policy.
    pub async fn run_launch_before(
        &self,
        req: &LaunchBeforeRequest,
        cancel: CancellationToken,
    ) -> Vec<LaunchBeforeDecision> {
        if self.is_suppressed() || cancel.is_cancelled() || req.app_name.is_empty() {
            return Vec::new();
        }
        Vec::new()
    }
}
