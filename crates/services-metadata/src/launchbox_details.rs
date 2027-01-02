//! Fill missing `ExtraInfo` fields and fallback `GameInfo` artwork/metadata
//! from ScreenScraper's local index (zero network calls). LaunchBox's own
//! SQLite details and logo/fanart/physical art run through `irori-extras::launchbox`
//! and `launchbox_pc`.

use crate::screenscraper::RomMedia as _;
use irori_core::{ExtraInfo, GameId, GameInfo, GameOverrides};
use parking_lot::RwLockReadGuard;

use crate::MetadataService;
use crate::screenscraper::{ScreenScraperIndex, store as ss_store};

fn is_blank(slot: &Option<String>) -> bool {
    slot.as_deref().is_none_or(|s| s.trim().is_empty())
}

/// Read-locked view of ScreenScraper fallback artwork and metadata, acquired
/// once per `rebuild_library_inner` pass to avoid per-game locking.
pub struct FallbackArt<'a> {
    ss: RwLockReadGuard<'a, Option<ScreenScraperIndex>>,
}

impl FallbackArt<'_> {
    pub fn apply(
        &self,
        key: &str,
        base: &GameInfo,
        override_entry: Option<&GameOverrides>,
        owned: &mut Option<GameInfo>,
    ) {
        let Some(entry) = self.ss.as_ref().and_then(|idx| idx.games.get(key)) else {
            return;
        };
        let cur = owned.as_ref().unwrap_or(base);
        let user_cover = override_entry.is_some_and(|o| {
            o.art_cover.is_some() || o.cleared_art.contains(&irori_core::ArtSlotKind::Cover)
        });
        let user_logo = override_entry.is_some_and(|o| {
            o.art_logo.is_some() || o.cleared_art.contains(&irori_core::ArtSlotKind::Logo)
        });
        let user_bg = override_entry.is_some_and(|o| {
            o.art_background.is_some()
                || o.cleared_art.contains(&irori_core::ArtSlotKind::Background)
        });
        let allow_cover = !user_cover && (is_blank(&cur.art_cover) || entry.art_override);
        let allow_logo = !user_logo && (is_blank(&cur.art_logo) || entry.art_override);
        let allow_bg = !user_bg && (is_blank(&cur.art_background) || entry.art_override);

        if allow_cover
            && let Some(rel) = entry.cover.as_deref()
            && let Some(p) = ss_store::resolve_rel(rel)
        {
            owned.get_or_insert_with(|| base.clone()).art_cover =
                Some(p.to_string_lossy().into_owned());
        }
        if allow_logo
            && let Some(rel) = entry.logo.as_deref()
            && let Some(p) = ss_store::resolve_rel(rel)
        {
            owned.get_or_insert_with(|| base.clone()).art_logo =
                Some(p.to_string_lossy().into_owned());
        }
        if allow_bg
            && let Some(rel) = entry.fanart.as_deref()
            && let Some(p) = ss_store::resolve_rel(rel)
        {
            owned.get_or_insert_with(|| base.clone()).art_background =
                Some(p.to_string_lossy().into_owned());
        }
        let cur = owned.as_ref().unwrap_or(base);
        if is_blank(&cur.description)
            && let Some(syn) = entry.synopsis.as_deref().filter(|s| !s.trim().is_empty())
        {
            owned.get_or_insert_with(|| base.clone()).description = Some(syn.to_owned());
        }
        let cur = owned.as_ref().unwrap_or(base);
        if is_blank(&cur.developer)
            && override_entry.is_none_or(|o| o.developer.is_none())
            && let Some(dev) = entry.developer.as_deref().filter(|s| !s.trim().is_empty())
        {
            owned.get_or_insert_with(|| base.clone()).developer = Some(dev.to_owned());
        }
        let cur = owned.as_ref().unwrap_or(base);
        if is_blank(&cur.publisher)
            && override_entry.is_none_or(|o| o.publisher.is_none())
            && let Some(pub_name) = entry.publisher.as_deref().filter(|s| !s.trim().is_empty())
        {
            owned.get_or_insert_with(|| base.clone()).publisher = Some(pub_name.to_owned());
        }
        let cur = owned.as_ref().unwrap_or(base);
        if cur.genres.is_empty()
            && override_entry.is_none_or(|o| o.genres.is_none())
            && !entry.genres.is_empty()
        {
            owned.get_or_insert_with(|| base.clone()).genres = entry.genres.clone();
        }
        let cur = owned.as_ref().unwrap_or(base);
        if is_blank(&cur.release_date)
            && let Some(date) = entry
                .release_date
                .as_deref()
                .filter(|s| !s.trim().is_empty())
        {
            owned.get_or_insert_with(|| base.clone()).release_date = Some(date.to_owned());
        }
    }
}

