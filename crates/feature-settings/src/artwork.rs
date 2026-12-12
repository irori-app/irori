//! Per-game artwork panel of the Artwork section: replace the store's cover,
//! wide cover, background, logo, and shortcut icon with a file, a SteamGridDB
//! image, the game's executable icon, or one of the user's screenshots, and
//! reload the store's metadata or local art cache.
//!
//! Choices are the library's art overrides (`UserData::overrides`), the
//! same ones the "Edit details" dialog writes; the store never sees them.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::{
    App, Context, IntoElement, ParentElement as _, PathPromptOptions, Render, Styled as _,
    Subscription, Window, div, rems,
};
use irori_core::{GameId, GameInfo, GameOverrides};
use irori_ui::art_picker::{self, ArtSlot};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use crate::i18n::LanguageStamp;

mod render;
mod slots;
mod tray;

#[cfg(test)]
use slots::{
    Source, accepts_screenshot, clear_all_art, custom_count, is_exe, is_icon_file, is_image,
    is_local_runner, override_of, source, source_with_exe, store_art, with_art,
};
#[cfg(not(test))]
use slots::{
    clear_all_art, is_exe, is_icon_file, is_image, is_local_runner, override_of, store_art,
    with_art,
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
    /// Extracted PNG path of the game's Windows `.exe` icon, loaded off the UI thread.
    pub(super) exe_icon: Option<String>,
    /// Whether the Background preview shows a live composite of the Logo on top.
    pub(super) preview_logo: bool,
    pub(super) refetching: bool,
    language: LanguageStamp,
    _subscriptions: Vec<Subscription>,
}

impl ArtworkPanel {
    pub(crate) fn new(id: GameId, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let library = models(cx).library.clone();
        let settings = models(cx).settings.clone();
        let art = irori_ui::art::art_store(cx);
        let game_for_exe = backend(cx).game(&id);
        let this = Self {
            id,
            shots: Shots::NotLoaded,
            choosing: None,
            exe_icon: None,
            preview_logo: false,
            refetching: false,
            language: LanguageStamp::new(),
            _subscriptions: vec![
                cx.observe(&library, |_, _, cx| cx.notify()),
                cx.observe(&settings, |_, _, cx| cx.notify()),
                cx.observe(&art, |_, _, cx| cx.notify()),
            ],
        };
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
        b.store(self.id.runner)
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

    pub(super) fn confirm_reset_all_art(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let weak = cx.entity().downgrade();
        let width = window.rem_size() * 28.;
        window.open_dialog(cx, move |dialog, _, cx| {
            let (danger, muted_fg) = {
                let th = cx.theme();
                (th.danger, th.muted_foreground)
            };
            let weak = weak.clone();
            let title_el = h_flex()
                .items_center()
                .gap_2p5()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .flex_shrink_0()
                        .size(rems(1.9))
                        .rounded_full()
                        .bg(danger.opacity(0.14))
                        .border_1()
                        .border_color(danger.opacity(0.35))
                        .child(Icon::new(IconName::RotateCcw).small().text_color(danger)),
                )
                .child(t("settings.art.reset_all_title"));
            dialog.title(title_el).w(width).child(
                v_flex()
                    .w_full()
                    .gap_3()
                    .child(
                        div()
                            .text_sm()
                            .text_color(muted_fg)
                            .child(t("settings.art.reset_all_body")),
                    )
                    .child(
                        DialogFooter::new()
                            .child(
                                Button::new("art-reset-all-cancel")
                                    .ghost()
                                    .rounded(crate::widgets::CAPSULE_RADIUS)
                                    .label(t("settings.common.cancel"))
                                    .on_click(|_, window, cx| window.close_dialog(cx)),
                            )
                            .child(
                                Button::new("art-reset-all-confirm")
                                    .danger()
                                    .rounded(crate::widgets::CAPSULE_RADIUS)
                                    .icon(IconName::RotateCcw)
                                    .label(t("settings.game.reset_all.confirm"))
                                    .on_click(move |_, window, cx| {
                                        window.close_dialog(cx);
                                        let _ = weak.update(cx, |this, cx| this.reset_all_art(cx));
                                    }),
                            ),
                    )
                    .into_any_element(),
            )
        });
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
            this.update_in(cx, |this, window, cx| {
                let valid = if slot == ArtSlot::Icon {
                    is_icon_file(&path)
                } else {
                    is_image(&path)
                };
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
        }
        let b = backend(cx);
        let runner = self.id.runner;
        let local = is_local_runner(runner);
        let title = self.title(cx);
        let task = irori_ui::run(cx, async move { b.refresh_store(runner, true).await });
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
