//! Opt-in view-only data. No local game, art or selection enters the project,
//! revision history, public illustrations, comparison exports or saved profiles.
use super::*;
use crate::host::GameInfo;
use gpui_kit::{ObjectFit, RenderOnce, StyledImage as _, img};
use std::sync::Arc;

#[derive(Default)]
pub(super) struct Library {
    games: Vec<Arc<GameInfo>>,
    cursor: usize,
}

impl Library {
    pub(super) fn open(cx: &App) -> Self {
        let lib = crate::host::models(cx).library.read(cx);
        // Stop as soon as one wheel is full. Hidden entries never supply titles or artwork.
        let games = lib
            .snapshot
            .games
            .iter()
            .filter(|game| !lib.is_hidden(&game.id()))
            .take(11)
            .cloned()
            .collect();
        Self { games, cursor: 0 }
    }

    pub(super) fn game(&self, i: usize) -> Option<&GameInfo> {
        if self.games.is_empty() {
            return None;
        }
        self.games
            .get((self.cursor + i) % self.games.len())
            .map(Arc::as_ref)
    }

    pub(super) fn title(&self, i: usize, fallback: &'static str) -> SharedString {
        self.game(i)
            .map_or_else(|| fallback.into(), |g| g.title.clone().into())
    }

    pub(super) fn image(
        &self,
        i: usize,
        spec: irori_packs::desktop::ImageSpec,
        w: f32,
        h: f32,
    ) -> Option<gpui_kit::Div> {
        self.game(i)?;
        let game = self
            .games
            .get((self.cursor + i) % self.games.len())?
            .clone();
        Some(
            div()
                .relative()
                .overflow_hidden()
                .rounded_md()
                .w(rems(w))
                .h(rems(h))
                .child(
                    crate::host::components::GameCover::new(game)
                        .width(rems(w))
                        .height(rems(h))
                        .image(spec),
                ),
        )
    }
    pub(super) fn picture(&self, i: usize, wide: bool, height: f32) -> Option<gpui_kit::Div> {
        self.game(i)?;
        Some(
            div()
                .relative()
                .overflow_hidden()
                .rounded_md()
                .h(rems(height))
                .child(Poster {
                    game: self
                        .games
                        .get((self.cursor + i) % self.games.len())?
                        .clone(),
                    wide,
                    fallback: (height, i),
                }),
        )
    }
}

#[derive(IntoElement)]
struct Poster {
    game: Arc<GameInfo>,
    wide: bool,
    fallback: (f32, usize),
}
impl RenderOnce for Poster {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let url = if self.wide {
            self.game.hero_art()
        } else {
            self.game.cover_art()
        };
        let image = url.and_then(|url| {
            let store = crate::host::art::try_art_store(cx)?;
            if let Some(path) = store.read(cx).ready_thumb(url) {
                return Some(img(path));
            }
            // The normal art scheduler is allowed to decode a local thumbnail,
            // never to request a remote one just because the Studio is open.
            if !url.starts_with("file:///") && !url.starts_with('/') {
                return None;
            }
            crate::host::components::art_img(url, if self.wide { 640 } else { 256 }, false, cx)
        });
        if let Some(image) = image {
            return image
                .size_full()
                .object_fit(ObjectFit::Cover)
                .into_any_element();
        }
        if self.wide {
            // The title may already occupy the foreground of a stacked banner.
            return canvas::art(self.fallback.0, self.fallback.1, true).into_any_element();
        }
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(cx.theme().secondary)
            .text_color(cx.theme().foreground)
            .child(div().max_w_full().truncate().child(self.game.title.clone()))
            .into_any_element()
    }
}

impl Sheet {
    pub(super) fn library_controls(&self, s: &State, cx: &Context<Self>) -> gpui_kit::Div {
        let mut line = h_flex().gap_1();
        let show = s.work.surface.is_some_and(|v| {
            matches!(
                v.template(),
                Some(
                    irori_packs::surfaces::Template::Game
                        | irori_packs::surfaces::Template::Home
                        | irori_packs::surfaces::Template::Library
                        | irori_packs::surfaces::Template::Launch
                )
            )
        });
        if !show || !cx.has_global::<crate::host::Models>() || crate::host::models::viewer_mode(cx)
        {
            return line;
        }
        let on = s.work.local.game(0).is_some();
        let empty = crate::host::models(cx)
            .library
            .read(cx)
            .snapshot
            .games
            .is_empty();
        let owner = cx.entity();
        line = line.child(
            button("studio-live", t("addons.lab.games"), on)
                .tip(t(if empty {
                    "addons.scene.empty"
                } else {
                    "addons.lab.private"
                }))
                .off(self.busy || empty && !on)
                .on_press(move |_, w, cx| {
                    owner.update(cx, |ed, cx| {
                        if let Some(s) = &mut ed.studio
                            && s.trying
                            && !ed.busy
                        {
                            s.work.local = if s.work.local.game(0).is_some() {
                                Library::default()
                            } else {
                                Library::open(cx)
                            };
                            if !on && s.work.local.games.is_empty() {
                                crate::host::toast::notify_warning(t("addons.scene.empty"), w, cx);
                            }
                            s.focus.focus(w, cx);
                            cx.notify();
                        }
                    })
                }),
        );
        if s.work.local.games.len() > 1 {
            for (id, symbol, next) in [("studio-previous", "‹", false), ("studio-next", "›", true)]
            {
                let owner = cx.entity();
                line = line.child(
                    button(id, symbol.into(), false)
                        .off(self.busy)
                        .tip(t(if next {
                            "ui.tour.next"
                        } else {
                            "settings.logs.source.app_previous"
                        }))
                        .on_press(move |_, w, cx| {
                            owner.update(cx, |ed, cx| {
                                if let Some(s) = &mut ed.studio
                                    && s.trying
                                    && !ed.busy
                                {
                                    let local = &mut s.work.local;
                                    let len = local.games.len();
                                    if len > 1 {
                                        local.cursor =
                                            (local.cursor + if next { 1 } else { len - 1 }) % len;
                                    }
                                    s.focus.focus(w, cx);
                                    cx.notify();
                                }
                            })
                        }),
                );
            }
        }
        line
    }
}

impl Library {
    pub(super) fn sample(&self, kind: Kind, height: f32) -> Option<gpui_kit::Div> {
        let game = self.game(0)?;
        match kind {
            Kind::Cover | Kind::Hero | Kind::Banner | Kind::Artwork => {
                self.picture(0, kind != Kind::Cover, height)
            }
            Kind::Information => Some(
                v_flex()
                    .p_2()
                    .gap_1()
                    .child(div().truncate().child(game.title.clone()))
                    .children(game.developer.clone().map(|d| div().truncate().child(d)))
                    .children(
                        game.description
                            .as_ref()
                            .map(|d| div().child(d.chars().take(260).collect::<String>())),
                    ),
            ),
            Kind::Media => Some(h_flex().w_full().gap_1().children(
                (0..3).filter_map(|i| self.picture(i, true, height).map(|d| d.flex_1())),
            )),
            _ => None,
        }
    }
}
