//! Preserve static fallbacks. The animation hub owns the single-frame cache,
//! decoding, app lifecycle and the global playback preference.
use super::*;
use crate::host::components::art_img;
use gpui_kit::{Animation, AnimationExt as _, Img, Pixels, assets::IconName, component::Icon};
use std::borrow::Cow;

pub(super) fn allows(mode: Playback, focused: bool, hover: bool) -> bool {
    match mode {
        Playback::Still => false,
        Playback::Focus => focused,
        Playback::Hover => hover,
        Playback::Visible | Playback::Inherit => true,
    }
}

pub(super) const BORDER: Pixels = gpui_kit::px(2.);

// GPUI clips overflow to a rectangle. Round the actual image inside the stroke.
fn inner_radius(radius: Pixels) -> Pixels {
    (radius - BORDER).max(Pixels::ZERO)
}

// Apply the mask to the backing quad, the actual bitmap and the hover border.
pub(super) fn mask<T: gpui_kit::Styled>(d: T, shape: Mask, radius: Pixels) -> T {
    match shape {
        Mask::Native | Mask::Round => d.rounded(radius),
        Mask::Arch => d.rounded_t(radius).rounded_b(radius * 0.18),
        Mask::Cut => d.rounded_tl(radius).rounded_br(radius),
    }
}
pub(super) fn picture(pic: Img, fit: ObjectFit, radius: Pixels) -> Img {
    pic.size_full()
        .object_fit(fit)
        .rounded(inner_radius(radius))
}

// Only consider explicit animation formats, not extensionless store endpoints.
// The shared hub checks the bytes asynchronously (most WebPs are static).
fn animation_priority(url: &str) -> Option<u8> {
    let path = url.trim().split(['?', '#']).next()?;
    let ext = path.rsplit_once('.')?.1;
    if ext.eq_ignore_ascii_case("gif") {
        Some(0)
    } else if ext.eq_ignore_ascii_case("webp") {
        Some(1)
    } else {
        None
    }
}

pub(super) fn inherited<'a>(game: &'a GameInfo, c: Card, place: Option<&Place>) -> Option<&'a str> {
    if place.is_some_and(|p| !p.art.is_empty()) {
        return None;
    }
    let native = match (c.w, c.h) {
        (1, 1) => game.art_icon.as_deref().or(game.program_icon.as_deref()),
        (w, h) if w > h => game.art_wide.as_deref(),
        (w, h) if w == h => game.art_square.as_deref(),
        _ => None,
    };
    // Prefer a GIF over a possibly static WebP. Ties keep the tile's own format.
    [native, game.cover_art()]
        .into_iter()
        .flatten()
        .filter_map(|url| Some((animation_priority(url)?, url)))
        .min_by_key(|&(rank, _)| rank)
        .map(|(_, url)| url)
}

pub(super) type Frame = Arc<gpui_kit::RenderImage>;

impl Deck {
    pub(super) fn inherited_art(&self, c: Card) -> Option<&str> {
        let Kind::Game(i, _) = c.kind else {
            return None;
        };
        inherited(self.games.get(i)?, c, self.saved(c))
    }

