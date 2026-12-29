//! Media actions for the controller management sheet.
use super::*;
impl BigPictureView {
    pub(super) fn handle_media(
        &mut self,
        id: GameId,
        row: ManageRow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match row {
            ManageRow::FindCover => {
                if self.media_panel.busy {
                    return;
                }
                let b = irori_ui::backend(cx);
                let Some(g) = b.game(&id) else { return };
                self.media_panel.busy = true;
                self.media_panel.covers.clear();
                self.media_panel.cover_game = Some(id.clone());
                let rom = (id.runner == Runner::Emulation).then(|| id.app_name.to_string());
                let task = irori_ui::run(cx, async move {
                    Ok(b.metadata.media_art(rom, g.title.clone(), "cover").await?)
                });
                cx.spawn(async move |this, cx| {
                    let result = task.await;
                    this.update(cx, |this, cx| {
                        if this.media_panel.cover_game.as_ref() != Some(&id) {
                            return;
                        }
                        this.media_panel.busy = false;
                        match result {
                            Ok(images) => {
                                this.media_panel.covers =
                                    images.into_iter().map(|i| i.url).collect()
                            }
                            Err(e) => this.media_panel.message = Some(e.to_string()),
                        }
                        cx.notify();
                    })
                    .ok();
                })
                .detach();
            }
            ManageRow::HideFromHome => {
                let mut overrides = irori_ui::models(cx)
                    .library
                    .read(cx)
                    .user
                    .overrides
                    .get(&id.key())
                    .cloned()
                    .unwrap_or_default();
                overrides.hide_from_home = !overrides.hide_from_home;
                let b = irori_ui::backend(cx);
                let gid = id.clone();
                irori_ui::state::run_infallible(cx, async move {
                    b.set_game_overrides(&gid, overrides).await;
                })
                .detach();
            }
            ManageRow::ApplyCover(ix) => {
                if self.media_panel.cover_game.as_ref() != Some(&id) {
                    return;
                }
                let Some(url) = self.media_panel.covers.get(ix).cloned() else {
                    return;
                };
                let b = irori_ui::backend(cx);
                irori_ui::state::run_infallible(cx, async move {
                    let mut o = b
                        .userdata
                        .snapshot()
                        .overrides
                        .get(&id.key())
                        .cloned()
                        .unwrap_or_default();
                    o.cleared_art.remove(&irori_core::ArtSlotKind::Cover);
                    o.art_cover = Some(url);
                    b.set_game_overrides(&id, o).await;
                })
                .detach();
                self.media_panel = Default::default();
                self.overlay = None;
            }
            ManageRow::Account(field) => {
                self.media_panel.field = field;
                self.media_panel.osk = Some(Default::default());
            }
            ManageRow::Videos => self.media_panel.videos = !self.media_panel.videos,
            ManageRow::Login => {
                if self.media_panel.busy {
                    return;
                }
                let b = irori_ui::backend(cx);
                let username = self.media_panel.values[0].clone();
                let pass = std::mem::take(&mut self.media_panel.values[1]);
                let videos = self.media_panel.videos;
                self.media_panel.busy = true;
                let task = irori_ui::run(cx, async move {
                    Ok(b.metadata
                        .connect_media(None, username, pass, videos)
                        .await?)
                });
                cx.spawn(async move |this, cx| {
                    let result = task.await;
                    this.update(cx, |this, cx| {
                        this.media_panel.busy = false;
                        this.media_panel.message = result.err().map(|e| e.to_string());
                        cx.notify();
                    })
                    .ok();
                })
                .detach();
            }
            ManageRow::PauseMedia => {
                let b = irori_ui::backend(cx);
                b.metadata.pause_media(!b.metadata.media_paused());
            }
            ManageRow::StopMedia => irori_ui::backend(cx).metadata.screenscraper_cancel(),
            ManageRow::RetryMedia => irori_ui::backend(cx).metadata.retry_media(),
            ManageRow::AllSystems => self.media_panel.all_systems = !self.media_panel.all_systems,
            ManageRow::SearchMedia => {
                let b = irori_ui::backend(cx);
                let Some(r) = b.metadata.media_review().1 else {
                    return;
                };
                let all = self.media_panel.all_systems;
                let query = self.media_panel.values[2].clone();
                if self.media_panel.busy || query.trim().is_empty() {
                    return;
                }
                self.media_panel.busy = true;
                let task = irori_ui::run(cx, async move {
                    Ok(b.metadata.update_review_search(r.game, query, all).await?)
                });
                cx.spawn(async move |this, cx| {
                    let result = task.await;
                    this.update(cx, |this, cx| {
                        this.media_panel.busy = false;
                        this.media_panel.message = result.err().map(|e| e.to_string());
                        cx.notify();
                    })
                    .ok();
                })
                .detach();
            }
            ManageRow::Review(_) | ManageRow::Ignore | ManageRow::Defer => {
                let b = irori_ui::backend(cx);
                if let Some(r) = b.metadata.media_review().1 {
                    let choice = if let ManageRow::Review(ix) = row {
                        let Some(c) = r.candidates.get(ix) else {
                            return;
                        };
                        Some(c.id)
                    } else {
                        None
                    };
                    b.metadata
                        .resolve_media(&r.game, choice, row == ManageRow::Defer);
                    self.media_panel.values[2].clear();
                }
            }
            ManageRow::DownloadMedia => {
                self.overlay = None;
                let b = irori_ui::backend(cx);
                let task = irori_ui::run(cx, async move {
                    Ok(b.metadata
                        .screenscraper_start(vec![id], b.metadata.screenscraper_options())
                        .await?)
                });
                cx.spawn_in(window, async move |_, cx| {
                    use gpui_kit::component::{WindowExt as _, notification::Notification};
                    let label = if task.await.is_ok() {
                        t("bigpicture.media.download_started")
                    } else {
                        t("bigpicture.media.login_hint")
                    };
                    cx.update(|w, cx| w.push_notification(Notification::info(label), cx))
                        .ok();
                })
                .detach();
            }
            _ => {}
        }
    }
}
