//! Steam Workshop and Aurelia anti-VAC launch notice backend helpers.

use std::collections::HashMap;

use anyhow::{Context as _, Result};
use irori_core::{Event, GameId, Runner};
use irori_mods::ModSort;
use irori_mods::workshop::{self, WorkshopItem, WorkshopStatusItem};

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

impl Backend {
    /// Whether the game supports Steam Workshop browsing/subscribing through
    /// the optional Aurelia backend right now (non-blocking, safe on UI thread).
    pub fn supports_steam_workshop(&self, id: &GameId, extra_has_workshop: bool) -> bool {
        if id.runner != Runner::Steam {
            return false;
        }
        let app = self.settings.app();
        if !app.steam_use_aurelia || !self.store_manages_installs(Runner::Steam) {
            return false;
        }
        if extra_has_workshop {
            return true;
        }
        self.game(id)
            .is_some_and(|g| g.has_workshop || g.extra.as_ref().is_some_and(|e| e.has_workshop))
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
            .context("Enable Aurelia in Stores > Steam to browse Steam Workshop")?;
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
            .context("Enable Aurelia in Stores > Steam to manage Steam Workshop items")?;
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
            .context("Enable Aurelia in Stores > Steam to install Steam Workshop items")?;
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
            .context("Enable Aurelia in Stores > Steam to manage Steam Workshop items")?;
        workshop::unsubscribe(&bin, published_file_id).await?;
        self.bus.emit(Event::ModsChanged(id.clone()));
        Ok(())
    }
}
