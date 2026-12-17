//! Steam Workshop and Aurelia anti-VAC launch notice backend helpers.

use std::collections::HashMap;

use anyhow::{Context as _, Result};
use irori_core::{AureliaUnavailable, Event, GameId, Runner};
use irori_mods::workshop::{self, WorkshopItem, WorkshopStatusItem};
use irori_mods::{ModProviderKind, ModSort, StoreModAction, StoreModCard, StoreSearchPage};

use crate::Backend;

/// Reason a Steam game launches through the official Steam client instead of
/// Aurelia when `iroriSteamAureliaLaunch` is enabled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SteamVacFallback {
    /// Valve Anti-Cheat (Steam store category 8).
    Vac,
    /// Active anti-cheat products reported by AreWeAntiCheatYet.
    AntiCheat(Vec<String>),
}

/// One Steam Workshop item paired with its local subscribe/install state.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkshopCard {
    pub id: u64,
    pub app_id: u32,
    pub title: String,
    pub author: String,
    pub summary: String,
    pub preview_url: Option<String>,
    pub page_url: String,
    pub file_size: u64,
    pub subscriptions: u32,
    pub votes_up: u32,
    pub tags: Vec<String>,
    pub subscribed: bool,
    pub installed: bool,
    pub update_available: bool,
}

impl WorkshopCard {
    /// Convert a Workshop item into a unified [`StoreModCard`] for the Mod Store
    /// catalog, grid/list views, and detail page.
    pub fn into_store_card(self, fallback_app_id: u32) -> StoreModCard {
        let app_id = if self.app_id == 0 {
            fallback_app_id
        } else {
            self.app_id
        };
        let key = format!("workshop:{app_id}:{}", self.id);
        StoreModCard {
            installed_mod_id: self.subscribed.then(|| key.clone()),
            id: key,
            provider: ModProviderKind::SteamWorkshop,
            name: self.title,
            author: self.author,
            version: None,
            summary: self.summary,
            icon_url: self.preview_url,
            page_url: Some(self.page_url),
            downloads: u64::from(self.subscriptions),
            likes: u64::from(self.votes_up),
            updated_at: None,
            categories: self.tags,
            dependencies: Vec::new(),
            installed_version: None,
            has_update: self.update_available,
            action: StoreModAction::SteamWorkshopSubscribe {
                app_id,
                published_file_id: self.id,
            },
        }
    }
}

/// One page of Steam Workshop search/browse results.
#[derive(Debug, Clone, Default)]
pub struct WorkshopPage {
    pub items: Vec<WorkshopCard>,
    pub total: u32,
    pub next_cursor: String,
}

fn parse_steam_app_id(id: &GameId) -> Result<u32> {
    anyhow::ensure!(
        id.runner == Runner::Steam,
        "Steam Workshop is only available for Steam games"
    );
    id.app_name
        .parse::<u32>()
        .with_context(|| format!("Invalid Steam app ID: {}", id.app_name))
}

fn to_card(
    item: WorkshopItem,
    status: Option<&WorkshopStatusItem>,
    default_subscribed: bool,
) -> WorkshopCard {
    let preview_url = (!item.preview_url.trim().is_empty()).then_some(item.preview_url);
    let author = if item.creator_name.trim().is_empty() {
        "Steam Workshop".to_string()
    } else {
        item.creator_name
    };
    WorkshopCard {
        id: item.id,
        app_id: item.app_id,
        title: item.title,
        author,
        summary: item.short_description,
        preview_url,
        page_url: format!(
            "https://steamcommunity.com/sharedfiles/filedetails/?id={}",
            item.id
        ),
        file_size: item.file_size,
        subscriptions: item.subscriptions,
        votes_up: item.votes_up,
        tags: item.tags,
        subscribed: status.map_or(default_subscribed, |s| s.subscribed),
        installed: status.is_some_and(|s| s.installed),
        update_available: status.is_some_and(|s| s.update_available),
    }
}

fn steam_workshop_enabled(id: &GameId, steam_use_aurelia: bool) -> bool {
    id.runner == Runner::Steam && steam_use_aurelia
}

pub(crate) fn workshop_page_cursor(page: u32, cursor: Option<&str>) -> Option<&str> {
    if page <= 1 {
        Some("*")
    } else {
        cursor.filter(|c| !c.is_empty() && *c != "*")
    }
}

pub(crate) fn next_workshop_cursor(current: &str, returned: String) -> Option<String> {
    (!returned.is_empty() && returned != "*" && returned != current).then_some(returned)
}

