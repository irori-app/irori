//! An open is only a hint. Reuse the normal process matcher, including its
//! identity and helper checks. Never watch a parent directory or open a ROM.
use super::{GameId, Programs};
use inotify::{EventMask, Inotify, WatchMask};
use std::os::fd::AsFd as _;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::{Notify, oneshot};

// Share a single nonblocking descriptor. Leave room for other watchers and
// use the periodic fallback for large libraries and targets without a file.
const MAX_FILES: usize = 512;

#[derive(Default)]
pub(super) struct LaunchFiles {
    paths: Vec<PathBuf>,
    stop: Option<oneshot::Sender<()>>,
    incomplete: bool,
}

impl LaunchFiles {
    pub(super) fn collect(index: &Programs, mut allowed: impl FnMut(&GameId) -> bool) -> Self {
        let mut paths = Vec::new();
        let mut incomplete = index
            .linux
            .package_games()
            .chain(index.scummvm.values().flatten())
            .any(&mut allowed);
        for (path, ids) in index.games.iter().chain(&index.content) {
            if paths.len() == MAX_FILES {
                incomplete = true;
                break;
            }
            if ids.iter().any(&mut allowed) {
                paths.push(path.clone());
            }
        }
        Self {
            paths,
            incomplete,
            stop: None,
        }
    }

    pub(super) fn degraded(&self) -> bool {
        self.incomplete || self.stop.as_ref().is_none_or(|stop| stop.is_closed())
    }

    pub(super) fn arm(&mut self, wake: &Arc<Notify>) {
        if self.paths.is_empty() || self.stop.as_ref().is_some_and(|stop| !stop.is_closed()) {
            return;
        }
        self.stop = listen(&self.paths, wake.clone()).ok();
    }
}

fn listen(paths: &[PathBuf], wake: Arc<Notify>) -> std::io::Result<oneshot::Sender<()>> {
    let mut fd = Inotify::init()?;
    for path in paths {
        fd.watches().add(
            path,
            WatchMask::OPEN | WatchMask::MOVE_SELF | WatchMask::DELETE_SELF,
        )?;
    }
    let source = async_io::Async::new_nonblocking(fd.as_fd().try_clone_to_owned()?)?;
    let (stop, mut done) = oneshot::channel::<()>();
    irori_core::task::spawn(async move {
        let mut buf = vec![0; 4096];
        loop {
            let ready = tokio::select! {
                biased;
                _ = &mut done => return,
                result = source.read_with(|_| lost_watch(&mut fd, &mut buf)) => result,
            };
            if !matches!(ready, Ok(false)) {
                done.close();
                wake.notify_one();
                return;
            }
            wake.notify_one();
        }
    });
    Ok(stop)
}

// Replacement, removal, unmount or queue overflow invalidates coverage.
// The next recovery pass rebuilds the watches outside the event loop.
fn lost_watch(fd: &mut Inotify, buf: &mut [u8]) -> std::io::Result<bool> {
    let lost = EventMask::MOVE_SELF
        | EventMask::DELETE_SELF
        | EventMask::IGNORED
        | EventMask::UNMOUNT
        | EventMask::Q_OVERFLOW;
    Ok(fd
        .read_events(buf)?
        .any(|event| event.mask.intersects(lost)))
}
