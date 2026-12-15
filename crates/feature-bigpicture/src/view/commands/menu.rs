//! Quick menu items, RomM sync, and asynchronous Game Page extras loader.

use std::sync::Arc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::{App, Context, Task, Window};
use irori_core::{GameId, GameInfo};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;

use super::super::{BigPictureView, Overlay, page};
use crate::model::{MenuItem, menu_items};

impl BigPictureView {
    pub(crate) fn menu(&self, cx: &App) -> Vec<MenuItem> {
        let m = models(cx);
        let dl = m.downloads.read(cx);
        let queue = &dl.queue;
        let web = &dl.web;
        let active = !queue.active.is_empty() || !web.active.is_empty();
        let web_paused = web.paused
            || (!web.active.is_empty()
                && web
                    .active
                    .iter()
                    .all(|w| w.state == irori_services::WebDownloadState::Paused));
        let paused = match (!queue.active.is_empty(), !web.active.is_empty()) {
            (true, true) => queue.paused && web_paused,
            (true, false) => queue.paused,
            (false, true) => web_paused,
            (false, false) => false,
        };
        let app = &m.settings.read(cx).app;
        let scale = (!app.ui.big_picture_scale_auto).then_some(app.ui.big_picture_scale);
        menu_items(
            active,
            paused,
            irori_ui::hooks::romm_configured(cx),
            scale,
            self.look.layout(),
            app.big_picture.sounds,
            &self.power,
        )
    }

    pub(crate) fn activate_menu_item(
        &mut self,
        item: MenuItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = irori_ui::backend(cx);
        match item {
            MenuItem::PauseDownloads | MenuItem::ResumeDownloads => {
                let pause = item == MenuItem::PauseDownloads;
                let task = irori_ui::run(cx, async move {
                    if pause {
                        b.pause_all_downloads();
                    } else {
                        b.resume_all_downloads();
                    }
                    Ok(())
                });
                cx.spawn_in(window, async move |_, cx| {
                    if let Err(e) = task.await {
                        let _ = cx.update(|window, cx| {
                            window.push_notification(
                                Notification::error(format!("{e:#}"))
                                    .title(t("bigpicture.error.downloads")),
                                cx,
                            )
                        });
                    }
                })
                .detach();
            }
            MenuItem::InterfaceSize(_) => {
                self.open_picker(
                    super::super::picker::PickerKind::QuickChoice {
                        row: super::super::picker::QuickChoiceRow::InterfaceSize,
                    },
                    cx,
                );
            }
            MenuItem::Layout(_) => {
                self.open_picker(
                    super::super::picker::PickerKind::QuickChoice {
                        row: super::super::picker::QuickChoiceRow::Layout,
                    },
                    cx,
                );
            }
            MenuItem::Sounds(_) => {
                self.open_picker(
                    super::super::picker::PickerKind::QuickChoice {
                        row: super::super::picker::QuickChoiceRow::NavSounds,
                    },
                    cx,
                );
            }
            MenuItem::Themes => self.open_editor(window, cx),
            MenuItem::ToggleFullscreen => window.toggle_fullscreen(),
            MenuItem::SetUpEmulation => {
                self.overlay = None;
                crate::exit_big_picture(cx);
                irori_ui::hooks::open_emulation_setup(window, cx);
            }
            MenuItem::SyncRomm => self.sync_romm(window, cx),
            MenuItem::ExitBigPicture => {
                self.overlay = None;
                crate::exit_big_picture(cx);
            }
            MenuItem::SoundOutput => self.open_audio_output_picker(window, cx),
            MenuItem::QuitIrori => cx.quit(),
            MenuItem::Power(action) => self.overlay = Some(Overlay::Power { action, choice: 0 }),
        }
        cx.notify();
    }

