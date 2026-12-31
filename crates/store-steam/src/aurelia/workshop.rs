//! Steam Workshop client adapter backed by the optional Aurelia CLI.

use anyhow::{Context as _, Result};
use irori_settings_schema::OpContext;

use crate::SteamStore;

use super::client::{
    AureliaClient, AureliaWorkshopBrowsePage, AureliaWorkshopItem, AureliaWorkshopStatusItem,
};

impl SteamStore {
    fn require_aurelia_for_workshop(&self) -> Result<AureliaClient> {
        self.aurelia_client()
            .context("Enable Aurelia in Stores > Steam to browse and install Steam Workshop items")
    }

    /// Browse/search Steam Workshop items for a game.
    pub async fn workshop_browse(
        &self,
        app_id: u32,
        search: Option<&str>,
        sort: Option<&str>,
        count: u32,
        cursor: &str,
    ) -> Result<AureliaWorkshopBrowsePage> {
        let client = self.require_aurelia_for_workshop()?;
        self.inspect_aurelia_result(
            client
                .workshop_browse(app_id, search, sort, count, cursor)
                .await,
        )
    }

    /// Fetch detailed metadata for one or more Workshop item IDs.
    pub async fn workshop_info(&self, ids: &[u64]) -> Result<Vec<AureliaWorkshopItem>> {
        let client = self.require_aurelia_for_workshop()?;
        self.inspect_aurelia_result(client.workshop_info(ids).await)
    }

    /// List subscribed Workshop items for a game.
    pub async fn workshop_list(&self, app_id: u32) -> Result<Vec<AureliaWorkshopItem>> {
        let client = self.require_aurelia_for_workshop()?;
        self.inspect_aurelia_result(client.workshop_list(app_id).await)
    }

    /// Download and install Workshop items.
    pub async fn workshop_install(&self, ids: &[u64], ctx: &OpContext) -> Result<()> {
        let client = self.require_aurelia_for_workshop()?;
        self.inspect_aurelia_result(client.workshop_install(ids, ctx).await)
    }

    /// Remove installed Workshop items.
    pub async fn workshop_uninstall(&self, ids: &[u64]) -> Result<Vec<u64>> {
        let client = self.require_aurelia_for_workshop()?;
        self.inspect_aurelia_result(client.workshop_uninstall(ids).await)
    }

    /// Subscribe (and optionally download) Workshop items.
    pub async fn workshop_subscribe(
        &self,
        ids: &[u64],
        install: bool,
        ctx: &OpContext,
    ) -> Result<Vec<u64>> {
        let client = self.require_aurelia_for_workshop()?;
        self.inspect_aurelia_result(client.workshop_subscribe(ids, install, ctx).await)
    }

    /// Unsubscribe from Workshop items.
    pub async fn workshop_unsubscribe(&self, ids: &[u64]) -> Result<Vec<u64>> {
        let client = self.require_aurelia_for_workshop()?;
        self.inspect_aurelia_result(client.workshop_unsubscribe(ids).await)
    }

    /// Check installed vs subscribed Workshop status for a game.
    pub async fn workshop_status(&self, app_id: u32) -> Result<Vec<AureliaWorkshopStatusItem>> {
        let client = self.require_aurelia_for_workshop()?;
        self.inspect_aurelia_result(client.workshop_status(app_id).await)
    }
}
