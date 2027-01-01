//! An explicit Studio test can sample the helper after a hook. No idle sampling.
use super::super::ExtHostManager;
use super::WorkerKey;

impl ExtHostManager {
    pub(crate) fn test_worker_rss_kib(&self, _key: &WorkerKey) -> Option<u64> {
        #[cfg(target_os = "linux")]
        {
            let handle = self.pool.state.lock().workers.get(_key)?.handle.clone();
            let child = handle.child.try_lock().ok()?;
            let crate::sandbox::SandboxedProcess::Tokio(proc) = child.as_ref()?;
            let pid = proc.id()?;
            let status = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
            status.lines().find_map(|s| {
                s.strip_prefix("VmRSS:")?
                    .split_whitespace()
                    .next()?
                    .parse()
                    .ok()
            })
        }
        #[cfg(not(target_os = "linux"))]
        {
            None
        }
    }
}
