//! Per-game artwork panel of the Artwork section: replace the store's cover,
//! wide cover, background, logo, and shortcut icon with a file, a SteamGridDB
//! image, the game's executable icon, or one of the user's screenshots, and
//! reload the store's metadata or local art cache.
//!
//! Choices are the library's art overrides (`UserData::overrides`), the
//! same ones the "Edit details" dialog writes; the store never sees them.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::input::InputState;
use gpui_kit::component::notification::Notification;
use gpui_kit::{
    App, AppContext as _, Context, Entity, IntoElement, PathPromptOptions, Render, Subscription,
    Window,
};
use irori_core::{GameId, GameInfo, GameOverrides};
use irori_ui::art_picker::{self, ArtSlot};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use crate::i18n::LanguageStamp;
use crate::widgets::{ConfirmDialogSpec, open_confirm_dialog};

mod ambient_media;
mod media;
mod media_io;
mod render;
use irori_ui_dialogs::art_slots as slots;
mod tray;

#[cfg(test)]
use slots::{
    Source, accepts_screenshot, clear_all_art, clear_auto_slot, custom_count,
    effective_physical_media, is_exe, is_icon_file, is_image, is_local_runner,
    is_physical_media_file, override_of, physical_media_label, show_physical_media_row, source,
    source_with_exe, store_art, with_art,
};
#[cfg(not(test))]
use slots::{
    clear_all_art, clear_auto_slot, is_exe, is_icon_file, is_image, is_local_runner,
    is_physical_media_file, override_of, store_art, with_art,
};

/// Screenshots offered at once, newest first. Older ones are rarely the
/// picture someone wants as art, and each costs a thumbnail.
const MAX_SCREENSHOTS: usize = 24;

/// Screenshots of the game, once listed.
pub(super) enum Shots {
    NotLoaded,
    Loading,
    Loaded(Vec<String>),
}

pub(crate) struct ArtworkPanel {
    pub(super) id: GameId,
    pub(super) shots: Shots,
    /// The slot a screenshot is being chosen for.
    pub(super) choosing: Option<ArtSlot>,
    selected_slot: ArtSlot,
    physical_open: bool,
    maintenance_open: bool,
    /// Extracted PNG path of the game's Windows `.exe` icon, loaded off the UI thread.
    pub(super) exe_icon: Option<String>,
    /// Whether the Background preview shows a live composite of the Logo on top.
    pub(super) preview_logo: bool,
    pub(super) media_url_open: bool,
    pub(super) media_url_input: Option<Entity<InputState>>,
    pub(super) validating_media: bool,
    pub(super) refetching: bool,
    media: media_io::MediaState,
    language: LanguageStamp,
    _subscriptions: Vec<Subscription>,
}

impl ArtworkPanel {
    pub(crate) fn new(id: GameId, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let library = models(cx).library.clone();
        let settings = models(cx).settings.clone();
        let art = irori_ui::art::art_store(cx);
        let ambient = irori_ui::ambient_media::controller(cx);
        let game_for_exe = backend(cx).game(&id);
        cx.on_release(|_, cx| irori_ui::ambient_media::stop_audition(cx))
            .detach();
        let mut this = Self {
            id,
            shots: Shots::NotLoaded,
            choosing: None,
            selected_slot: ArtSlot::Cover,
            physical_open: false,
            maintenance_open: false,
            exe_icon: None,
            preview_logo: false,
            media_url_open: false,
            media_url_input: None,
            validating_media: false,
            refetching: false,
            media: media_io::MediaState::default(),
            language: LanguageStamp::new(),
            _subscriptions: vec![
                cx.observe(&library, |this, _, cx| {
                    this.refresh_media_probes(cx);
                    cx.notify();
                }),
                cx.observe(&settings, |_, _, cx| cx.notify()),
                cx.observe(&art, |_, _, cx| cx.notify()),
                cx.observe(&ambient, |_, _, cx| cx.notify()),
            ],
        };
        this.init_media(window, cx);
        if let Some(game) = game_for_exe
            && irori_extras::shortcuts::icon::windows_program(&game).is_some()
        {
            let task = irori_ui::run(cx, async move {
                Ok(irori_extras::shortcuts::icon::ensure_exe_icon(&game).await)
            });
            cx.spawn_in(window, async move |this, cx| {
                if let Ok(Some(path)) = task.await {
                    this.update_in(cx, |this, _, cx| {
                        this.exe_icon = Some(path.to_string_lossy().into_owned());
                        cx.notify();
                    })
                    .ok();
                }
            })
            .detach();
        }
        this
    }