pub(crate) fn append_workshop_page(
    id: &GameId,
    current_cursor: &str,
    ws_page: WorkshopPage,
    cards: &mut Vec<StoreModCard>,
    total: &mut usize,
    has_more: &mut bool,
) -> Option<String> {
    let fallback_app_id = id.app_name.parse::<u32>().unwrap_or(0);
    let next_cur = next_workshop_cursor(current_cursor, ws_page.next_cursor);
    *total += ws_page.total as usize;
    *has_more |= next_cur.is_some() && !ws_page.items.is_empty();
    cards.extend(
        ws_page
            .items
            .into_iter()
            .map(|c| c.into_store_card(fallback_app_id)),
    );
    next_cur
}

impl Backend {
    /// Whether the game should expose the Steam Workshop tab on Desktop
    /// (non-blocking, safe on UI thread). Matches Big Picture parity whenever
    /// optional Aurelia support is enabled: every Steam game exposes the tab
    /// without gating on `GetOwnedGames.has_workshop` (often `false` for local
    /// client scans, Steam Family games, or cached accounts) or on an active
    /// Aurelia login (so the Workshop tab's built-in Aurelia sign-in prompt
    /// remains reachable).
    pub fn supports_steam_workshop(&self, id: &GameId, _extra_has_workshop: bool) -> bool {
        steam_workshop_enabled(id, self.settings.app().steam_use_aurelia)
    }

    /// Whether a Steam game automatically falls back to the official Steam
    /// client instead of Aurelia when `iroriSteamAureliaLaunch` is enabled
    /// (non-blocking, safe on UI thread).
    pub fn steam_aurelia_vac_fallback(
        &self,
        id: &GameId,
        extra_has_vac: bool,
    ) -> Option<SteamVacFallback> {
        if id.runner != Runner::Steam {
            return None;
        }
        let app = self.settings.app();
        if !app.steam_use_aurelia
            || !app.steam_aurelia_launch
            || !self.store_manages_installs(Runner::Steam)
        {
            return None;
        }
        let game = self.game(id)?;
        if extra_has_vac || game.has_vac || game.extra.as_ref().is_some_and(|e| e.has_vac) {
            return Some(SteamVacFallback::Vac);
        }
        let anticheats =
            irori_extras::anticheat::cached_active_anticheat(&game.title, Some(&game.app_name));
        if !anticheats.is_empty() {
            return Some(SteamVacFallback::AntiCheat(anticheats));
        }
        None
    }

    /// Browse Steam Workshop items for a Steam game via Aurelia.
    pub async fn workshop_browse(
        &self,
        id: &GameId,
        query: &str,
        sort: ModSort,
        cursor: &str,
    ) -> Result<WorkshopPage> {
        let app_id = parse_steam_app_id(id)?;
        let app = self.settings.app();
        let bin = workshop::locate_aurelia(&app)
            .await
            .ok_or(AureliaUnavailable)?;
        let (page_res, status_res) = tokio::join!(
            workshop::browse(&bin, app_id, query, sort, 24, cursor),
            workshop::status(&bin, app_id),
        );
        let page = page_res?;
        let status_map: HashMap<u64, WorkshopStatusItem> = status_res
            .unwrap_or_default()
            .into_iter()
            .map(|s| (s.id, s))
            .collect();
        let items = page
            .items
            .into_iter()
            .map(|item| {
                let st = status_map.get(&item.id);
                to_card(item, st, false)
            })
            .collect();
        Ok(WorkshopPage {
            items,
            total: page.total,
            next_cursor: page.next_cursor,
        })
    }

    /// List subscribed/installed Steam Workshop items for a Steam game via Aurelia.
    pub async fn workshop_subscribed(&self, id: &GameId) -> Result<Vec<WorkshopCard>> {
        let app_id = parse_steam_app_id(id)?;
        let app = self.settings.app();
        let bin = workshop::locate_aurelia(&app)
            .await
            .ok_or(AureliaUnavailable)?;
        let (list_res, status_res) =
            tokio::join!(workshop::list(&bin, app_id), workshop::status(&bin, app_id));
        let items = list_res?;
        let status_map: HashMap<u64, WorkshopStatusItem> = status_res
            .unwrap_or_default()
            .into_iter()
            .map(|s| (s.id, s))
            .collect();
        Ok(items
            .into_iter()
            .map(|item| {
                let st = status_map.get(&item.id);
                to_card(item, st, true)
            })
            .collect())
    }

