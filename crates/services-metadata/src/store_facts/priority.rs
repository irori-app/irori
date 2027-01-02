//! Explicit provider order. Only catalog fields participate in the merge.
use crate::MetadataService;
use irori_core::{ExtraInfo, GameId};
use std::collections::BTreeMap;

#[derive(Default)]
struct Selection {
    fields: ExtraInfo,
    origins: BTreeMap<String, String>,
}
impl Selection {
    fn take(&mut self, source: &str, mut part: ExtraInfo) {
        // Keep independent ratings boards and fill each review provider separately.
        irori_core::age_rating::merge(&mut self.fields.age_ratings, &part.age_ratings);
        self.fields.scores.fill_missing(part.scores);
        if self.fields.score.is_none() {
            self.fields.score = part.score;
        }
        if self.fields.controller_support.is_none() {
            self.fields.controller_support = part.controller_support;
        }
        if self.fields.videos.is_empty() {
            self.fields.videos = part.videos;
        }
        if self.fields.game_modes.is_empty() {
            self.fields.game_modes = part.game_modes;
        }
        macro_rules! text {
            ($($field:ident),*) => {$(
                if self.fields.$field.is_none() && let Some(value)=part.$field.take().filter(|v|!v.trim().is_empty()){
                    self.fields.$field=Some(value);
                    self.origins.insert(stringify!($field).to_owned(),source.to_owned());
                }
            )*}
        }
        macro_rules! list {
            ($($field:ident => $key:literal),*) => {$(
                if self.fields.$field.is_empty() && !part.$field.is_empty(){
                    self.fields.$field=part.$field;
                    self.origins.insert($key.into(),source.into());
                }
            )*}
        }
        if part
            .description
            .as_ref()
            .is_none_or(|s| s.trim().is_empty())
        {
            part.description = part.short_description.take();
        }
        text!(
            description,
            series,
            release_date,
            art_cover,
            art_square,
            art_wide,
            art_background,
            art_logo,
            art_icon
        );
        list!(screenshots=>"screenshots",themes=>"themes",genres=>"genres",developers=>"developer",publishers=>"publisher");
    }
    fn apply(self, info: &mut ExtraInfo) -> BTreeMap<String, String> {
        let f = self.fields;
        if f.description.is_some() {
            info.description = f.description;
            if let Some(s) = self.origins.get("description") {
                info.details_from = Some(s.clone());
                info.short_description = None;
            }
        }
        info.scores.fill_missing(f.scores);
        info.score = info.score.take().or(f.score);
        irori_core::age_rating::merge(&mut info.age_ratings, &f.age_ratings);
        if info.videos.is_empty() {
            info.videos = f.videos;
        }
        if info.game_modes.is_empty() {
            info.game_modes = f.game_modes;
        }
        if info.controller_support.is_none() {
            info.controller_support = f.controller_support;
        }
        info.release_date = f.release_date;
        info.series = f.series;
        info.screenshots = f.screenshots;
        info.themes = f.themes;
        info.genres = f.genres;
        info.developers = f.developers;
        info.publishers = f.publishers;
        info.art_cover = f.art_cover;
        info.art_square = f.art_square;
        info.art_wide = f.art_wide;
        info.art_background = f.art_background;
        info.art_logo = f.art_logo;
        info.art_icon = f.art_icon;
        self.origins
    }
}
impl MetadataService {
    pub(crate) async fn prioritized_metadata(
        &self,
        id: &GameId,
        order: &[&str],
        seed: bool,
    ) -> anyhow::Result<(ExtraInfo, bool)> {
        let game = self
            .game(id)
            .ok_or_else(|| anyhow::anyhow!("Game removed"))?;
        let store = self
            .store(&id.runner)
            .ok_or_else(|| anyhow::anyhow!("Store unavailable"))?;
        let mut info = store.extra_info(&id.app_name).await?;
        if let Some(base) = store.game(&id.app_name) {
            if info.description.is_none() && info.short_description.is_none() {
                info.description = base.description.clone();
            }
            if info.release_date.is_none() {
                info.release_date = base.release_date.clone();
            }
            if info.genres.is_empty() {
                info.genres = base.genres.clone();
            }
            if info.developers.is_empty() {
                info.developers.extend(base.developer.clone());
            }
            if info.publishers.is_empty() {
                info.publishers.extend(base.publisher.clone());
            }
            macro_rules! native {($($field:ident),*)=>{$(if info.$field.is_none(){info.$field=base.$field.clone();})*}}
            native!(
                art_cover,
                art_square,
                art_wide,
                art_background,
                art_logo,
                art_icon
            );
        }
        let mut selected = Selection::default();
        if seed {
            self.store_facts
                .fill_user_applied_gaps(&id.key(), &mut selected.fields);
        }
        let mut pins = ExtraInfo::default();
        let pin = self.settings.game(id).vndb_id;
        if !pin.is_empty()
            && pin != "none"
            && let Some(n) = self.vndb_novel(&game).await?
        {
            irori_extras::vndb::fill_extra(&mut pins, &n);
        }
        self.fill_from_igdb_mode(id, &mut pins, true).await;
        self.fill_from_gamedb_mode(id, &mut pins, true).await;
        self.fill_from_launchbox_pc_mode(id, &mut pins, true).await;
        self.fill_from_lutris_mode(id, &mut pins, true).await;
        selected.take("Pinned", pins);
        for &source in order {
            let mut part = ExtraInfo::default();
            match source {
                "Store" => part = info.clone(),
                "Steam" if id.runner == irori_core::Runner::Steam => part = info.clone(),
                "Steam" => self.fill_from_steam(id, &mut part).await,
                "IGDB" => self.fill_from_igdb_mode(id, &mut part, false).await,
                "GameDB" => self.fill_from_gamedb_mode(id, &mut part, false).await,
                "LaunchBox" => self.fill_from_launchbox_pc_mode(id, &mut part, false).await,
                "Lutris" => self.fill_from_lutris_mode(id, &mut part, false).await,
                "VNDB" if pin.is_empty() => {
                    if let Some(n) = self.vndb_novel(&game).await? {
                        irori_extras::vndb::fill_extra(&mut part, &n);
                        part.art_cover = n.cover.as_ref().map(|i| i.url.clone());
                        selected.take(&n.url(), part);
                        continue;
                    }
                }
                "Wikipedia" if selected.fields.description.is_none() => {
                    if let Some(w) = self.wikipedia_for_game(&game).await? {
                        part.description = Some(w.description);
                        selected.take(&w.url, part);
                    }
                    continue;
                }
                "ScreenScraper" => self.fill_from_screenscraper(id, &mut part),
                "SteamGridDB" => {
                    let needed = irori_extras::steamgrid::NeededArt {
                        cover: selected.fields.art_cover.is_none(),
                        square: selected.fields.art_square.is_none(),
                        wide: selected.fields.art_wide.is_none(),
                        background: selected.fields.art_background.is_none(),
                        logo: selected.fields.art_logo.is_none(),
                        icon: selected.fields.art_icon.is_none(),
                    };
                    if !needed.any() {
                        continue;
                    }
                    self.fill_art_from_steamgrid(id, needed, &mut part).await;
                }
                _ => continue,
            }
            selected.take(source, part);
        }
        let origins = selected.apply(&mut info);
        if seed {
            self.store_facts.fill_extra_gaps(&id.key(), &mut info);
        }
        self.store_facts
            .fill_user_applied_gaps(&id.key(), &mut info);
        let changed = self
            .store_facts
            .learn_attributed(id.key(), &info, Some(origins));
        Ok((info, changed))
    }
}
#[cfg(test)]
mod tests;
