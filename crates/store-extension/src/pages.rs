//! Streaming refresh of extension-owned catalogs. No extra task, disk
//! checkpoint or cursor persists past a refresh. A bad page aborts the batch.

use std::collections::HashSet;

use anyhow::{Context as _, Result, ensure};
use irori_core::CancellationToken;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{ExtensionStoreAdapter, records::ExtensionGameRecord};

const MAX_PAGES: usize = 64;
const MAX_GAMES: usize = 50_000;
const MAX_PAGE_BYTES: usize = 32 * 1024 * 1024;
const MAX_CURSOR_BYTES: usize = 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Page {
    games: Vec<ExtensionGameRecord>,
    next_cursor: Option<String>,
}

// The RPC limit applies separately to each response. Count cumulative bytes of
// the compact JSON envelopes without retaining a duplicate serialized catalog.
struct Budget(usize);
impl std::io::Write for Budget {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0 = self
            .0
            .checked_sub(bytes.len())
            .ok_or(std::io::ErrorKind::FileTooLarge)?;
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

struct Catalog {
    games: Vec<ExtensionGameRecord>,
    ids: HashSet<String>,
    cursors: HashSet<String>,
    remaining: Budget,
}

impl Catalog {
    fn empty() -> Self {
        Self {
            games: vec![],
            ids: HashSet::new(),
            cursors: HashSet::new(),
            remaining: Budget(MAX_PAGE_BYTES),
        }
    }

    fn extend(&mut self, value: Value) -> Result<Option<String>> {
        // Keep the original array/null contract and avoid any counting pass for
        // one-shot imports, already bounded by the single worker frame limit.
        if self.cursors.is_empty() && (value.is_null() || value.is_array()) {
            if !value.is_null() {
                self.games =
                    serde_json::from_value(value).context("invalid store.games catalog")?;
            }
            return Ok(None);
        }
        serde_json::to_writer(&mut self.remaining, &value)
            .context("store.games import exceeds byte limit")?;
        let page: Page = serde_json::from_value(value)
            .map_err(|_| anyhow::anyhow!("invalid store.games page"))?;
        ensure!(
            page.games.len() <= MAX_GAMES.saturating_sub(self.games.len()),
            "too many store.games records"
        );
        for game in page.games {
            ensure!(
                !game.app_name.trim().is_empty()
                    && game.app_name.len() <= 256
                    && !game.app_name.chars().any(char::is_control)
                    && !game.title.trim().is_empty()
                    && game.title.len() <= 1024
                    && !game.title.chars().any(char::is_control)
                    && game.platforms.len() <= 32
                    && game.genres.len() <= 128,
                "invalid store.games record"
            );
            ensure!(
                self.ids.insert(game.app_name.clone()),
                "duplicate store.games ID"
            );
            self.games.push(game);
        }
        if let Some(cursor) = &page.next_cursor {
            ensure!(
                self.cursors.len() < MAX_PAGES.saturating_sub(1),
                "too many store.games pages"
            );
            ensure!(
                !cursor.trim().is_empty()
                    && cursor.len() <= MAX_CURSOR_BYTES
                    && !cursor.chars().any(char::is_control)
                    && self.cursors.insert(cursor.clone()),
                "invalid or repeated store.games cursor"
            );
        }
        Ok(page.next_cursor)
    }
}

impl ExtensionStoreAdapter {
    pub(crate) async fn import_games(
        &self,
        full: bool,
        cancel: CancellationToken,
    ) -> Result<Vec<ExtensionGameRecord>> {
        let mut catalog = Catalog::empty();
        let mut input = json!({"full":full,"slot_id":self.slot_id});
        loop {
            let value = self
                .invoke_hook("store.games", input.clone(), cancel.clone())
                .await?;
            let Some(cursor) = catalog.extend(value)? else {
                return Ok(catalog.games);
            };
            input["cursor"] = cursor.into();
        }
    }
}

#[cfg(test)]
#[path = "pages_tests.rs"]
mod tests;
