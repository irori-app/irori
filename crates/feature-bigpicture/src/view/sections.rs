//! Page data is requested by navigation, independently of frame rendering.
use irori_services_backups::BackupsServiceExt as _;
use irori_services_discover::DiscoverServiceExt as _;
use irori_services_mods::ModsServiceExt as _;
use std::sync::Arc;

use gpui_kit::{App, Context};
use irori_core::{GameId, GameInfo};
use irori_services::Backend;
use irori_ui::{backend, models};
use irori_ui_bigpicture::page_loads::{Loads, Section, Status};

use super::page::PageExtras;
use super::{BigPictureView, GamePage, PageView, page};
fn resolve_hltb(wiki_hours: Option<[f32; 3]>, fallback: Option<u32>) -> Option<page::HltbSummary> {
    wiki_hours
        .and_then(page::HltbSummary::from_durations)
        .or_else(|| {
            fallback
                .filter(|&h| h > 0)
                .and_then(|h| page::HltbSummary::from_hours(h, 0, 0))
        })
}

fn filter_compat(
    protondb: Option<&'static str>,
    steam_deck: Option<&'static str>,
) -> page::CachedCompat {
    page::CachedCompat {
        protondb: protondb.filter(|l| !matches!(*l, "Pending" | "Unknown")),
        steam_deck: steam_deck.filter(|l| *l != "Unknown"),
    }
}

async fn read_section(
    b: Backend,
    game: Arc<GameInfo>,
    section: Section,
    path: Option<String>,
    lang: String,
) -> anyhow::Result<PageExtras> {
    let id = game.id();
    let mut out = PageExtras::default();
    match section {
        Section::Summary => {
            let offer = b.first_launch_offer(&id).await;
            out.needs_prepare = offer.should_prompt;
            out.matched_bundled = offer
                .matched_bundled
                .into_iter()
                .map(|r| r.rel_path)
                .collect();
            let (mods_id, service) = (id.clone(), b.clone());
            out.mods = b
                .spawn_blocking(move || service.game_mods_summary(&mods_id))
                .await?;
            out.achievements = b.achievement_index().await.games.get(&id.key()).cloned();
            let wiki = b.cached_wiki_info(&game).await;
            out.compat = b
                .cached_compat(&game)
                .await
                .flatten()
                .or_else(|| wiki.as_ref().and_then(|w| w.steam.clone()))
                .map(|c| {
                    filter_compat(
                        c.protondb.map(|t| t.label()),
                        c.steam_deck.map(|d| d.label()),
                    )
                });
            out.hltb = resolve_hltb(
                wiki.as_ref()
                    .and_then(|w| w.howlongtobeat.as_ref())
                    .map(|h| h.durations()),
                b.hltb_times().hours.get(&id.key()).copied(),
            );
        }
        Section::Details => {
            irori_core::activity_metrics::count(|c| &c.metadata);
            let info = async {
                if let Some(extra) = &game.extra {
                    return Ok(extra.clone());
                }
                b.extra_info(&id).await
            };
            let (extra, wiki) = tokio::join!(info, b.wiki_info(&game));
            if extra.is_err() && wiki.is_err() && game.extra.is_none() {
                anyhow::bail!("no detail source available");
            }
            out.extra = extra.ok();
            if let Ok(w) = wiki {
                out.hltb = w
                    .howlongtobeat
                    .as_ref()
                    .and_then(|h| page::HltbSummary::from_durations(h.durations()));
                out.compat = w.steam.as_ref().map(|c| {
                    filter_compat(
                        c.protondb.map(|t| t.label()),
                        c.steam_deck.map(|d| d.label()),
                    )
                });
            }
        }
        Section::Related => {
            let (catalog, user) = (b.library(), b.userdata.snapshot());
            out.related = b
                .spawn_blocking(move || {
                    let genres = if catalog.store_tags(&game).is_empty() {
                        game.extra.as_ref().map_or(&[][..], |e| e.genres.as_slice())
                    } else {
                        &[]
                    };
                    irori_services::related::related_games(&game, genres, &catalog, &user, 6)
                })
                .await?;
        }
        Section::News => {
            irori_core::activity_metrics::count(|c| &c.metadata);
            out.news = b.news_for_game(&game, false).await?;
        }
        Section::Achievements => {
            out.achievement_list = Some(match b.published_achievements(&id, &lang) {
                Some(list) => list,
                None => b.achievements(&id, &lang).await?,
            });
            out.achievements = b.cached_achievement_index().games.get(&id.key()).cloned();
        }
        Section::Backups => {
            let installed = b.ludusavi().await.is_some();
            out.ludusavi_installed = Some(installed);
            if installed {
                out.ludusavi_backups = Some(b.ludusavi_backups(&id).await?);
            }
        }
        Section::Wine => out.wine_builds = b.wine_installations().await,
        Section::Controller => {
            let read = b.clone();
            out.sc_controller = b
                .spawn_blocking(move || read.sc_controller_status())
                .await?;
        }
        Section::Tracks => {
            if let Some(p) = path {
                out.theme_tracks = irori_ui::media_picker::probe_slot(
                    b,
                    irori_ui::media_picker::MediaKind::Audio,
                    p.into(),
                )
                .await
                .2;
            }
        }
    }
    Ok(out)
}

