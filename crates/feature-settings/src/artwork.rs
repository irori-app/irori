//! Per-game artwork panel of the Artwork section: replace the store's cover,
//! wide cover, background, logo, and shortcut icon with a file, a SteamGridDB
//! image, the game's executable icon, or one of the user's screenshots, and
//! fetch the store's details again.
//!
//! Choices are the library's art overrides (`UserData::overrides`), the
//! same ones the "Edit details" dialog writes; the store never sees them.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Selectable as _, Sizable as _, StyledExt as _,
    WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, PathPromptOptions, Rems, Render, StatefulInteractiveElement as _,
    Styled as _, StyledImage as _, Subscription, Window, div, rems,
};
use irori_core::{GameId, GameInfo, GameOverrides};
use irori_ui::art_picker::{self, ArtSlot};
use irori_ui::components::{ArtImage, art_image, art_loading, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use crate::i18n::LanguageStamp;
use crate::widgets::muted;

mod slots;
use slots::{SLOTS, override_of, preview_size, slot_hint, slot_id, slot_label};
#[cfg(test)]
use slots::{Source, is_exe, is_icon_file, is_image, source, source_with_exe, store_art, with_art};
#[cfg(not(test))]
use slots::{Source, is_exe, is_icon_file, is_image, source_with_exe, store_art, with_art};

/// Screenshots offered at once, newest first. Older ones are rarely the
/// picture someone wants as art, and each costs a thumbnail.
const MAX_SCREENSHOTS: usize = 24;

/// Screenshots of the game, once listed.
enum Shots {
    NotLoaded,
    Loading,
    Loaded(Vec<String>),
}

pub(crate) struct ArtworkPanel {
    id: GameId,
    shots: Shots,
    /// The slot a screenshot is being chosen for.
    choosing: Option<ArtSlot>,
    /// Extracted PNG path of the game's Windows `.exe` icon, loaded off the UI thread.
    exe_icon: Option<String>,
    refetching: bool,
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

    fn set_art(&mut self, slot: ArtSlot, value: Option<String>, cx: &mut Context<Self>) {
        let store = self.store_game(cx);
        let next = with_art(&self.overrides(cx), store.as_deref(), slot, value);
        let b = backend(cx);
        let id = self.id.clone();
        irori_ui::state::run_infallible(cx, async move { b.set_game_overrides(&id, next).await })
            .detach();
        self.choosing = None;
        cx.notify();
    }

    fn use_exe_icon(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    fn choose_file(&mut self, slot: ArtSlot, window: &mut Window, cx: &mut Context<Self>) {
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

    fn search_online(&mut self, slot: ArtSlot, window: &mut Window, cx: &mut Context<Self>) {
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

    fn choose_screenshot(&mut self, slot: ArtSlot, window: &mut Window, cx: &mut Context<Self>) {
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

    fn refetch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
                        window.push_notification(
                            Notification::success(t_args(
                                "settings.art.refetched",
                                &[("title", &title)],
                            )),
                            cx,
                        );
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

    fn preview(
        &self,
        slot: ArtSlot,
        url: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (w, h) = preview_size(slot);
        let contain = matches!(slot, ArtSlot::Logo | ArtSlot::Icon);
        let theme = cx.theme();
        let frame = div()
            .w(rems(w))
            .h(rems(h))
            .flex_shrink_0()
            .overflow_hidden()
            .rounded(theme.radius)
            .bg(theme.muted);
        let image = url.map(|u| art_image(u, physical_width(Rems(w), window), contain, cx));
        match image {
            Some(ArtImage::Ready(img)) => frame
                .when(contain, |f| f.p_2())
                .child(img.size_full().object_fit(if contain {
                    ObjectFit::Contain
                } else {
                    ObjectFit::Cover
                }))
                .into_any_element(),
            Some(ArtImage::Loading) => frame.child(art_loading()).into_any_element(),
            _ => frame
                .child(
                    v_flex()
                        .size_full()
                        .items_center()
                        .justify_center()
                        .text_color(cx.theme().muted_foreground)
                        .child(Icon::new(IconName::ImageOff)),
                )
                .into_any_element(),
        }
    }

    fn render_slot(
        &self,
        slot: ArtSlot,
        overrides: &GameOverrides,
        store: Option<&GameInfo>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let name = slot_id(slot);
        let id = |part: &str| ElementId::Name(format!("art-{part}-{name}").into());
        let from_exe = models(cx).settings.read(cx).app.shortcut_icon_from_exe;
        let has_exe_icon = self.exe_icon.is_some();
        let source = source_with_exe(overrides, store, slot, from_exe, has_exe_icon);
        let shown = if source == Source::Program {
            self.exe_icon.as_deref()
        } else {
            override_of(overrides, slot).or_else(|| store.and_then(|g| store_art(g, slot)))
        };
        let source_text = t(match source {
            Source::Store => "settings.art.source.store",
            Source::Program => "settings.art.source.program",
            Source::File => "settings.art.source.file",
            Source::Web => "settings.art.source.web",
            Source::None => "settings.art.source.none",
        });
        let custom = matches!(source, Source::File | Source::Web);
        let show_exe_button = slot == ArtSlot::Icon && has_exe_icon && source != Source::Program;
        let online = art_picker::available(cx);
        let choosing = self.choosing == Some(slot);
        let reset_label = if slot == ArtSlot::Icon {
            t("settings.art.use_default")
        } else {
            t("settings.art.use_store")
        };
        let buttons = h_flex()
            .gap_2()
            .flex_wrap()
            .child(
                Button::new(id("file"))
                    .outline()
                    .small()
                    .icon(IconName::FolderOpen)
                    .label(t("settings.art.choose_file"))
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.choose_file(slot, window, cx)),
                    ),
            )
            .child(
                Button::new(id("online"))
                    .outline()
                    .small()
                    .icon(IconName::Globe)
                    .label(t("settings.art.search_online"))
                    .disabled(!online)
                    .when(!online, |b| b.tooltip(t("settings.art.search_unavailable")))
                    .on_click(
                        cx.listener(move |this, _, window, cx| {
                            this.search_online(slot, window, cx)
                        }),
                    ),
            )
            .when(slot != ArtSlot::Icon, |row| {
                row.child(
                    Button::new(id("shot"))
                        .outline()
                        .small()
                        .icon(IconName::Camera)
                        .label(t("settings.art.use_screenshot"))
                        .selected(choosing)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.choose_screenshot(slot, window, cx)
                        })),
                )
            })
            .when(show_exe_button, |row| {
                row.child(
                    Button::new(id("exe"))
                        .outline()
                        .small()
                        .icon(IconName::AppWindow)
                        .label(t("settings.art.use_exe_icon"))
                        .on_click(cx.listener(|this, _, window, cx| this.use_exe_icon(window, cx))),
                )
            })
            .when(custom, |row| {
                row.child(
                    Button::new(id("reset"))
                        .ghost()
                        .small()
                        .icon(IconName::RotateCcw)
                        .label(reset_label)
                        .on_click(cx.listener(move |this, _, _, cx| this.set_art(slot, None, cx))),
                )
            });
        let text = v_flex()
            .flex_1()
            .min_w_0()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(div().text_sm().font_medium().child(slot_label(slot)))
                    .child(if custom {
                        Tag::info().xsmall().child(source_text)
                    } else {
                        Tag::secondary().xsmall().outline().child(source_text)
                    }),
            )
            .child(muted(slot_hint(slot), cx).text_xs())
            .when_some(
                override_of(overrides, slot).filter(|_| source == Source::File),
                |v, path| v.child(muted(path.to_string(), cx).text_xs().truncate()),
            )
            .child(buttons);
        v_flex()
            .id(id("slot"))
            .w_full()
            .gap_3()
            .child(
                h_flex()
                    .w_full()
                    .gap_4()
                    .items_start()
                    .child(self.preview(slot, shown, window, cx))
                    .child(text),
            )
            .when(choosing, |v| v.child(self.render_shots(slot, window, cx)))
            .into_any_element()
    }

    fn render_shots(
        &self,
        slot: ArtSlot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let shots = match &self.shots {
            Shots::NotLoaded | Shots::Loading => {
                return muted(t("settings.art.screenshots_loading"), cx).into_any_element();
            }
            Shots::Loaded(shots) if shots.is_empty() => {
                return muted(t("settings.art.no_screenshots"), cx).into_any_element();
            }
            Shots::Loaded(shots) => shots.clone(),
        };
        let (w, h) = (8.0, 4.5);
        let width = physical_width(Rems(w), window);
        let radius = cx.theme().radius;
        let ring = cx.theme().ring;
        let muted_bg = cx.theme().muted;
        let tiles: Vec<AnyElement> = shots
            .into_iter()
            .enumerate()
            .map(|(ix, path)| {
                let image = art_image(&path, width, false, cx);
                let label = t_args("settings.art.screenshot_n", &[("n", &(ix + 1).to_string())]);
                let tile = div()
                    .id(ElementId::Name(
                        format!("art-shot-{}-{ix}", slot_id(slot)).into(),
                    ))
                    .w(rems(w))
                    .h(rems(h))
                    .flex_shrink_0()
                    .overflow_hidden()
                    .rounded(radius)
                    .bg(muted_bg)
                    .cursor_pointer()
                    .border_2()
                    .border_color(gpui_kit::transparent_black())
                    .hover(|s| s.border_color(ring))
                    .focus(|s| s.border_color(ring))
                    .tab_stop(true)
                    .aria_label(label);
                let tile = match image {
                    ArtImage::Ready(img) => {
                        tile.child(img.size_full().object_fit(ObjectFit::Cover))
                    }
                    ArtImage::Loading => tile.child(art_loading()),
                    ArtImage::Missing => tile,
                };
                let pick = path.clone();
                tile.on_click(
                    cx.listener(move |this, _, _, cx| this.set_art(slot, Some(pick.clone()), cx)),
                )
                .into_any_element()
            })
            .collect();
        v_flex()
            .gap_2()
            .child(muted(t("settings.art.pick_screenshot"), cx).text_xs())
            .child(h_flex().gap_2().flex_wrap().children(tiles))
            .into_any_element()
    }
}