impl MetadataService {
    pub fn fallback_art(&self) -> FallbackArt<'_> {
        FallbackArt {
            ss: self.screenscraper.read_index(),
        }
    }

    pub fn seed_launchbox_art(&self, _games: &[std::sync::Arc<GameInfo>]) {}

    pub(crate) fn fill_from_screenscraper(&self, id: &GameId, info: &mut ExtraInfo) {
        let Some(entry) = self.screenscraper_entry(id) else {
            return;
        };
        let mut filled = false;
        for (target, rel) in [
            (&mut info.art_cover, entry.cover.as_ref()),
            (&mut info.art_logo, entry.logo.as_ref()),
            (&mut info.art_background, entry.fanart.as_ref()),
        ] {
            if target.is_none()
                && let Some(file) = rel.and_then(|r| ss_store::resolve_rel(r))
                && file.is_file()
            {
                *target = Some(file.to_string_lossy().into_owned());
                filled = true;
            }
        }
        if is_blank(&info.description)
            && let Some(syn) = entry.synopsis
        {
            info.description = Some(syn);
            filled = true;
        }
        if info.genres.is_empty() && !entry.genres.is_empty() {
            info.genres = entry.genres;
            filled = true;
        }
        if info.release_date.is_none() && entry.release_date.is_some() {
            info.release_date = entry.release_date;
            filled = true;
        }
        if info.developers.is_empty()
            && let Some(dev) = entry.developer
        {
            info.developers = vec![dev];
            filled = true;
        }
        if info.screenshots.is_empty()
            && let Some(rel) = entry.screenshot.as_deref()
            && let Some(p) = ss_store::resolve_rel(rel)
            && p.is_file()
        {
            info.screenshots.push(p.to_string_lossy().into_owned());
            filled = true;
        }
        if info.manual_path.is_none()
            && let Some(rel) = entry.manual.as_deref()
            && let Some(p) = ss_store::resolve_rel(rel)
            && p.is_file()
        {
            info.manual_path = Some(p.to_string_lossy().into_owned());
            filled = true;
        }
        if filled {
            append_source(&mut info.details_from, "ScreenScraper");
        }
    }
}

fn append_source(slot: &mut Option<String>, name: &str) {
    match slot {
        Some(s) if !s.contains(name) => {
            s.push_str(", ");
            s.push_str(name);
        }
        None => *slot = Some(name.into()),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screenscraper::ScreenScraperEntry;
    use irori_core::Runner;
    use parking_lot::RwLock;

    #[test]
    fn fallback_art_populates_metadata_and_respects_user_overrides() {
        crate::tests::isolate_paths();
        let mut idx = ScreenScraperIndex::default();
        idx.games.insert(
            "emulation:mario".into(),
            ScreenScraperEntry {
                cover: Some("emulation/mario/cover.png".into()),
                logo: Some("emulation/mario/logo.png".into()),
                fanart: Some("emulation/mario/fanart.jpg".into()),
                synopsis: Some("Jump across galaxies.".into()),
                developer: Some("Nintendo EAD".into()),
                publisher: Some("Nintendo".into()),
                genres: vec!["Platform".into()],
                release_date: Some("2007-11-01".into()),
                art_override: true,
                ..Default::default()
            },
        );
        let ss_lock = RwLock::new(Some(idx));
        let fa = FallbackArt { ss: ss_lock.read() };
        let base = GameInfo {
            runner: Some(Runner::Emulation),
            app_name: "mario".into(),
            title: "Super Mario Galaxy".into(),
            art_cover: Some("https://launchbox/old-cover.png".into()),
            art_logo: Some("https://launchbox/old-logo.png".into()),
            ..Default::default()
        };
        let user_override = GameOverrides {
            art_cover: Some("/custom/user-cover.png".into()),
            ..Default::default()
        };
        let mut owned = Some(GameInfo {
            art_cover: Some("/custom/user-cover.png".into()),
            ..base.clone()
        });
        fa.apply("emulation:mario", &base, Some(&user_override), &mut owned);
        let out = owned.unwrap();
        assert_eq!(out.art_cover.as_deref(), Some("/custom/user-cover.png"));
        assert!(
            out.art_logo
                .as_deref()
                .unwrap()
                .ends_with("emulation/mario/logo.png")
        );
        assert!(
            out.art_background
                .as_deref()
                .unwrap()
                .ends_with("emulation/mario/fanart.jpg")
        );
        assert_eq!(out.description.as_deref(), Some("Jump across galaxies."));
        assert_eq!(out.developer.as_deref(), Some("Nintendo EAD"));
        assert_eq!(out.publisher.as_deref(), Some("Nintendo"));
        assert_eq!(out.genres, vec!["Platform".to_string()]);
        assert_eq!(out.release_date.as_deref(), Some("2007-11-01"));
    }

    #[test]
    fn fill_from_screenscraper_populates_screenshots_when_file_exists() {
        crate::tests::isolate_paths();
        let b = crate::MetadataService::start_headless(|_, _| vec![]).unwrap();
        let id = GameId::new(Runner::Emulation, "ss_shot_test");
        let rel = "emulation/ss_shot_test/screenshot.jpg";
        let abs = ss_store::resolve_rel(rel).unwrap();
        std::fs::create_dir_all(abs.parent().unwrap()).unwrap();
        std::fs::write(&abs, b"fakejpg").unwrap();

        let entry = ScreenScraperEntry {
            screenshot: Some(rel.into()),
            synopsis: Some("Test synopsis".into()),
            ..Default::default()
        };
        b.rt.block_on(b.screenscraper_save_entry(&id, entry))
            .unwrap();
        let mut info = ExtraInfo::default();
        b.fill_from_screenscraper(&id, &mut info);
        assert_eq!(info.screenshots, vec![abs.to_string_lossy().into_owned()]);
        assert_eq!(info.description.as_deref(), Some("Test synopsis"));

        let _ = std::fs::remove_file(&abs);
        let _ = std::fs::remove_dir(abs.parent().unwrap());
    }
}