    fn overrides(&self, cx: &App) -> GameOverrides {
        models(cx)
            .library
            .read(cx)
            .user
            .overrides
            .get(&self.id.key())
            .cloned()
            .unwrap_or_default()
    }

    /// The game as its store reports it, without the user's overrides.
    fn store_game(&self, cx: &App) -> Option<Arc<GameInfo>> {
        let b = backend(cx);
        b.store(&self.id.runner)
            .and_then(|s| s.game(&self.id.app_name))
            .or_else(|| b.game(&self.id))
    }

    fn title(&self, cx: &App) -> String {
        backend(cx)
            .game(&self.id)
            .map(|g| g.title.clone())
            .unwrap_or_else(|| self.id.app_name.to_string())
    }

    pub(super) fn set_art(&mut self, slot: ArtSlot, value: Option<String>, cx: &mut Context<Self>) {
        let store = self.store_game(cx);
        let next = with_art(&self.overrides(cx), store.as_deref(), slot, value);
        let b = backend(cx);
        let id = self.id.clone();
        irori_ui::state::run_infallible(cx, async move { b.set_game_overrides(&id, next).await })
            .detach();
        self.choosing = None;
        cx.notify();
    }

    pub(super) fn clear_slot(&mut self, slot: ArtSlot, cx: &mut Context<Self>) {
        let next = clear_auto_slot(&self.overrides(cx), slot);
        let b = backend(cx);
        let id = self.id.clone();
        irori_ui::state::run_infallible(cx, async move { b.set_game_overrides(&id, next).await })
            .detach();
        self.choosing = None;
        cx.notify();
    }

    pub(super) fn set_art_media(&mut self, value: Option<String>, cx: &mut Context<Self>) {
        let mut next = self.overrides(cx);
        next.art_media = value;
        let b = backend(cx);
        let id = self.id.clone();
        irori_ui::state::run_infallible(cx, async move { b.set_game_overrides(&id, next).await })
            .detach();
        self.media_url_open = false;
        cx.notify();
    }

