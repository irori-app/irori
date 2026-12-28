//! Sorting a Bethesda game's plugins with LOOT ([`irori_mods::loot`]).

use std::collections::HashMap;

use anyhow::{Context as _, Result};
use irori_core::GameId;
use irori_mods::{ModLibrary, ModList, bethesda, layout, loot};

use super::store_edition;
use crate::Svc;

impl Svc<'_> {
    /// Sort the enabled mods' plugins as LOOT would and keep that load
    /// order. The mods' own order (which files win) stays. Returns the
    /// number of plugins sorted.
    pub async fn sort_plugins(&self, id: &GameId) -> Result<usize> {
        let (_, game_dir) = self.mod_game_idle(id)?;
        let places = self
            .bethesda_places(id, &game_dir)
            .context("the game's Wine prefix was not found")?;
        let edition = store_edition(id);
        let lib = ModLibrary::for_game(id);
        let dir = game_dir.clone();
        let game = self
            .spawn_blocking(move || bethesda::detect(&dir))
            .await?
            .context("LOOT sorts Bethesda games only")?;
        let lists = loot::masterlist(
            &irori_core_io::http::client(),
            game,
            &lib.root().join("loot"),
        )
        .await?;
        let sorted = self
            .spawn_blocking(move || -> Result<Vec<String>> {
                let data = layout::data_dir(&game_dir).unwrap_or_else(|| "Data".into());
                let list = lib.load()?;
                let mut plugins = Vec::new();
                for m in list.mods.iter().filter(|m| m.enabled) {
                    let files = lib.files_dir(&m.id)?;
                    let index = lib.index(&m.id)?;
                    for name in bethesda::mod_plugins(std::slice::from_ref(&index), &data) {
                        if let Some(rel) = index.iter().find(|f| {
                            f.rsplit_once('/').is_some_and(|(dir, n)| {
                                dir.eq_ignore_ascii_case(&data) && n == name
                            })
                        }) {
                            plugins.push(files.join(rel));
                        }
                    }
                }
                loot::sort(
                    game,
                    &game_dir,
                    &game_dir.join(&data),
                    &places,
                    edition,
                    &plugins,
                    &lists,
                )
            })
            .await??;
        let count = sorted.len();
        self.edit_mods(id, |list| {
            let changed = list.plugin_order != sorted;
            list.plugin_order = sorted;
            changed
        })
        .await?;
        Ok(count)
    }

    /// Load plugins in the mods' order again.
    pub async fn reset_plugin_order(&self, id: &GameId) -> Result<()> {
        self.edit_mods(id, |list| {
            !std::mem::take(&mut list.plugin_order).is_empty()
        })
        .await
    }
}

/// Where each enabled mod's plugins load among the mods' plugins: the first
/// and the last place, counted from 1. Mods without plugins are left out.
pub(super) fn plugin_numbers(
    lib: &ModLibrary,
    list: &ModList,
    data: &str,
) -> Result<HashMap<String, (usize, usize)>> {
    let mut indexes = Vec::new();
    for m in list.mods.iter().filter(|m| m.enabled) {
        indexes.push((m.id.clone(), lib.index(&m.id)?));
    }
    let files: Vec<Vec<String>> = indexes.iter().map(|(_, f)| f.clone()).collect();
    let order = loot::in_sorted_order(bethesda::mod_plugins(&files, data), &list.plugin_order);
    let mut out = HashMap::new();
    for (id, files) in indexes {
        let places: Vec<usize> = bethesda::mod_plugins(&[files], data)
            .iter()
            .filter_map(|p| order.iter().position(|o| o.eq_ignore_ascii_case(p)))
            .collect();
        if let (Some(first), Some(last)) = (places.iter().min(), places.iter().max()) {
            out.insert(id, (first + 1, last + 1));
        }
    }
    Ok(out)
}

impl Svc<'_> {
    /// Move the mods so they follow the load order of their plugins. This
    /// changes which mod wins when two provide the same file; mods without
    /// plugins keep their places.
    pub async fn align_mods_to_plugins(&self, id: &GameId) -> Result<()> {
        let (_, game_dir) = self.mod_game_idle(id)?;
        let lib = ModLibrary::for_game(id);
        let order = self
            .spawn_blocking(move || -> Result<Vec<String>> {
                let data = layout::data_dir(&game_dir).unwrap_or_else(|| "Data".into());
                let list = lib.load()?;
                let numbers = plugin_numbers(&lib, &list, &data)?;
                let mods: Vec<(String, Option<usize>)> = list
                    .mods
                    .iter()
                    .map(|m| (m.id.clone(), numbers.get(&m.id).map(|n| n.0)))
                    .collect();
                Ok(loot::mods_by_plugin_position(&mods))
            })
            .await??;
        self.reorder_mods(id, order).await
    }
}