    /// 1-click "Subscribe & Install" for a Steam Workshop item.
    pub async fn workshop_subscribe_and_install(
        &self,
        id: &GameId,
        published_file_id: u64,
    ) -> Result<()> {
        let _ = parse_steam_app_id(id)?;
        let app = self.settings.app();
        let bin = workshop::locate_aurelia(&app)
            .await
            .ok_or(AureliaUnavailable)?;
        workshop::subscribe_and_install(&bin, published_file_id, None).await?;
        self.bus.emit(Event::ModsChanged(id.clone()));
        Ok(())
    }

    /// Unsubscribe and remove local files for a Steam Workshop item.
    pub async fn workshop_unsubscribe(&self, id: &GameId, published_file_id: u64) -> Result<()> {
        let _ = parse_steam_app_id(id)?;
        let app = self.settings.app();
        let bin = workshop::locate_aurelia(&app)
            .await
            .ok_or(AureliaUnavailable)?;
        workshop::unsubscribe(&bin, published_file_id).await?;
        self.bus.emit(Event::ModsChanged(id.clone()));
        Ok(())
    }

    /// Paginated Steam Workshop search shaped as a [`StoreSearchPage`].
    pub(crate) async fn workshop_store_search(
        &self,
        id: &GameId,
        query: &str,
        sort: ModSort,
        page: u32,
        workshop_cursor: Option<&str>,
    ) -> Result<StoreSearchPage> {
        let Some(cursor) = workshop_page_cursor(page, workshop_cursor) else {
            return Ok(StoreSearchPage::default());
        };
        let ws_page = self.workshop_browse(id, query, sort, cursor).await?;
        let mut cards = Vec::with_capacity(ws_page.items.len());
        let mut total = 0;
        let mut has_more = false;
        let next_cursor =
            append_workshop_page(id, cursor, ws_page, &mut cards, &mut total, &mut has_more);
        Ok(StoreSearchPage {
            total,
            cards,
            has_more,
            workshop_next_cursor: next_cursor,
            ..StoreSearchPage::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_workshop_follows_steam_runner_and_aurelia_setting() {
        let steam = GameId::new(Runner::Steam, "620");
        let gog = GameId::new(Runner::Gog, "123");

        assert!(!steam_workshop_enabled(&steam, false));
        assert!(!steam_workshop_enabled(&gog, false));
        assert!(steam_workshop_enabled(&steam, true));
        assert!(!steam_workshop_enabled(&gog, true));
    }

    #[test]
    fn workshop_card_converts_to_store_card() {
        let card = WorkshopCard {
            id: 42,
            app_id: 0,
            title: "HD Textures".into(),
            author: "Modder".into(),
            summary: "Crisp".into(),
            preview_url: Some("https://example.com/a.png".into()),
            page_url: "https://steamcommunity.com/sharedfiles/filedetails/?id=42".into(),
            file_size: 1024,
            subscriptions: 1200,
            votes_up: 99,
            tags: vec!["Graphics".into()],
            subscribed: true,
            installed: true,
            update_available: true,
        };
        let store = card.into_store_card(620);
        assert_eq!(store.id, "workshop:620:42");
        assert_eq!(store.provider, ModProviderKind::SteamWorkshop);
        assert_eq!(store.installed_mod_id.as_deref(), Some("workshop:620:42"));
        assert_eq!(store.downloads, 1200);
        assert_eq!(store.likes, 99);
        assert!(store.has_update);
        assert_eq!(
            store.action,
            StoreModAction::SteamWorkshopSubscribe {
                app_id: 620,
                published_file_id: 42,
            }
        );
    }

    #[test]
    fn workshop_cursor_rejects_empty_wildcard_and_repeated() {
        assert_eq!(workshop_page_cursor(1, None), Some("*"));
        assert_eq!(workshop_page_cursor(2, None), None);
        assert_eq!(workshop_page_cursor(2, Some("*")), None);
        assert_eq!(workshop_page_cursor(2, Some("abc")), Some("abc"));

        assert_eq!(next_workshop_cursor("*", String::new()), None);
        assert_eq!(next_workshop_cursor("*", "*".into()), None);
        assert_eq!(next_workshop_cursor("abc", "abc".into()), None);
        assert_eq!(
            next_workshop_cursor("abc", "def".into()),
            Some("def".into())
        );
    }
}
