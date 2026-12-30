//! Preserve static fallbacks. The animation hub owns the single-frame cache,
//! decoding, app lifecycle and the global playback preference.
use super::*;
use gpui_kit::{Animation, AnimationExt as _, Img, Pixels, assets::IconName, component::Icon};
use irori_ui::components::art_img;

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

pub(super) fn picture(pic: Img, fit: ObjectFit, radius: Pixels) -> Img {
    pic.size_full()
        .object_fit(fit)
        .rounded(inner_radius(radius))
}

impl Deck {
    pub(super) fn moving(&self, w: &Window, cx: &App) -> Vec<usize> {
        let shelf = self.panel.desk.shelf;
        let global = irori_ui::models(cx)
            .settings
            .read(cx)
            .app
            .ui
            .animated_artwork;
        if self.editing
            || !w.is_visible()
            || !w.is_window_active()
            || irori_ui::style::reduce_motion(cx)
            || !global.animates(true)
        {
            return vec![];
        }
        let mut order = vec![];
        for &c in self.cards() {
            let active = self.selected == c.cell;
            let hover = self.hover == Some(c.cell);
            let Some((_, url)) = self.media_pair(c) else {
                continue;
            };
            if url.is_empty() {
                continue;
            }
            let mut mode = self.saved(c).map_or(Playback::Inherit, |s| s.play);
            if mode == Playback::Inherit {
                mode = shelf.playback
            }
            if allows(mode, active, hover) && global.animates(active || hover) {
                order.push((
                    if active {
                        0
                    } else if hover {
                        1
                    } else {
                        2
                    },
                    c.cell,
                ));
            }
        }
        order.sort_unstable();
        order
            .into_iter()
            .take(if shelf.economy { 1 } else { 4 })
            .map(|v| v.1)
            .collect()
    }
    fn media_pair(&self, c: Card) -> Option<(String, String)> {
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
        let path = |moving| media::path(key, moving).map(|p| p.to_string_lossy().into_owned());
        Some((path(false)?, path(true)?))
    }
    pub(super) fn title(&self, c: Card) -> SharedString {
        match c.kind {
            Kind::Game(i, _) => self.games[i].title.clone().into(),
            Kind::Widget(i) => caption(&self.panel.tiles[i].parts[0]),
            Kind::Personal => match self.saved(c) {
                Some(Place {
                    item: Item::Folder(name),
                    ..
                }) => name.clone().into(),
                Some(p) if p.item == Item::Media => {
                    if p.stats {
                        t("shell.nav.stats")
                    } else {
                        self.map.targets.get(&p.target).map_or_else(
                            || t("addons.widgets.media"),
                            |&i| self.games[i].title.clone().into(),
                        )
                    }
                }
                _ => t("addons.shelf.reserve"),
            },
            Kind::Empty => "＋".into(),
        }
    }
    pub(super) fn visual(
        &self,
        c: Card,
        width: f32,
        moving: bool,
        radius: Pixels,
        cx: &mut App,
    ) -> Div {
        let base = v_flex()
            .relative()
            .rounded(inner_radius(radius))
            .size_full()
            .overflow_hidden()
            .items_center()
            .justify_center();
        if let Some((still, url)) = self.media_pair(c) {
            let fit = if self.saved(c).is_some_and(|p| p.crop)
                || matches!(c.kind, Kind::Widget(i) if self.panel.tiles[i].layout.fit==Fit::Cover)
            {
                ObjectFit::Cover
            } else {
                ObjectFit::Contain
            };
            if moving
                && let Some(frame) = irori_ui::animated_backdrop::animated_art_frame(
                    &url,
                    (512, 512),
                    self.selected == c.cell || self.hover == Some(c.cell),
                    cx,
                )
            {
                return base.child(picture(img(frame), fit, radius));
            }
            return base.child(picture(img(std::path::PathBuf::from(still)), fit, radius));
        }
        match c.kind {
            Kind::Game(i, source) => {
                let game = &self.games[i];
                let wide = c.w > c.h;
                let icon = images::icon_path(game);
                let art = if wide {
                    game.wide_cover_art()
                } else if c.w > 1 {
                    game.art_square.as_deref().or_else(|| game.cover_art())
                } else {
                    icon.as_deref()
                };
                let photo = art
                    .and_then(|v| art_img(v, if c.w > 1 { 448 } else { 168 }, true, cx))
                    .or_else(|| game.cover_art().and_then(|v| art_img(v, 192, false, cx)));
                let mut d = if let Some(pic) = photo {
                    let fit =
                        if c.w == 1 && icon.is_some() && !self.saved(c).is_some_and(|p| p.crop) {
                            ObjectFit::Contain
                        } else {
                            ObjectFit::Cover
                        };
                    base.child(picture(pic, fit, radius))
                } else {
                    base.bg(cx.theme().primary.opacity(0.09)).child(
                        div()
                            .text_xl()
                            .font_semibold()
                            .child(game.title.chars().take(2).collect::<String>()),
                    )
                };
                let name = match source {
                    Some(Source::Pin) => Some(t("addons.shelf.favorite")),
                    Some(s) => Some(s.name()),
                    None if self.panel.desk.shelf.titles => Some(game.title.clone().into()),
                    _ => None,
                };
                if let Some(name) = name {
                    d = d.child(
                        div()
                            .absolute()
                            .left_1()
                            .bottom_1()
                            .right_1()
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
                let game = self.active().and_then(|c| {
                    if let Kind::Game(j, _) = c.kind {
                        self.games.get(j)
                    } else {
                        None
                    }
                });
                let mut tile = self.panel.tiles[i].clone();
                if tile.parts.iter().any(|p| p.source == Source::Media) {
                    tile.layout.motion = false
                }
                panel::embedded(
                    live,
                    &tile,
                    &self.panel.desk,
                    game,
                    self.part_index(i),
                    width,
                    cx,
                )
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
pub(super) fn effect(d: Div, c: Card, effect: Effect, cx: &App) -> AnyElement {
    if irori_ui::style::reduce_motion(cx) || effect == Effect::Outline {
        return d.into_any_element();
    }
    let primary = cx.theme().primary;
    d.with_animation(
        ("shelf-effect", c.cell),
        Animation::new(std::time::Duration::from_millis(185)),
        move |el, p| {
            let amplitude = (std::f32::consts::PI * p).sin();
            match effect {
                Effect::Zoom => el.m(rems(-0.17 * amplitude)),
                Effect::Glow => el
                    .border_color(primary.opacity(1. - amplitude * 0.5))
                    .shadow_md(),
                Effect::Lift => el.relative().top(rems(-0.24 * amplitude)),
                Effect::Swing => el
                    .relative()
                    .left(rems(0.17 * (p * std::f32::consts::TAU).sin() * amplitude)),
                Effect::Outline => el,
            }
        },
    )
    .into_any_element()
}