    pub(super) fn moving(&self, w: &Window, cx: &mut App) -> Vec<(usize, Frame)> {
        let shelf = self.panel.desk.shelf;
        let global = crate::host::models(cx)
            .settings
            .read(cx)
            .app
            .ui
            .animated_artwork;
        if self.editing
            || !w.is_visible()
            || !w.is_window_active()
            || !global.animates(true)
            || crate::host::style::reduce_motion(cx)
        {
            return vec![];
        }
        let mut order = vec![];
        for &c in self.cards() {
            let active = self.selected == c.cell;
            let hover = self.hover == Some(c.cell);
            let mode = self.saved(c).map_or(Playback::Inherit, |s| s.play);
            let mode = if mode == Playback::Inherit {
                shelf.playback
            } else {
                mode
            };
            if !allows(mode, active, hover) || !global.animates(active || hover) {
                continue;
            }
            let (url, size) = if let Some(path) = self.media_path(c, true) {
                (Cow::Owned(path.to_string_lossy().into_owned()), 512)
            } else if let Some(url) = self.inherited_art(c) {
                (
                    Cow::Borrowed(url),
                    if c.w == 1 && c.h == 1 { 192 } else { 512 },
                )
            } else {
                continue;
            };
            let priority = if active {
                0
            } else if hover {
                1
            } else {
                2
            };
            order.push((priority, c.cell, url, size));
        }
        order.sort_unstable_by_key(|&(priority, cell, ..)| (priority, cell));
        order
            .into_iter()
            .filter_map(|(priority, cell, url, size)| {
                let slot: crate::host::animated_backdrop::ActiveArtwork =
                    crate::host::animated_backdrop::request_art_frame(
                        &url,
                        (size, size),
                        priority < 2,
                        cx,
                    )?;
                Some((cell, slot.frame))
            })
            // Reserve a slot for a frame still decoding, never for a static WebP.
            .take(if shelf.economy { 1 } else { 4 })
            .filter_map(|(cell, frame)| Some((cell, frame?)))
            .collect()
    }
    fn media_path(&self, c: Card, moving: bool) -> Option<std::path::PathBuf> {
        let key = match c.kind {
            Kind::Widget(i) => {
                let tile = self.panel.tiles.get(i)?;
                let part = tile.parts.first()?;
                if part.source != Source::Media || tile.parts.len() != 1 || part.binding.is_some() {
                    return None;
                }
                part.value.as_str()
            }
            _ => self.saved(c)?.art.as_str(),
        };
        media::path(key, moving)
    }
    pub(super) fn title(&self, c: Card) -> SharedString {
        match c.kind {
            Kind::Game(i, _) => self
                .games
                .get(i)
                .map_or_else(SharedString::default, |g| g.title.clone().into()),
            Kind::Widget(i) => self
                .panel
                .tiles
                .get(i)
                .and_then(|tile| tile.parts.first())
                .map_or_else(SharedString::default, caption),
            Kind::Personal => match self.saved(c) {
                Some(Place {
                    item: Item::Folder(name),
                    ..
                }) => name.clone().into(),
                Some(p) if p.item == Item::Media => {
                    if p.stats {
                        t("shell.nav.stats")
                    } else {
                        self.map
                            .targets
                            .get(&p.target)
                            .and_then(|&i| self.games.get(i))
                            .map_or_else(|| t("addons.widgets.media"), |g| g.title.clone().into())
                    }
                }
                _ => t("addons.shelf.reserve"),
            },
            Kind::Empty => "＋".into(),
        }
    }
    fn current_game(&self) -> Option<&Arc<GameInfo>> {
        let game = |c: &Card| match c.kind {
            Kind::Game(j, _) => self.games.get(j),
            _ => None,
        };
        self.cards()
            .iter()
            .find(|c| Some(c.cell) == self.hover)
            .and_then(game)
            .or_else(|| self.active().as_ref().and_then(game))
            .or_else(|| self.cards().iter().find_map(game))
    }
    pub(super) fn visual(
        &self,
        c: Card,
        width: f32,
        frame: Option<Frame>,
        radius: Pixels,
        cx: &mut App,
    ) -> Div {
        let stage = self.panel.desk.stage.as_deref();
        let shape = stage.map_or(Mask::Native, |s| s.mask);
        let shaped = |pic: Img, fit| {
            if shape == Mask::Native {
                picture(pic, fit, radius)
            } else {
                mask(pic.size_full().object_fit(fit), shape, inner_radius(radius))
            }
        };
        let base = mask(v_flex().relative(), shape, inner_radius(radius))
            .size_full()
            .overflow_hidden()
            .items_center()
            .justify_center();
        if let Some(still) = self.media_path(c, false) {
            let fit = if self.saved(c).is_some_and(|p| p.crop)
                || matches!(
                    c.kind,
                    Kind::Widget(i) if self.panel.tiles.get(i).is_some_and(|t| t.layout.fit == Fit::Cover)
                ) {
                ObjectFit::Cover
            } else {
                ObjectFit::Contain
            };
            if let Some(frame) = frame {
                return base.child(shaped(img(frame), fit));
            }
            return base.child(shaped(img(still), fit));
        }
        match c.kind {
            Kind::Game(i, source) => {
                let Some(game) = self.games.get(i) else {
                    return base;
                };
                let crop = self.saved(c).is_some_and(|p| p.crop);
                let photo = if let Some(frame) = frame {
                    Some((img(frame), !crop))
                } else {
                    game_photo(game, c, self.panel.desk.shelf.artwork, crop, cx)
                };
                let mut d = if let Some((pic, contain)) = photo {
                    let fit = if contain {
                        ObjectFit::Contain
                    } else {
                        ObjectFit::Cover
                    };
                    base.child(shaped(pic, fit))
                } else {
                    let quiet = matches!(
                        self.panel.desk.presentation(),
                        Presentation::Minimal | Presentation::ConsoleGrid
                    );
                    base.bg(cx.theme().primary.opacity(0.09)).child(
                        div()
                            .font_semibold()
                            .w_full()
                            .px_2()
                            .text_center()
                            .when_else(
                                quiet,
                                |d| d.text_sm().line_clamp(3).child(game.title.clone()),
                                |d| {
                                    d.text_xl()
                                        .child(game.title.chars().take(2).collect::<String>())
                                },
                            ),
                    )
                };
                if self.panel.desk.shelf.installed && game.is_installed {
                    d = d.child(
                        div()
                            .absolute()
                            .top_1()
                            .right_1()
                            .rounded_full()
                            .bg(cx.theme().background)
                            .text_color(cx.theme().foreground)
                            .px_1()
                            .text_xs()
                            .child(t("settings.addons.status.installed")),
                    );
                }
                let name = match source {
                    Some(Source::Pin) => Some(t("addons.shelf.favorite")),
                    Some(s) => Some(s.name()),
                    None if self.panel.desk.shelf.titles => Some(game.title.clone().into()),
                    _ => None,
                };
                if stage.is_some_and(|s| s.gradient)
                    && !crate::host::theme::reduce_transparency(cx)
                    && !crate::host::theme::system_contrast(cx)
                {
                    d = d.child(
                        mask(div().absolute().inset_0(), shape, inner_radius(radius)).bg(
                            gpui_kit::linear_gradient(
                                180.,
                                gpui_kit::linear_color_stop(
                                    cx.theme().background.opacity(0.),
                                    0.44,
                                ),
                                gpui_kit::linear_color_stop(
                                    cx.theme().background.opacity(0.63),
                                    1.,
                                ),
                            ),
                        ),
                    );
                }
                if let Some(name) = name {
                    d = d.child(
                        div()
                            .absolute()
                            .left_1()
                            .bottom_1()
                            .right_1()
                            .when(shape != Mask::Native, |el| {
                                el.left(radius * 0.62)
                                    .right(radius * 0.62)
                                    .bottom(radius * 0.18)
                            })
                            .text_sm()
                            .truncate()
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .bg(cx.theme().background.opacity(0.94))
                            .child(name),
                    )
                }
                d
            }
            Kind::Widget(i) => {
                let Some(live) = &self.live else { return base };
                let game = self.current_game();
                let Some(mut tile) = self.panel.tiles.get(i).cloned() else {
                    return base;
                };
                if tile.parts.iter().any(|p| p.source == Source::Media) {
                    tile.layout.motion = false
                }
                let content = panel::embedded(
                    live,
                    &tile,
                    &self.panel.desk,
                    game,
                    self.part_index(i),
                    (width, inner_radius(radius)),
                    cx,
                );
                if shape == Mask::Native {
                    content
                } else {
                    mask(content, shape, inner_radius(radius))
                }
            }
            Kind::Personal
                if self
                    .saved(c)
                    .is_some_and(|p| matches!(p.item, Item::Folder(_))) =>
            {
                base.gap_2()
                    .text_color(cx.theme().primary)
                    .child(Icon::new(IconName::Folder))
                    .child(div().max_w_full().truncate().text_sm().child(self.title(c)))
            }
            _ => base
                .text_color(cx.theme().muted_foreground)
                .child(if c.kind == Kind::Empty { "＋" } else { "▪" }),
        }
    }
}
pub(super) fn effect(d: Div, c: Card, shelf: Shelf, cx: &App) -> AnyElement {
    let effect = shelf.effect;
    if crate::host::style::reduce_motion(cx) || effect == Effect::Outline {
        return d.into_any_element();
    }
    let primary = cx.theme().primary;
    let preset = shelf.transition.unwrap_or(Transition {
        duration: 185,
        ..Default::default()
    });
    let time = u64::from(preset.duration) * u64::from(preset.repeat);
    let delay = u64::from(preset.delay);
    d.with_animation(
        ("shelf-effect", c.cell),
        Animation::new(std::time::Duration::from_millis(time + delay)),
        move |el, p| {
            let p = preset.progress((p * (time + delay) as f32 - delay as f32) / time as f32);
            let amplitude = (std::f32::consts::PI * p).sin() * f32::from(preset.intensity) / 100.;
            match effect {
                Effect::Zoom => el.m(rems(-0.17 * amplitude)),
                Effect::Glow => el
                    .border_color(primary.opacity((1. - amplitude * 0.5).clamp(0., 1.)))
                    .shadow_md(),
                Effect::Lift => el
                    .relative()
                    .top(rems(-0.24 * amplitude))
                    .border_color(primary.opacity((1. - amplitude * 0.25).clamp(0., 1.))),
                Effect::Swing => el
                    .relative()
                    .left(rems(0.17 * (p * std::f32::consts::TAU).sin() * amplitude)),
                Effect::Outline => el,
            }
        },
    )
    .into_any_element()
}

fn game_photo(
    game: &GameInfo,
    c: Card,
    selection: GameImage,
    crop: bool,
    cx: &mut App,
) -> Option<(Img, bool)> {
    let icon = images::icon_path(game);

    let art = match selection {
        GameImage::Cover => game.cover_art(),
        GameImage::Icon => icon.as_deref(),
        GameImage::Square => game.art_square.as_deref(),
        GameImage::Banner => game.wide_cover_art(),
        GameImage::Logo => game.art_logo.as_deref(),
        GameImage::Text => None,
        GameImage::Auto => {
            if c.w > c.h {
                game.wide_cover_art()
            } else if c.w > 1 {
                game.art_square.as_deref().or_else(|| game.cover_art())
            } else {
                icon.as_deref()
            }
        }
    };
    if selection == GameImage::Text {
        None
    } else {
        art.and_then(|v| art_img(v, if c.w > 1 { 448 } else { 168 }, true, cx))
            .or_else(|| game.cover_art().and_then(|v| art_img(v, 192, false, cx)))
            .map(|pic| {
                (
                    pic,
                    !crop
                        && (matches!(selection, GameImage::Logo | GameImage::Icon)
                            || selection == GameImage::Auto && c.w == 1 && icon.is_some()),
                )
            })
    }
}