    /// Run an on-demand RomM library sync and report completion or error via a
    /// Big Picture notification without leaving Game Mode.
    pub(crate) fn sync_romm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.syncing_romm {
            return;
        }
        let Some(task) = irori_ui::hooks::sync_romm(cx) else {
            return;
        };
        self.syncing_romm = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.syncing_romm = false;
                match result {
                    Ok(summary) => {
                        let msg = if summary.games == 1 {
                            t("bigpicture.romm.sync_done_one")
                        } else {
                            t_args(
                                "bigpicture.romm.sync_done_other",
                                &[("count", &summary.games.to_string())],
                            )
                        };
                        window.push_notification(Notification::success(msg), cx);
                    }
                    Err(e) => {
                        window.push_notification(
                            Notification::error(format!("{e:#}"))
                                .title(t("bigpicture.romm.sync_failed")),
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Load cached compat, HLTB milestones, achievements, mods, Wine builds,
    /// Ludusavi availability, and then asynchronously enrich with store
    /// `extra_info`, full `wiki_info` (all 3 HLTB milestones), Steam News, and
    /// Ludusavi backup snapshots off the UI thread.
    pub(crate) fn load_page_extras(
        id: GameId,
        game: Option<Arc<GameInfo>>,
        related: Vec<irori_services::related::Related>,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        let b = irori_ui::backend(cx);
        let news_enabled = models(cx).settings.read(cx).app.news;
        let lang = irori_ui::i18n::language().to_string();
        let (key, read_id) = (id.key(), id.clone());
        let b_fast = b.clone();
        let game_fast = game.clone();
        let key_fast = key.clone();
        let read_id_fast = read_id.clone();

        let fast_task = irori_ui::run(cx, async move {
            let wiki = match game_fast.as_ref() {
                Some(g) => b_fast.cached_wiki_info(g).await,
                None => None,
            };
            let compat = match game_fast.as_ref() {
                Some(g) => b_fast
                    .cached_compat(g)
                    .await
                    .flatten()
                    .or_else(|| wiki.as_ref().and_then(|w| w.steam.clone()))
                    .map(|c| page::CachedCompat {
                        protondb: c
                            .protondb
                            .map(|t| t.label())
                            .filter(|l| !matches!(*l, "Pending" | "Unknown")),
                        steam_deck: c.steam_deck.map(|d| d.label()).filter(|l| *l != "Unknown"),
                    }),
                None => None,
            };
            let achievements = b_fast
                .achievement_index()
                .await
                .games
                .get(&key_fast)
                .cloned();
            let achievement_list = b_fast.achievements(&read_id_fast, &lang).await.ok();
            let mods_id = read_id_fast.clone();
            let prep_id = read_id_fast.clone();
            let b_mods = b_fast.clone();
            let mods = b_fast
                .spawn_blocking(move || b_mods.game_mods_summary(&mods_id))
                .await
                .unwrap_or_default();
            let offer = b_fast.first_launch_offer(&prep_id).await;
            let needs_prepare = offer.should_prompt;
            let matched_bundled = offer
                .matched_bundled
                .into_iter()
                .map(|r| r.rel_path)
                .collect();
            let hltb_fallback = b_fast.hltb_times().hours.get(&key_fast).copied();
            let hltb = wiki
                .as_ref()
                .and_then(|w| w.howlongtobeat.as_ref())
                .and_then(|h| {
                    page::HltbSummary::from_hours(h.main_story, h.main_extra, h.completionist)
                })
                .or_else(|| {
                    hltb_fallback
                        .filter(|&h| h > 0)
                        .and_then(|h| page::HltbSummary::from_hours(h, 0, 0))
                });
            let had_wiki = wiki.is_some();
            let (wine_builds, ludusavi_opt) =
                futures::future::join(b_fast.wine_installations(), b_fast.ludusavi()).await;
            let ludusavi_installed = Some(ludusavi_opt.is_some());
            Ok((
                page::PageExtras {
                    compat,
                    extra: game_fast.as_ref().and_then(|g| g.extra.clone()),
                    achievements,
                    achievement_list,
                    hltb,
                    news: None,
                    related,
                    mods,
                    needs_prepare,
                    matched_bundled,
                    wine_builds,
                    ludusavi_installed,
                    ludusavi_backups: None,
                },
                had_wiki,
                ludusavi_opt.is_some(),
            ))
        });

        let b_extra = b.clone();
        let extra_id = read_id.clone();
        let extra_task = irori_ui::run(cx, async move {
            let res = if b_extra.store(extra_id.runner).is_some() {
                b_extra.extra_info(&extra_id).await.ok()
            } else {
                None
            };
            Ok(res)
        });

        let b_wiki = b.clone();
        let game_wiki = game.clone();
        let wiki_task = irori_ui::run(cx, async move {
            let res = match game_wiki.as_ref() {
                Some(g) => b_wiki.wiki_info(g).await.ok(),
                None => None,
            };
            Ok(res)
        });

        let b_news = b.clone();
        let game_news = game.clone();
        let news_task = irori_ui::run(cx, async move {
            let res = if !news_enabled {
                None
            } else {
                match game_news.as_ref() {
                    Some(g) => b_news.news_for_game(g, false).await.ok().flatten(),
                    None => None,
                }
            };
            Ok(res)
        });

        let b_backups = b.clone();
        let backups_id = read_id;
        let backups_task = irori_ui::run(cx, async move {
            let res = if b_backups.ludusavi().await.is_some() {
                b_backups.ludusavi_backups(&backups_id).await.ok()
            } else {
                None
            };
            Ok(res)
        });

        cx.spawn(async move |this, cx| {
            if let Ok((extras, _had_wiki, _has_ludu)) = fast_task.await {
                let _ = this.update(cx, |this, cx| {
                    if let Some(page) = &mut this.page
                        && page.id == id
                    {
                        page.set_extras(extras);
                        cx.notify();
                    }
                });
            }

            let id_extra = id.clone();
            let this_extra = this.clone();
            let mut cx_extra = cx.clone();
            let apply_extra = async move {
                if let Ok(Some(e)) = extra_task.await {
                    let _ = this_extra.update(&mut cx_extra, |this, cx| {
                        let recomputed_related =
                            if this.page.as_ref().is_some_and(|p| p.id == id_extra) {
                                let lib = models(cx).library.read(cx);
                                game.as_ref().map(|g| {
                                    let mut enriched = (**g).clone();
                                    if enriched.developer.is_none()
                                        && let Some(dev) = e.developers.first()
                                    {
                                        enriched.developer = Some(dev.clone());
                                    }
                                    enriched.extra = Some(e.clone());
                                    irori_services::related::related_games(
                                        &enriched,
                                        &[],
                                        &lib.snapshot,
                                        &lib.user,
                                        6,
                                    )
                                })
                            } else {
                                None
                            };
                        if let Some(page) = &mut this.page
                            && page.id == id_extra
                        {
                            page.extras.extra = Some(e);
                            if let Some(rel) = recomputed_related {
                                page.extras.related = rel;
                            }
                            cx.notify();
                        }
                    });
                }
            };

            let id_wiki = id.clone();
            let this_wiki = this.clone();
            let mut cx_wiki = cx.clone();
            let apply_wiki = async move {
                if let Ok(Some(w)) = wiki_task.await {
                    let _ = this_wiki.update(&mut cx_wiki, |this, cx| {
                        if let Some(page) = &mut this.page
                            && page.id == id_wiki
                        {
                            if let Some(h) = w.howlongtobeat.as_ref().and_then(|h| {
                                page::HltbSummary::from_hours(
                                    h.main_story,
                                    h.main_extra,
                                    h.completionist,
                                )
                            }) {
                                page.extras.hltb = Some(h);
                            }
                            if page.extras.compat.is_none()
                                && let Some(c) = w.steam.as_ref()
                            {
                                page.extras.compat = Some(page::CachedCompat {
                                    protondb: c
                                        .protondb
                                        .map(|t| t.label())
                                        .filter(|l| !matches!(*l, "Pending" | "Unknown")),
                                    steam_deck: c
                                        .steam_deck
                                        .map(|d| d.label())
                                        .filter(|l| *l != "Unknown"),
                                });
                            }
                            cx.notify();
                        }
                    });
                }
            };

            let id_news = id.clone();
            let this_news = this.clone();
            let mut cx_news = cx.clone();
            let apply_news = async move {
                if let Ok(Some(n)) = news_task.await {
                    let _ = this_news.update(&mut cx_news, |this, cx| {
                        if let Some(page) = &mut this.page
                            && page.id == id_news
                        {
                            page.extras.news = Some(n);
                            cx.notify();
                        }
                    });
                }
            };

            let id_backups = id;
            let this_backups = this;
            let mut cx_backups = cx.clone();
            let apply_backups = async move {
                if let Ok(Some(bk)) = backups_task.await {
                    let _ = this_backups.update(&mut cx_backups, |this, cx| {
                        if let Some(page) = &mut this.page
                            && page.id == id_backups
                        {
                            page.extras.ludusavi_backups = Some(bk);
                            cx.notify();
                        }
                    });
                }
            };

            futures::future::join4(apply_extra, apply_wiki, apply_news, apply_backups).await;
        })
    }
}
