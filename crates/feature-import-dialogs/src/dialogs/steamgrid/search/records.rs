//! Records helpers.
use super::*;
pub(super) async fn resolve_steam_record(
    mut record: SteamArtMatch,
    language: &str,
) -> SteamArtMatch {
    let art = wiki::resolve_steam_artwork_in(record.app_id, language).await;
    if let Some(name) = art.name {
        record.name = name;
    }
    record.cover_url = art.cover_url;
    record.hero_url = art.hero_url;
    record.header_url = art.header_url;
    record.logo_url = art.logo_url;
    record.icon_url = art.icon_url;
    record
}

pub(super) async fn resolve_lutris_record(
    b: &irori_services::Backend,
    stub: irori_extras::lutris::LutrisGame,
) -> irori_extras::lutris::LutrisGame {
    if stub.slug.is_empty() {
        return stub;
    }
    match b
        .metadata
        .lutris_game_by_slug(&stub.slug)
        .await
        .ok()
        .flatten()
    {
        Some(mut full) => {
            full.cover_url = full.cover_url.or(stub.cover_url);
            full.background_url = full.background_url.or(stub.background_url);
            if full.name.trim().is_empty() {
                full.name = stub.name;
            }
            full
        }
        None => stub,
    }
}
