//! Peer library path resolution and download readiness wait for
//! `LIBRARY_INFO_REQUEST`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use tokio::sync::watch;

use crate::api::handlers::context::PeerState;
use crate::proto::galaxy_protocols_communication_service::{CompilerType, UpdateStatus};

/// Maximum time `library_info_request` waits for an in-flight peer download
/// before answering `UPDATE_PENDING`.
const PEER_WAIT_TIMEOUT: Duration = Duration::from_secs(5);

pub(crate) fn resolve_peer_dir(
    root: &Path,
    compiler_type: CompilerType,
    compiler_version: &str,
) -> PathBuf {
    let peer = root.join("peer");
    match compiler_type {
        CompilerType::COMPILER_TYPE_MSVC => {
            let safe_version = !compiler_version.is_empty()
                && compiler_version
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
            if safe_version {
                let exact = peer.join(format!("msvc-{compiler_version}"));
                let fallback = peer.join("msvc-18");
                if exact.is_dir() || !fallback.is_dir() {
                    return exact;
                }
                return fallback;
            }
            peer.join("msvc-18")
        }
        #[cfg(target_os = "macos")]
        CompilerType::COMPILER_TYPE_CLANG => peer,
        _ => peer.join("msvc-18"),
    }
}

pub(crate) async fn wait_update_status(mut peer_rx: watch::Receiver<PeerState>) -> UpdateStatus {
    let mut state = *peer_rx.borrow();
    if state == PeerState::Pending {
        let _ = tokio::time::timeout(PEER_WAIT_TIMEOUT, async {
            while *peer_rx.borrow() == PeerState::Pending {
                if peer_rx.changed().await.is_err() {
                    break;
                }
            }
        })
        .await;
        state = *peer_rx.borrow();
    }
    match state {
        PeerState::Ready => UpdateStatus::UPDATE_COMPLETE,
        PeerState::Pending => UpdateStatus::UPDATE_PENDING,
        PeerState::Failed => UpdateStatus::UPDATE_FAILED,
    }
}