    pub(super) fn validate_and_set_art_media(
        &mut self,
        source: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let trimmed = source.trim().to_owned();
        if trimmed.is_empty() || self.validating_media {
            return;
        }
        self.validating_media = true;
        cx.notify();
        let check = trimmed.clone();
        let task = irori_ui::run(cx, async move {
            irori_ui::art::validate_manual_physical_source(&check).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.validating_media = false;
                match result {
                    Ok(()) => this.set_art_media(Some(trimmed), cx),
                    Err(_) => {
                        window.push_notification(
                            Notification::error(t("settings.art.media_needs_alpha"))
                                .title(t("settings.art.choose_failed")),
                            cx,
                        );
                        cx.notify();
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn choose_physical_media_file(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t("settings.art.choose_file_prompt")),
        });
        cx.spawn_in(window, async move |this, cx| {
            let picked = match rx.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Err(e)) => {
                    this.update_in(cx, |_, window, cx| {
                        window.push_notification(
                            Notification::error(format!("{e:#}"))
                                .title(t("settings.error.file_picker")),
                            cx,
                        )
                    })
                    .ok();
                    None
                }
                _ => None,
            };
            let Some(path) = picked else { return };
            this.update_in(cx, |this, window, cx| {
                if is_physical_media_file(&path) {
                    this.validate_and_set_art_media(
                        path.to_string_lossy().into_owned(),
                        window,
                        cx,
                    );
                } else {
                    window.push_notification(
                        Notification::error(t("settings.art.media_not_cutout"))
                            .title(t("settings.art.choose_failed")),
                        cx,
                    );
                }
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn toggle_media_url(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.media_url_open {
            self.media_url_open = false;
            cx.notify();
            return;
        }
        if self.media_url_input.is_none() {
            let input = cx.new(|cx| {
                InputState::new(window, cx).placeholder("https://example.com/cartridge.png")
            });
            self.media_url_input = Some(input);
        }
        self.media_url_open = true;
        cx.notify();
    }

    pub(super) fn confirm_reset_all_art(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let weak = cx.entity().downgrade();
        open_confirm_dialog(
            ConfirmDialogSpec {
                id_prefix: "art-reset-all",
                icon: IconName::RotateCcw,
                title: t("settings.art.reset_all_title"),
                description: t("settings.art.reset_all_body"),
                confirm_label: t("settings.game.reset_all.confirm"),
                danger: true,
            },
            move |_, cx| {
                if let Some(panel) = weak.upgrade() {
                    panel.update(cx, |this, cx| this.reset_all_art(cx));
                }
            },
            window,
            cx,
        );
    }

    pub(super) fn reset_all_art(&mut self, cx: &mut Context<Self>) {
        let next = clear_all_art(&self.overrides(cx));
        let b = backend(cx);
        let id = self.id.clone();
        irori_ui::state::run_infallible(cx, async move { b.set_game_overrides(&id, next).await })
            .detach();
        self.choosing = None;
        cx.notify();
    }

    pub(super) fn use_exe_icon(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let from_exe = models(cx).settings.read(cx).app.shortcut_icon_from_exe;
        if from_exe
            && override_of(&self.overrides(cx), ArtSlot::Icon).is_some()
            && self.store_game(cx).is_none_or(|g| {
                g.runner() != irori_core::Runner::Sideload || store_art(&g, ArtSlot::Icon).is_none()
            })
        {
            self.set_art(ArtSlot::Icon, None, cx);
            return;
        }
        let Some(exe) = backend(cx)
            .game(&self.id)
            .and_then(|g| irori_extras::shortcuts::icon::windows_program(&g))
        else {
            return;
        };
        let task = irori_ui::run(cx, async move {
            irori_extras::shortcuts::icon::extract_custom_exe_icon(&exe).await
        });
        cx.spawn_in(window, async move |this, cx| match task.await {
            Ok(png) => {
                this.update_in(cx, |this, _, cx| {
                    this.set_art(ArtSlot::Icon, Some(png.to_string_lossy().into_owned()), cx);
                })
                .ok();
            }
            Err(e) => {
                this.update_in(cx, |_, window, cx| {
                    window.push_notification(
                        Notification::error(format!("{e:#}"))
                            .title(t("settings.art.choose_failed")),
                        cx,
                    );
                })
                .ok();
            }
        })
        .detach();
    }

    pub(super) fn choose_file(
        &mut self,
        slot: ArtSlot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t("settings.art.choose_file_prompt")),
        });
        cx.spawn_in(window, async move |this, cx| {
            let picked = match rx.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Err(e)) => {
                    this.update_in(cx, |_, window, cx| {
                        window.push_notification(
                            Notification::error(format!("{e:#}"))
                                .title(t("settings.error.file_picker")),
                            cx,
                        )
                    })
                    .ok();
                    None
                }
                _ => None,
            };
            let Some(path) = picked else { return };
            if slot == ArtSlot::Icon && is_exe(&path) {
                let Ok(task) = cx.update(|_, cx| {
                    irori_ui::run(cx, async move {
                        irori_extras::shortcuts::icon::extract_custom_exe_icon(&path).await
                    })
                }) else {
                    return;
                };
                let extracted = task.await;
                this.update_in(cx, |this, window, cx| match extracted {
                    Ok(png) => {
                        this.set_art(slot, Some(png.to_string_lossy().into_owned()), cx);
                    }
                    Err(e) => {
                        window.push_notification(
                            Notification::error(format!("{e:#}"))
                                .title(t("settings.art.choose_failed")),
                            cx,
                        );
                    }
                })
                .ok();
                return;
            }
            // A recognized extension or intact header does not guarantee that
            // the image can be displayed. Decode away from the UI before saving.
            let (path, valid) = cx
                .background_executor()
                .spawn(async move {
                    let supported = if slot == ArtSlot::Icon {
                        is_icon_file(&path)
                    } else {
                        is_image(&path)
                    };
                    let valid = supported && image::open(&path).is_ok();
                    (path, valid)
                })
                .await;
            this.update_in(cx, |this, window, cx| {
                if valid {
                    this.set_art(slot, Some(path.to_string_lossy().into_owned()), cx);
                } else {
                    let message = if slot == ArtSlot::Icon {
                        t("settings.art.not_an_icon")
                    } else {
                        t("settings.art.not_an_image")
                    };
                    window.push_notification(
                        Notification::error(message).title(t("settings.art.choose_failed")),
                        cx,
                    );
                }
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn search_online(
        &mut self,
        slot: ArtSlot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.entity().downgrade();
        let title = self.title(cx);
        art_picker::open_for_game(
            slot,
            &self.id.clone(),
            &title,
            std::rc::Rc::new(move |url, _, cx| {
                this.update(cx, |this, cx| this.set_art(slot, Some(url), cx))
                    .ok();
            }),
            window,
            cx,
        );
    }

    pub(super) fn choose_screenshot(
        &mut self,
        slot: ArtSlot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.choosing == Some(slot) {
            self.choosing = None;
            cx.notify();
            return;
        }
        self.choosing = Some(slot);
        if matches!(self.shots, Shots::NotLoaded) {
            self.shots = Shots::Loading;
            let b = backend(cx);
            let key = self.id.key();
            let lister = b.clone();
            let job = b.spawn_blocking(move || {
                lister
                    .screenshots()
                    .for_game(&key)
                    .take(MAX_SCREENSHOTS)
                    .map(|s| s.path.to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
            });
            let task = irori_ui::run(cx, async move { Ok(job.await?) });
            cx.spawn_in(window, async move |this, cx| {
                let shots = task.await.unwrap_or_default();
                this.update_in(cx, |this, _, cx| {
                    this.shots = Shots::Loaded(shots);
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
        cx.notify();
    }

    pub(super) fn refetch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.refetching {
            return;
        }
        self.refetching = true;
        // The art as shown before: a store may replace an image under the
        // same address, and edited local files keep theirs.
        let mut urls: Vec<String> = Vec::new();
        let games = [self.store_game(cx), backend(cx).game(&self.id)];
        for game in games.iter().flatten() {
            urls.extend(
                [
                    &game.art_cover,
                    &game.art_square,
                    &game.art_wide,
                    &game.art_background,
                    &game.art_logo,
                    &game.art_icon,
                ]
                .into_iter()
                .flatten()
                .cloned(),
            );
            urls.extend(game.art_media.iter().cloned());
        }
        let b = backend(cx);
        let runner = self.id.runner.clone();
        let local = is_local_runner(runner.clone());
        let title = self.title(cx);
        let task = irori_ui::run(cx, async move { b.refresh_store(&runner, true).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.refetching = false;
                match result {
                    Ok(()) => {
                        let art = irori_ui::art::art_store(cx);
                        art.update(cx, |s, cx| s.forget(urls, cx));
                        let msg = if local {
                            t_args("settings.art.cache_reloaded", &[("title", &title)])
                        } else {
                            t_args("settings.art.refetched", &[("title", &title)])
                        };
                        window.push_notification(Notification::success(msg), cx);
                    }
                    Err(e) => window.push_notification(
                        Notification::error(format!("{e:#}"))
                            .title(t("settings.art.refetch_failed")),
                        cx,
                    ),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }
}

impl Render for ArtworkPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.language.changed();
        let overrides = self.overrides(cx);
        let store = self.store_game(cx);
        self.render_studio(&overrides, store.as_deref(), window, cx)
    }
}

#[cfg(test)]
mod tests;