impl GamePage {
    pub(super) fn visible_section(&self) -> Option<Section> {
        Section::visible(
            self.view,
            self.hero_tab,
            self.opt_tab,
            self.zone,
            self.loads.expanded,
        )
    }

    pub(super) fn has_achievement_card(&self, cx: &App) -> bool {
        self.extras
            .achievement_list
            .as_ref()
            .is_some_and(|l| !l.is_empty())
            || self
                .extras
                .achievements
                .as_ref()
                .is_some_and(|a| a.total > 0)
            || irori_ui_bigpicture::page_loads::achievement_source(
                &self.id,
                models(cx).settings.read(cx).app.file_achievements,
            )
    }

    pub(super) fn live_progress(&mut self, cx: &App) {
        let b = backend(cx);
        self.loads.invalidate(Section::Achievements);
        self.extras.achievements = b
            .cached_achievement_index()
            .games
            .get(&self.id.key())
            .cloned();
        self.extras.achievement_list =
            b.published_achievements(&self.id, &b.settings.app().ui_language);
        self.ach_list_rev = self.ach_list_rev.wrapping_add(1);
        self.sync_ach_cache();
    }

    fn apply_section(&mut self, kind: Section, data: PageExtras, revision: u64) {
        let e = &mut self.extras;
        match kind {
            Section::Summary => {
                e.mods = data.mods;
                e.matched_bundled = data.matched_bundled;
                e.needs_prepare = data.needs_prepare;
                e.compat = e.compat.or(data.compat);
                e.hltb = e.hltb.or(data.hltb);
                if self.achievement_revision == revision && e.achievement_list.is_none() {
                    e.achievements = data.achievements;
                }
            }
            Section::Details => {
                if data.extra.is_some() {
                    e.extra = data.extra;
                }
                e.hltb = data.hltb.or(e.hltb);
                e.compat = data.compat.or(e.compat);
            }
            Section::News => e.news = data.news,
            Section::Related => {
                e.related = data.related;
                self.related_ix = self.related_ix.min(e.related.len().saturating_sub(1));
            }
            Section::Achievements if self.achievement_revision == revision => {
                e.achievement_list = data.achievement_list;
                e.achievements = data.achievements;
                self.ach_list_rev = self.ach_list_rev.wrapping_add(1);
                self.sync_ach_cache();
            }
            Section::Backups if !self.ludusavi_busy => {
                e.ludusavi_installed = data.ludusavi_installed;
                e.ludusavi_backups = data.ludusavi_backups;
            }
            Section::Wine => e.wine_builds = data.wine_builds,
            Section::Controller => e.sc_controller = data.sc_controller,
            Section::Tracks => e.theme_tracks = data.theme_tracks,
            _ => {}
        }
    }
}

