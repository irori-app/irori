//! Resolve changeable library state when loading the page.
use super::*;
pub(super) fn lookup_game(id: &GameId, cx: &App) -> Option<Arc<GameInfo>> {
    models(cx)
        .library
        .read(cx)
        .snapshot
        .enriched(id)
        .or_else(|| backend(cx).game(id))
}

pub(super) fn steam_link_of(game: Option<&Arc<GameInfo>>, cx: &App) -> irori_services::SteamLink {
    game.map_or(irori_services::SteamLink::Unknown, |g| {
        backend(cx).metadata.steam_link(g)
    })
}
