//! Game diagnostics sheet: opens the unified [`LogViewer`] from `irori_ui`
//! inside a 48rem sheet, combining live session logs, automatic crash/launch
//! diagnosis, 1-click fixes, community tips, and redacted sharing.

use gpui_kit::component::WindowExt as _;
use gpui_kit::{App, AppContext as _, ParentElement as _, Styled as _, Window, div, rems};
use irori_core::GameId;
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};
pub use irori_ui_dialogs::game_log::{LineLevel, LogTail, parse_tail};
pub use irori_ui_dialogs::log_viewer::{LogViewer, LogViewerOptions};

/// Open the unified diagnostics and session log sheet for a game.
pub fn open_diagnostics(id: GameId, window: &mut Window, cx: &mut App) {
    let game_title = backend(cx).game(&id).map(|g| g.title.clone());
    let title = match &game_title {
        Some(title) => t_args("game.diagnostics.title", &[("title", title)]),
        None => t("game.diagnostics.title_plain"),
    };
    let upload_name = format!(
        "Log of {}",
        game_title.unwrap_or_else(|| id.app_name.to_string())
    );
    let path = backend(cx).game_log(&id);
    let viewer = cx.new(|cx| {
        let mut v = LogViewer::new(
            path,
            Some(upload_name.into()),
            LogViewerOptions {
                compact: true,
                show_header_actions: true,
                game_id: Some(id.clone()),
            },
            window,
            cx,
        );
        v.start(window, cx);
        v
    });
    window.open_sheet(cx, move |sheet, _, _| {
        sheet
            .title(title.clone())
            .size(rems(48.))
            .child(div().w_full().h(rems(38.)).child(viewer.clone()))
    });
}