impl BigPictureView {
    pub(super) fn sync_page_sections(&mut self, cx: &mut Context<Self>) {
        let Some(p) = &mut self.page else {
            return;
        };
        if self.hidden {
            p.loads.select(None);
            return;
        }
        if !p.loads.current(cx) {
            p.loads = Loads::new(&p.id, cx);
            p.refreshing_details = false;
            p.extras = PageExtras::default();
            p.extras.theme_tracks_path = models(cx)
                .library
                .read(cx)
                .preview_media(&p.id)
                .1
                .map(str::to_owned);
            p.ach_list_rev = p.ach_list_rev.wrapping_add(1);
            p.sync_ach_cache();
            if p.hero_tab == super::HeroTab::News && !models(cx).settings.read(cx).app.news {
                p.select_hero_tab(super::HeroTab::Overview, false);
                p.view = PageView::Hero;
            }
        }
        let visible = p.visible_section();
        p.loads.select(visible);
        let revision = p.achievement_revision;
        let kinds = [Some(Section::Summary), visible];
        for kind in kinds.into_iter().flatten() {
            let lib = models(cx).library.read(cx);
            let already_available = match kind {
                Section::News => p.extras.news.is_some(),
                Section::Backups => p.extras.ludusavi_backups.is_some() || p.ludusavi_busy,
                Section::Achievements => {
                    p.extras.achievement_list.is_some() && p.loads.status(kind).is_none()
                }
                Section::Tracks => {
                    p.extras.theme_tracks_path.is_none() || !p.extras.theme_tracks.is_empty()
                }
                _ => false,
            };
            if already_available {
                continue;
            }
            let rev = match kind {
                Section::Related => lib.snapshot.revision,
                Section::Achievements => revision,
                Section::Details => lib.extra_revision(&p.id),
                _ => 0,
            };
            let Some(game) = lib.snapshot.get(&p.id) else {
                return;
            };
            let Some(ticket) = p.loads.begin(kind, rev) else {
                continue;
            };
            let b = backend(cx);
            let lang = b.settings.app().ui_language.clone();
            let game = if matches!(kind, Section::Related | Section::Details)
                && let Some(extra) = &p.extras.extra
            {
                let mut enriched = (**game).clone();
                if enriched.developer.is_none() {
                    enriched.developer = extra.developers.first().cloned();
                }
                enriched.extra = Some(extra.clone());
                Arc::new(enriched)
            } else {
                game.clone()
            };
            let task = Loads::fetch(
                ticket,
                read_section(b, game, kind, p.extras.theme_tracks_path.clone(), lang),
                |view: &mut Self| view.page.as_mut().map(|p| &mut p.loads),
                move |view, data, _| {
                    if let Some(p) = &mut view.page {
                        p.apply_section(kind, data, revision);
                    }
                },
                cx,
            );
            p.loads.attach(kind, task);
        }
    }

    pub(crate) fn reload_page_theme_tracks(
        &mut self,
        id: &GameId,
        path: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if let Some(p) = self.page.as_mut().filter(|p| &p.id == id) {
            p.loads.invalidate(Section::Tracks);
            p.extras.theme_tracks.clear();
            p.extras.theme_tracks_path = path;
            self.sync_page_sections(cx);
        }
    }

    pub(super) fn retry_section(&mut self, cx: &mut Context<Self>) -> bool {
        if let Some(p) = &mut self.page
            && let Some(section) = p.visible_section()
            && p.loads.status(section) == Some(Status::Failed)
        {
            p.loads.invalidate(section);
            self.sync_page_sections(cx);
            cx.notify();
            return true;
        }
        false
    }
}
