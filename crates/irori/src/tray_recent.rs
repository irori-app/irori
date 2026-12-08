//! Keep the system tray's "Recently played" list synchronized with both the
//! library model and settings (including Viewer mode) across all desktop OSes.

use std::sync::Arc;

use gpui_kit::App;
use irori_core::GameId;
use irori_services::Backend;
use irori_ui::models::models;
use parking_lot::Mutex;

use crate::{AppHandles, tray};

pub(crate) fn recent_games_for_tray(b: &Backend) -> Vec<(GameId, String)> {
    if b.settings.app().ui.viewer_mode {
        return Vec::new();
    }
    b.recent_games(true)
        .iter()
        .map(|g| (g.id(), g.title.clone()))
        .collect()
}

/// Keep the tray's "Recently played" menu in step with library and settings.
pub(crate) fn watch_recent_for_tray(app: Arc<Mutex<AppHandles>>, cx: &mut App) {
    let (library, settings) = (models(cx).library.clone(), models(cx).settings.clone());
    let last: std::rc::Rc<std::cell::RefCell<Vec<GameId>>> = Default::default();
    let push = std::rc::Rc::new(move |cx: &mut App| {
        let b = irori_ui::backend(cx);
        let recent = recent_games_for_tray(&b);
        let ids: Vec<GameId> = recent.iter().map(|(id, _)| id.clone()).collect();
        if *last.borrow() == ids {
            return;
        }
        *last.borrow_mut() = ids;
        let Some(h) = app.lock().tray.clone() else {
            return;
        };
        #[cfg(target_os = "linux")]
        b.spawn(async move { tray::set_recent(&h, recent).await });
        #[cfg(not(target_os = "linux"))]
        tray::set_recent(&h, recent);
    });
    push(cx);
    let on_library = push.clone();
    cx.observe(&library, move |_, cx| on_library(cx)).detach();
    cx.observe(&settings, move |_, cx| push(cx)).detach();
}
