use super::{GameInfo, Source, igdb};
use irori_core::{Runner, settings::AppSettings};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Identity {
    pub steam: Option<u32>,
    pub year: Option<u32>,
    pub pin: Option<u64>,
}

/// Explicit ranks precede unlisted providers. The default puts the public
/// index ahead of Steam, including when both are absent from an older order.
pub fn steam_first(app: &AppSettings) -> bool {
    app.metadata_order
        .iter()
        .find(|s| matches!(s.as_str(), "Steam" | "Wikidata"))
        .is_some_and(|s| s == "Steam")
}

pub fn sources(
    g: &GameInfo,
    steam: Option<u32>,
    year: Option<u32>,
    db_id: &str,
    app: &AppSettings,
    igdb_id: &str,
    igdb: bool,
) -> Vec<(Source, String)> {
    let mut sources = vec![];
    let key = g.id().key();
    let pc = g.runner() != Runner::Emulation;
    let pin = igdb_id.trim();
    if pc {
        let id = Identity {
            steam,
            year,
            pin: pin.parse().ok(),
        };
        let slug = crate::wikidata::epic_slug(g);
        if app.wikidata
            && (steam.is_some()
                || id.pin.is_some()
                || year.is_some()
                || matches!(g.runner(), Runner::Gog | Runner::Xbox)
                || slug.is_some())
        {
            sources.push((
                Source::Wikidata(id),
                format!("{key}:wd:{id:?}:{}:{slug:?}", g.title),
            ));
        }
        if let Some(app) = steam {
            sources.push((Source::Steam(app), format!("{key}:steam:{app}")));
        }
        if sources.len() == 2 && steam_first(app) {
            sources.swap(0, 1);
        }
        if app.gamedb && db_id != "none" {
            sources.push((
                Source::GameDb,
                format!("{key}:db:{db_id}:{}:{steam:?}:{year:?}", g.title),
            ));
        }
    }
    if igdb && pin != "none" && (pc || !pin.is_empty()) {
        if let Some(id) = igdb::Key::for_game(g, pin, steam) {
            sources.push((Source::IgdbBatch(id), format!("{key}:igdb-batch:{id:?}")));
            if pin.is_empty() {
                sources.push((
                    Source::IgdbTitle(id),
                    format!("{key}:igdb:{pin}:{}:{year:?}", g.title),
                ));
            }
        } else if pin.is_empty() {
            sources.push((
                Source::Igdb,
                format!("{key}:igdb:{pin}:{}:{year:?}", g.title),
            ));
        }
    }
    if pc {
        sources.push((Source::Wiki, format!("{key}:wiki:{}", g.title)));
    }
    sources
}
