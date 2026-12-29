//! Drop only reconstructible pixels after a confirmed visibility transition.
//! Dropping this task on show or release cancels both waits. A splash can
//! finish before or after the grace period, without a polling timer.

use gpui_kit::{App, Context, Entity, Task, Window, WindowVisibility};
use irori_core::GameInfo;
use irori_ui::art::LruImageCache;
use std::time::Duration;
use tokio::sync::oneshot;

pub const GRACE: Duration = Duration::from_secs(20);
const MIB: usize = 1024 * 1024;

pub struct HiddenTrim {
    _task: Task<()>,
    splash: Option<oneshot::Sender<()>>,
}

impl HiddenTrim {
    pub fn schedule<V: 'static>(
        wait_splash: bool,
        window: &mut Window,
        cx: &mut Context<V>,
        trim: impl FnOnce(&V, &mut Window, &mut App) + 'static,
    ) -> Self {
        let (tx, rx) = oneshot::channel();
        let task = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(GRACE).await;
            if wait_splash && rx.await.is_err() {
                return;
            }
            this.update_in(cx, |view, window, cx| {
                if window.visibility() == WindowVisibility::Hidden {
                    trim(view, window, cx);
                }
            })
            .ok();
        });
        Self {
            _task: task,
            splash: wait_splash.then_some(tx),
        }
    }

    pub fn splash_ended(&mut self) {
        if let Some(tx) = self.splash.take() {
            tx.send(()).ok();
        }
    }
}

pub fn trim(
    tiles: &Entity<LruImageCache>,
    heroes: &Entity<LruImageCache>,
    game: Option<&GameInfo>,
    window: &mut Window,
    cx: &mut App,
) {
    let before = tiles.read(cx).total_bytes() + heroes.read(cx).total_bytes();
    let covers = game
        .into_iter()
        .flat_map(|g| [g.cover_art(), g.wide_cover_art()])
        .flatten()
        .collect::<Vec<_>>();
    let backdrop = game.and_then(GameInfo::hero_art);
    tiles.update(cx, |c, cx| c.trim_hidden(&covers, 8 * MIB, window, cx));
    heroes.update(cx, |c, cx| {
        c.trim_hidden(backdrop.as_slice(), 16 * MIB, window, cx)
    });
    let after = tiles.read(cx).total_bytes() + heroes.read(cx).total_bytes();
    irori_core::activity_metrics::image_retention(before, after);
    irori_core::activity_metrics::mark("bp_trim");
}