impl Render for ArtworkPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.language.changed();
        let overrides = self.overrides(cx);
        let store = self.store_game(cx);
        let border = cx.theme().border;
        let slots: Vec<AnyElement> = SLOTS
            .into_iter()
            .map(|slot| self.render_slot(slot, &overrides, store.as_deref(), window, cx))
            .collect();
        v_flex()
            .w_full()
            .gap_4()
            .children(slots.into_iter().enumerate().map(|(ix, slot)| {
                div()
                    .w_full()
                    .when(ix > 0, |d| d.pt_4().border_t_1().border_color(border))
                    .child(slot)
            }))
            .child(
                h_flex()
                    .w_full()
                    .gap_4()
                    .pt_4()
                    .border_t_1()
                    .border_color(border)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                div()
                                    .text_sm()
                                    .font_medium()
                                    .child(t("settings.art.refetch")),
                            )
                            .child(
                                muted(
                                    t_args(
                                        "settings.art.refetch_help",
                                        &[("store", self.id.runner.store_name())],
                                    ),
                                    cx,
                                )
                                .text_xs(),
                            ),
                    )
                    .child(
                        Button::new("art-refetch")
                            .outline()
                            .icon(IconName::RefreshCw)
                            .label(t("settings.art.refetch_action"))
                            .loading(self.refetching)
                            .disabled(self.refetching)
                            .on_click(cx.listener(|this, _, window, cx| this.refetch(window, cx))),
                    ),
            )
    }
}

#[cfg(test)]
mod tests;
