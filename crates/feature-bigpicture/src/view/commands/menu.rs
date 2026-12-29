//! Quick menu items, RomM sync, and asynchronous Game Page extras loader.

use irori_services_backups::BackupsServiceExt as _;
use irori_services_discover::DiscoverServiceExt as _;
use irori_services_mods::ModsServiceExt as _;
use std::sync::Arc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::{App, Context, Task, Window};
use irori_core::{GameId, GameInfo};
use irori_ui::i18n::{t, t_args};
use irori_ui::models;

use super::super::{BigPictureView, Overlay, PickerKind, page};
use crate::model::{MenuItem, menu_items};
use irori_ui_bigpicture::types::QuickChoiceRow;

async fn load_sc_controller_status(
    b: irori_services::Backend,
) -> irori_services::sc_controller::ScControllerStatus {
    let b_scc = b.clone();
    b.spawn_blocking(move || b_scc.sc_controller_status())
        .await
        .unwrap_or_default()
}

fn resolve_hltb(
    wiki_hours: Option<[f32; 3]>,
    fallback_minutes: Option<[u32; 3]>,
) -> Option<page::HltbSummary> {
    wiki_hours
        .and_then(page::HltbSummary::from_durations)
        .or_else(|| {
            fallback_minutes
                .and_then(|m| page::HltbSummary::from_durations(m.map(|v| v as f32 / 60.)))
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

async fn apply_opt<T>(
    task: irori_ui::BackendTask<anyhow::Result<Option<T>>>,
    id: GameId,
    this: gpui_kit::WeakEntity<BigPictureView>,
    mut cx: gpui_kit::AsyncApp,
    f: impl FnOnce(&mut BigPictureView, T, &mut Context<BigPictureView>),
) {
    if let Ok(Some(val)) = task.await {
        let _ = this.update(&mut cx, move |this, cx| {
            if this.page.as_ref().is_some_and(|p| p.id == id) {
                f(this, val, cx);
                cx.notify();
            }
        });
    }
}

async fn load_fast_extras(
    b: irori_services::Backend,
    read_id: GameId,
    game: Option<Arc<GameInfo>>,
    related: Vec<irori_services::related::Related>,
    lang: Option<String>,
    theme_audio_path: Option<String>,
) -> page::PageExtras {
    let key = read_id.key();
    let wiki = match game.as_ref() {
        Some(g) => b.cached_wiki_info(g).await,
        None => None,
    };
    let compat = match game.as_ref() {
        Some(g) => b
            .cached_compat(g)
            .await
            .flatten()
            .or_else(|| wiki.as_ref().and_then(|w| w.steam.clone()))
            .map(|c| {
                filter_compat(
                    c.protondb.map(|t| t.label()),
                    c.steam_deck.map(|d| d.label()),
                )
            }),
        None => None,
    };
    let (achievement_list, achievements) = if let Some(lang) = lang {
        let list = b.achievements(&read_id, &lang).await.ok();
        (list, b.achievement_index().await.games.get(&key).cloned())
    } else {
        (None, None)
    };
    let (mods_id, b_mods) = (read_id.clone(), b.clone());
    let mods = b
        .spawn_blocking(move || b_mods.game_mods_summary(&mods_id))
        .await
        .unwrap_or_default();
    let offer = b.first_launch_offer(&read_id).await;
    let hltb = resolve_hltb(
        wiki.as_ref()
            .and_then(|w| w.howlongtobeat.as_ref())
            .map(|h| h.durations()),
        b.hltb_times().minutes.get(&key).copied(),
    );
    let (wine_builds, ludusavi_opt, sc_controller) = futures::future::join3(
        b.wine_installations(),
        b.ludusavi(),
        load_sc_controller_status(b.clone()),
    )
    .await;
    let theme_tracks = match theme_audio_path.as_deref() {
        Some(p) => {
            irori_ui::media_picker::probe_slot(
                b,
                irori_ui::media_picker::MediaKind::Audio,
                p.into(),
            )
            .await
            .2
        }
        None => Vec::new(),
    };
    page::PageExtras {
        compat,
        extra: game.as_ref().and_then(|g| g.extra.clone()),
        achievements,
        achievement_list,
        hltb,
        related,
        mods,
        needs_prepare: offer.should_prompt,
        matched_bundled: offer
            .matched_bundled
            .into_iter()
            .map(|r| r.rel_path)
            .collect(),
        wine_builds,
        ludusavi_installed: Some(ludusavi_opt.is_some()),
        sc_controller,
        theme_tracks_path: theme_audio_path,
        theme_tracks,
        ..Default::default()
    }
}

impl BigPictureView {
    pub(crate) fn menu(&self, cx: &App) -> Vec<MenuItem> {
        let (total_active, _, paused) = Self::downloads_pause_state(cx);
        let app = &models(cx).settings.read(cx).app;
        let scale = (!app.ui.big_picture_scale_auto).then_some(app.ui.big_picture_scale);
        menu_items(
            total_active > 0,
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
            MenuItem::InterfaceSize(_) | MenuItem::Layout(_) | MenuItem::Sounds(_) => {
                let row = match item {
                    MenuItem::InterfaceSize(_) => QuickChoiceRow::InterfaceSize,
                    MenuItem::Layout(_) => QuickChoiceRow::Layout,
                    _ => QuickChoiceRow::NavSounds,
                };
                self.open_picker(PickerKind::QuickChoice { row }, cx);
            }
            MenuItem::Themes => self.open_editor(cx),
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
                    Err(e) => window.push_notification(
                        Notification::error(format!("{e:#}"))
                            .title(t("bigpicture.romm.sync_failed")),
                        cx,
                    ),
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
        include_achievements: bool,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        let b = irori_ui::backend(cx);
        let revision = models(cx).library.read(cx).achievement_revision(&id);
        let news_enabled = models(cx).settings.read(cx).app.news;
        let lang = include_achievements.then(|| b.settings.app().ui_language.clone());
        let theme_audio_path = models(cx)
            .library
            .read(cx)
            .preview_media(&id)
            .1
            .map(str::to_owned);
        let read_id = id.clone();
        let (b_fast, game_fast, read_id_fast) = (b.clone(), game.clone(), read_id.clone());

        let fast_task = irori_ui::run(cx, async move {
            Ok(load_fast_extras(
                b_fast,
                read_id_fast,
                game_fast,
                related,
                lang,
                theme_audio_path,
            )
            .await)
        });

        let (b_e, id_e, b_w, g_w, b_n, g_n) = (
            b.clone(),
            read_id.clone(),
            b.clone(),
            game.clone(),
            b.clone(),
            game.clone(),
        );
        let extra_task = irori_ui::run(cx, async move {
            Ok(match b_e.store(&id_e.runner) {
                Some(_) => b_e.extra_info(&id_e).await.ok(),
                None => None,
            })
        });
        let wiki_task = irori_ui::run(cx, async move {
            Ok(match g_w.as_ref() {
                Some(g) => b_w.wiki_info(g).await.ok(),
                None => None,
            })
        });
        let news_task = irori_ui::run(cx, async move {
            Ok(match g_n.as_ref().filter(|_| news_enabled) {
                Some(g) => b_n.news_for_game(g, false).await.ok().flatten(),
                None => None,
            })
        });
        let backups_task = irori_ui::run(cx, async move {
            Ok(if b.ludusavi().await.is_some() {
                b.ludusavi_backups(&read_id).await.ok()
            } else {
                None
            })
        });

        cx.spawn(async move |this, cx| {
            let answer = fast_task.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(page) = &mut this.page
                    && page.id == id
                {
                    if let Ok(extras) = answer {
                        page.set_extras(extras, revision);
                    }
                    cx.notify();
                }
            });

            futures::future::join4(
                apply_opt(
                    extra_task,
                    id.clone(),
                    this.clone(),
                    cx.clone(),
                    move |this, e, cx| {
                        let recomputed = game.as_ref().map(|g| {
                            let lib = models(cx).library.read(cx);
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
                        });
                        if let Some(page) = &mut this.page {
                            page.extras.extra = Some(e);
                            if let Some(rel) = recomputed {
                                page.extras.related = rel;
                            }
                        }
                    },
                ),
                apply_opt(
                    wiki_task,
                    id.clone(),
                    this.clone(),
                    cx.clone(),
                    |this, w, _| {
                        if let Some(page) = &mut this.page {
                            if let Some(h) = w
                                .howlongtobeat
                                .as_ref()
                                .and_then(|h| page::HltbSummary::from_durations(h.durations()))
                            {
                                page.extras.hltb = Some(h);
                            }
                            if page.extras.compat.is_none()
                                && let Some(c) = w.steam.as_ref()
                            {
                                page.extras.compat = Some(filter_compat(
                                    c.protondb.map(|t| t.label()),
                                    c.steam_deck.map(|d| d.label()),
                                ));
                            }
                        }
                    },
                ),
                apply_opt(
                    news_task,
                    id.clone(),
                    this.clone(),
                    cx.clone(),
                    |this, n, _| {
                        if let Some(page) = &mut this.page {
                            page.extras.news = Some(n);
                        }
                    },
                ),
                apply_opt(backups_task, id, this, cx.clone(), |this, bk, _| {
                    if let Some(page) = &mut this.page {
                        page.extras.ludusavi_backups = Some(bk);
                    }
                }),
            )
            .await;
        })
    }

    pub(crate) fn reload_page_theme_tracks(
        &mut self,
        id: &GameId,
        path: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(page) = self.page.as_mut().filter(|p| &p.id == id) else {
            return;
        };
        (page.extras.theme_tracks_path, page.extras.theme_tracks) = (path.clone(), Vec::new());
        let Some(path) = path else { return };
        let (b, target_id, want) = (irori_ui::backend(cx), id.clone(), path.clone());
        let task = irori_ui::state::run_infallible(cx, async move {
            irori_ui::media_picker::probe_slot(
                b,
                irori_ui::media_picker::MediaKind::Audio,
                path.into(),
            )
            .await
            .2
        });
        cx.spawn(async move |this, cx| {
            let Some(tracks) = task.await else { return };
            this.update(cx, |this, cx| {
                if let Some(p) = this.page.as_mut().filter(|p| {
                    p.id == target_id
                        && p.extras.theme_tracks_path.as_deref() == Some(want.as_str())
                }) {
                    p.extras.theme_tracks = tracks;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }
}
