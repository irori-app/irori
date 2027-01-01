use super::*;
pub(super) fn tile_opacity(selecting: bool, picked: bool, dim: bool) -> f32 {
    match (selecting, picked, dim) {
        (true, true, _) => 1.0,
        (true, false, _) => 0.65,
        (false, _, true) => 0.45,
        _ => 1.0,
    }
}

pub(super) fn tile_status(
    game: &GameInfo,
    state: &GameState,
    id: &GameId,
    cx: &gpui_kit::App,
) -> (TileStatusSummary, String) {
    let statuses = models(cx).statuses.read(cx);
    let raw = statuses.get(id);
    let summary = TileStatusSummary {
        kind: raw.map(|s| s.kind),
        percent: raw.and_then(|s| s.progress.and_then(|p| p.percent)),
        busy: raw.is_some_and(|s| {
            s.kind.is_busy() && !matches!(s.kind, StatusKind::Playing | StatusKind::Queued)
        }),
    };
    (summary, caption(game, state, raw))
}
pub(super) fn tile_badges(one_store: bool, cx: &gpui_kit::App) -> (bool, bool, bool) {
    let ui = &models(cx).settings.read(cx).app.ui;
    (
        store_badges_shown(ui, one_store),
        ui.store_badges_always,
        ui.cover_categories,
    )
}

pub(super) fn ring(
    radius: gpui_kit::Pixels,
    (active, selected, panel_selected): (bool, bool, bool),
    primary: gpui_kit::Hsla,
    cover_edge: gpui_kit::Hsla,
) -> gpui_kit::Div {
    div().absolute().inset_0().rounded(radius).when_else(
        active || selected,
        |el| {
            el.border_2()
                .border_color(primary.opacity(if panel_selected {
                    1.
                } else if active {
                    0.9
                } else {
                    0.72
                }))
        },
        |el| el.border_1().border_color(cover_edge),
    )
}
