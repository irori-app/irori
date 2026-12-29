//! Confirm that a game has taken the screen during one loss of focus.
//! The view cancels the wait on reactivation, skip or a new splash.

use std::time::Duration;

use gpui_kit::BackgroundExecutor;
use irori_core::{GameId, StatusKind};
use irori_services::Backend;

fn current_launch(backend: &Backend, id: &GameId, generation: u64) -> bool {
    backend
        .activity
        .snapshot()
        .get(id)
        .is_some_and(|e| e.controls() && e.generation == generation)
}

fn stable_window<T: Eq>(previous: Option<T>, current: Option<T>) -> bool {
    previous.is_some() && previous == current
}

/// Fallback only for traditional focus-based launches. A tracked Wayland
/// session needs positive presentation evidence rather than a blur timeout.
pub const FOCUS_GRACE: Duration = Duration::from_millis(1500);
const FIRST_SAMPLE: Duration = Duration::from_millis(150);
const SAMPLE_GAP: Duration = Duration::from_millis(850);

/// Two foreground samples can confirm the handoff before the fallback.
/// Never poll during startup or keep checking once the window is gone.
async fn foreground_confirmed(
    backend: &Backend,
    id: &GameId,
    generation: u64,
    executor: &BackgroundExecutor,
) -> bool {
    let mut previous = None;
    for delay in [FIRST_SAMPLE, SAMPLE_GAP] {
        executor.timer(delay).await;
        if !current_launch(backend, id, generation) {
            return false;
        }
        let b = backend.clone();
        let game = id.clone();
        let Ok(Some(window)) = backend
            .spawn_blocking(move || irori_services::game_window::launch_window(&b, &game))
            .await
        else {
            return false;
        };
        if stable_window(previous, Some(window)) {
            return true;
        }
        previous = Some(window);
    }
    false
}

/// On Wayland a long-lived launcher is indistinguishable from the game
/// through focus alone. Take a bounded series of samples during startup.
/// Reactivation drops this future without blocking the first frame.
#[cfg(target_os = "linux")]
async fn wayland_presented(
    backend: &Backend,
    id: &GameId,
    generation: u64,
    executor: &BackgroundExecutor,
) -> bool {
    use irori_services::game_window::wayland_launch::{Sample, sample};
    let mut previous = Sample::default();
    for ms in [
        120, 320, 560, 1_000, 2_000, 4_000, 8_000, 12_000, 12_000, 12_000,
    ] {
        executor.timer(Duration::from_millis(ms)).await;
        if !current_launch(backend, id, generation) {
            return false;
        }
        let Ok(now) = backend.spawn(sample(backend.clone(), id.clone())).await else {
            return false;
        };
        if now.confirms(&previous) {
            return current_launch(backend, id, generation);
        }
        previous = now;
    }
    false
}

/// Wait only while Irori is inactive. Ignore results for an expired session.
pub async fn wait(backend: &Backend, id: &GameId, executor: &BackgroundExecutor) -> bool {
    let generation = backend
        .activity
        .snapshot()
        .get(id)
        .filter(|entry| entry.controls())
        .map(|entry| entry.generation);
    #[cfg(target_os = "linux")]
    if let Some(generation) = generation
        && irori_core::platform::detect_linux_desktop_env()
            .1
            .as_deref()
            == Some("wayland")
    {
        return wayland_presented(backend, id, generation, executor).await
            && backend
                .statuses
                .get(id)
                .is_some_and(|s| s.kind == StatusKind::Playing);
    }
    let mut fallback = executor.timer(FOCUS_GRACE);
    if let Some(generation) = generation {
        tokio::select! {
            _ = &mut fallback => {},
            confirmed = foreground_confirmed(backend, id, generation, executor) => {
                if !confirmed {
                    fallback.await;
                }
            }
        }
    } else {
        fallback.await;
    }
    backend
        .statuses
        .get(id)
        .is_some_and(|s| s.kind == StatusKind::Playing)
        && generation.is_none_or(|g| current_launch(backend, id, g))
}

#[test]
fn readiness_requires_the_same_window_and_process_in_consecutive_samples() {
    assert!(!stable_window::<u32>(None, None));
    assert!(!stable_window(None, Some(9)));
    assert!(!stable_window(Some((9, 8)), Some((9, 7))));
    assert!(stable_window(Some((9, 7)), Some((9, 7))));
}
