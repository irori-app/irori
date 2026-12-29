//! Bounded presentation hints for Wayland. A launcher can keep the same PID
//! across exec. Neither a PID nor the duration of a blur proves presentation.
//! These samples never grant control of a window or change playtime.

use std::collections::HashSet;
use std::fs;
use std::time::Duration;

mod proton;

use super::{GameWindowSource, platform};
use irori_core::GameId;

#[derive(Debug, PartialEq, Eq)]
struct Renderer {
    pid: u32,
    device: u64,
    client: u64,
    busy_ns: u64,
}

#[derive(Default)]
pub struct Sample {
    renderers: Vec<Renderer>,
    window: Option<(u32, String)>,
}

impl Sample {
    pub fn confirms(&self, previous: &Self) -> bool {
        self.renderers.iter().any(|now| {
            previous.renderers.iter().any(|old| {
                old.pid == now.pid
                    && old.device == now.device
                    && old.client == now.client
                    && now.busy_ns > old.busy_ns
            })
        }) || (self.window.is_some() && self.window == previous.window)
    }
}

// Account only for graphics. A downloader or a video decoder can use the
// same device without ever drawing a game frame.
fn counter(pid: u32, device: u64, text: &str) -> Option<Renderer> {
    let mut client = None;
    let mut busy_ns = None;
    for line in text.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        match key {
            "drm-client-id" => client = value.trim().parse().ok(),
            "drm-engine-gfx" | "drm-engine-render" | "drm-engine-3d" | "drm-engine-graphics" => {
                let ns = value
                    .trim()
                    .strip_suffix(" ns")?
                    .trim()
                    .parse::<u64>()
                    .ok()?;
                busy_ns = Some(ns.saturating_add(busy_ns.unwrap_or_default()));
            }
            _ => {}
        }
    }
    Some(Renderer {
        pid,
        device,
        client: client?,
        busy_ns: busy_ns?,
    })
}

fn eligible(pid: u32) -> bool {
    if pid <= 1 || pid == std::process::id() {
        return false;
    }
    let Ok(name) = fs::read_to_string(format!("/proc/{pid}/comm")) else {
        return false;
    };
    let name = name.trim();
    !irori_core::exe_detect::auxiliary_program(name)
        && !matches!(
            name,
            "gamescope" | "gamescope-wl" | "steam" | "steamwebhelper" | "Xwayland"
        )
}

fn graphics(pid: u32, samples: &mut Vec<Renderer>) {
    use std::os::unix::fs::MetadataExt as _;
    let Ok(files) = fs::read_dir(format!("/proc/{pid}/fd")) else {
        return;
    };
    // Bound work for large games. Never open a process's descriptors.
    for fd in files.take(512).flatten() {
        let path = fd.path();
        if !fs::read_link(&path).is_ok_and(|target| target.starts_with("/dev/dri")) {
            continue;
        }
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        let info = std::path::PathBuf::from(format!("/proc/{pid}/fdinfo")).join(fd.file_name());
        let Ok(text) = fs::read_to_string(info) else {
            continue;
        };
        if let Some(renderer) = counter(pid, meta.rdev(), &text)
            && !samples.contains(&renderer)
        {
            samples.push(renderer);
        }
    }
}

/// Obtain one sample off the UI thread. Unknown drivers can still present
/// a normal game window on KWin. No compositor scripts or focus requests.
pub async fn sample(source: impl GameWindowSource + Send + 'static, id: GameId) -> Sample {
    let Ok(Some((pids, renderers))) = irori_core::task::spawn_blocking(move || {
        let game = source.window_process(&id)?;
        let mut pids: HashSet<_> = platform::game_pids(&game)
            .into_iter()
            .filter(|p| eligible(*p))
            .collect();
        let detached = proton::detached_game(game.pid);
        pids.extend(detached);
        let mut renderers = Vec::new();
        let others = pids.iter().copied().filter(|pid| Some(*pid) != detached);
        for pid in detached.into_iter().chain(others).take(24) {
            graphics(pid, &mut renderers);
        }
        Some((pids, renderers))
    })
    .await
    else {
        return Sample::default();
    };
    let window = if renderers.is_empty()
        && !pids.is_empty()
        && crate::capture::is_kde_desktop(std::env::var("XDG_CURRENT_DESKTOP").ok().as_deref())
    {
        tokio::time::timeout(
            Duration::from_millis(250),
            platform::kwin_presentation(&pids),
        )
        .await
        .ok()
        .flatten()
    } else {
        None
    };
    Sample { renderers, window }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(pid: u32, client: u64, ns: u64) -> Sample {
        let data = format!("drm-client-id:\t{client}\ndrm-engine-gfx:\t{ns} ns\n");
        Sample {
            renderers: vec![counter(pid, 99, &data).unwrap()],
            window: None,
        }
    }

    #[test]
    fn an_idle_launcher_never_confirms_even_after_many_samples() {
        let empty = Sample::default();
        assert!(!empty.confirms(&empty));
        let old = frame(21, 1, 50);
        assert!(!old.confirms(&old));
        assert!(!frame(21, 2, 80).confirms(&old));
        assert!(!frame(22, 1, 80).confirms(&old));
        assert!(!frame(21, 1, 4).confirms(&old));
        assert!(frame(21, 1, 51).confirms(&old));
    }

    #[test]
    fn a_video_decoder_or_allocated_vram_is_not_rendering() {
        let data = "drm-client-id: 8\ndrm-engine-decode: 50 ns\ndrm-memory-vram: 32768 KiB";
        assert!(counter(30, 99, data).is_none());
        assert!(counter(30, 99, "drm-engine-render: 100 ns").is_none());
        assert!(counter(30, 99, "drm-client-id: 9\ndrm-engine-render: 100 ns").is_some());
    }

    #[test]
    fn a_window_must_stay_with_the_same_process_and_identity() {
        let window = |pid, name: &str| Sample {
            window: Some((pid, name.into())),
            ..Sample::default()
        };
        let first = window(7, "a");
        assert!(!window(7, "b").confirms(&first));
        assert!(!window(8, "a").confirms(&first));
        assert!(window(7, "a").confirms(&first));
    }
}
