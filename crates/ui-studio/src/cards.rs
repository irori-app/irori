//! Shared, bounded desktop card renderer. Native hosts own every hit target.
use crate::host::GameInfo;
use crate::host::settings::CoverShape;
use crate::host::{
    components::GameCover,
    hooks::addons,
    i18n::{runner_name, t},
    models,
    pack_theme::scene,
};
use gpui_kit::{
    AnyElement, App, Div, Hsla, IntoElement, ParentElement as _, SharedString, Styled as _, Window,
    component::{ActiveTheme as _, StyledExt as _, h_flex},
    div,
    prelude::FluentBuilder as _,
    rems,
};
use gpui_kit::{ObjectFit, RenderOnce, StyledImage as _, img};
use irori_packs::scenes::{Facts, templates::*};
use std::sync::Arc;

use irori_packs::scenes::templates::stage::{Metric, Text};
struct Data<'a> {
    game: Option<&'a GameInfo>,
    title: SharedString,
    developer: Option<SharedString>,
    year: Option<SharedString>,
    store: SharedString,
    minutes: u64,
    progress: Option<f32>,
    favourite: bool,
    facts: Facts,
    badge: Option<AnyElement>,
    image: &'a dyn Fn(f32, f32, Shape) -> AnyElement,
}
struct Painter<'a> {
    data: Data<'a>,
    scale: f32,
    fg: Hsla,
    bg: Hsla,
    accent: Hsla,
    values: Values,
}
impl Data<'_> {
    fn metric(&self, field: Metric, width: f32) -> Option<f32> {
        match field {
            Metric::Minutes => Some(self.minutes as f32),
            Metric::Width => Some(width),
            Metric::Progress => self.progress,
            Metric::Year => self.year.as_deref()?.parse().ok(),
        }
    }
    fn text(&self, field: Text) -> Option<SharedString> {
        Some(match field {
            Text::Title => self.title.clone(),
            Text::Year => self.year.clone()?,
            Text::Developer => self.developer.clone()?,
            Text::Genre => self.game.map_or_else(
                || Some("Adventure".into()),
                |g| g.genres.first().cloned().map(Into::into),
            )?,
            Text::Publisher => self.game.map_or_else(
                || Some("Studio Alpha".into()),
                |g| g.publisher.clone().map(Into::into),
            )?,
            Text::Platform => self
                .game
                .map_or("linux", |g| {
                    g.installed_platform()
                        .unwrap_or_else(|| g.default_platform())
                        .as_str()
                })
                .into(),
            Text::Minutes => self.minutes.to_string().into(),
            Text::Percent => format!("{:.0}%", self.progress?.clamp(0., 100.)).into(),
        })
    }
}
impl Painter<'_> {
    fn visible(&self, p: &Part, w: f32) -> bool {
        let d = &self.data;
        let f = &d.facts;
        if let Some(l) = &p.layer
            && !l.accepts(|m| d.metric(m, w))
        {
            return false;
        }
        p.when.test(w, |s| match s {
            Signal::Installed => f.installed,
            Signal::Artwork => f.media,
            Signal::Played => d.minutes > 0,
            Signal::Favourite => d.favourite,
            Signal::Provider => f.provider,
            Signal::Developer => d.developer.is_some(),
            Signal::Wide => f.wide == Some(true),
            Signal::Selected => f.selected == Some(true),
            Signal::Focused => f.focused == Some(true),
            Signal::Year => d.year.is_some(),
        }) && if let Some(field) = p.layer.as_ref().and_then(|l| l.bind) {
            match field {
                Text::Title | Text::Minutes | Text::Platform => true,
                Text::Year => d.year.is_some(),
                Text::Developer => d.developer.is_some(),
                Text::Percent => d.progress.is_some(),
                Text::Publisher => d
                    .game
                    .is_none_or(|g| g.publisher.as_ref().is_some_and(|v| !v.is_empty())),
                Text::Genre => d.game.is_none_or(|g| !g.genres.is_empty()),
            }
        } else {
            match p.kind {
                Field::Developer => d.developer.is_some(),
                Field::Time => d.minutes > 0,
                Field::Progress => d.progress.is_some(),
                Field::Year => d.year.is_some(),
                Field::Star => d.favourite,
                Field::Badge => f.provider,
                _ => true,
            }
        }
    }
    fn label(&self, p: &Part) -> Div {
        let d = &self.data;
        let text: SharedString = if let Some(field) = p.layer.as_ref().and_then(|l| l.bind) {
            d.text(field).unwrap_or_default()
        } else {
            match p.kind {
                Field::Title => d.title.clone(),
                Field::Developer => d.developer.clone().unwrap_or_default(),
                Field::Year => d.year.clone().unwrap_or_default(),
                Field::Star => "★".into(),
                Field::Store => d.store.clone(),
                Field::Icon => "◆".into(),
                Field::Time => crate::host::format::playtime(d.minutes).into(),
                Field::Status => t(if d.facts.installed {
                    "library.caption.installed"
                } else {
                    "library.caption.not_installed"
                }),
                _ => SharedString::default(),
            }
        };
        let role = p.role.unwrap_or(if p.kind == Field::Title {
            Role::Primary
        } else {
            Role::Secondary
        });
        let color = match role {
            Role::Secondary => self.fg.opacity(0.78),
            Role::Accent if self.values.accent != Some(false) => self.accent,
            _ => self.fg,
        };
        div()
            .min_w_0()
            .truncate()
            .text_color(color)
            .text_size(rems(
                self.scale * if role == Role::Primary { 0.96 } else { 0.79 },
            ))
            .when(role == Role::Primary, |e| e.font_semibold())
            .when(role == Role::Label || p.anchor.is_some(), |e| {
                e.bg(self.bg.opacity(0.92))
                    .rounded_md()
                    .px(rems(0.4 * self.scale))
            })
            .child(text)
    }
    fn paint(&mut self, p: &Part, w: f32, h: f32) -> Div {
        let s = self.scale;
        let inset = p.inset.unwrap_or_default().min(w.min(h) * 0.45);
        let (w, h) = ((w - inset * 2.).max(0.1), (h - inset * 2.).max(0.1));
        let base = div()
            .relative()
            .flex()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .p(rems(inset * s))
            .when_some(p.layer.as_ref().and_then(|l| l.opacity), |el, a| {
                el.opacity(a)
            });
        match p.kind {
            Field::Cover => {
                if self.data.facts.media {
                    base.child((self.data.image)(
                        w * s,
                        h * s,
                        p.shape.unwrap_or(Shape::Wide),
                    ))
                } else {
                    let index = self.data.title.bytes().map(usize::from).sum::<usize>();
                    let art = crate::host::pack_theme::studio_art::sample(index);
                    base.child(
                        img(art.image(w > h))
                            .object_fit(ObjectFit::Cover)
                            .size_full()
                            .opacity(0.68),
                    )
                }
            }
            Field::Badge => base.children(self.data.badge.take()),
            Field::Progress => base.rounded_full().bg(self.fg.opacity(0.15)).child(
                div().h_full().bg(self.accent).w(gpui_kit::relative(
                    self.data.progress.unwrap_or_default().clamp(0., 100.) / 100.,
                )),
            ),
            Field::Stack | Field::Row | Field::Column => self.group(p, base, w, h),
            _ => base.items_center().child(self.label(p)),
        }
    }
    fn group(&mut self, p: &Part, base: Div, w: f32, h: f32) -> Div {
        let s = self.scale;
        let row = p.kind == Field::Row && p.stack_below.is_none_or(|v| w >= f32::from(v));
        let stacked = p.kind == Field::Stack;
        let gap = self.values.gap.or(p.gap).unwrap_or(0.25);
        let mut el = base
            .gap(rems(s * gap))
            .when(!row, |e| e.flex_col())
            .when(row, |e| {
                e.items_center()
                    .when(self.values.reverse == Some(true), |e| e.flex_row_reverse())
            });
        let mut free = if row { w } else { h };
        let mut fill = 0;
        let mut count = 0i32;
        let width = |v: &Part| {
            v.width
                .or_else(|| v.percent.map(|n| w * f32::from(n) / 100.))
        };
        let height = |v: &Part| {
            v.height.or(match v.kind {
                Field::Row | Field::Column | Field::Stack | Field::Cover => None,
                Field::Progress => Some(0.22),
                Field::Title => Some(1.4),
                _ => Some(1.15),
            })
        };
        for part in &p.children {
            if part.anchor.is_some() || !self.visible(part, w) {
                continue;
            }
            count += 1;
            if let Some(n) = if row { width(part) } else { height(part) } {
                free -= n
            } else {
                fill += 1
            }
        }
        free = ((free - gap * (count - 1).max(0) as f32) / fill.max(1) as f32).max(0.1);
        for part in &p.children {
            if !self.visible(part, w) {
                continue;
            }
            let cw = if p.kind == Field::Row && !row && part.percent.is_some() {
                w
            } else {
                width(part).unwrap_or(if row { free } else { w }).min(w)
            };
            let ch = height(part)
                .unwrap_or(if row || stacked { h } else { free })
                .min(h);
            let scale = part.layer.as_ref().and_then(|l| l.scale).unwrap_or(1.);
            let (cw, ch) = ((cw * scale).min(w), (ch * scale).min(h));
            let mut child = self.paint(part, cw, ch).w(rems(cw * s)).h(rems(ch * s));
            if let Some(a) = part.anchor {
                let [ax, ay] = part.layer.as_ref().and_then(|l| l.at).unwrap_or_default();
                let x = rems(((w - cw) * ax + part.x.unwrap_or_default()) * s);
                let y = rems(((h - ch) * ay + part.y.unwrap_or_default()) * s);
                child = child.absolute();
                child = if matches!(a, Corner::TopLeft | Corner::BottomLeft) {
                    child.left(x)
                } else {
                    child.right(x)
                };
                child = if matches!(a, Corner::TopLeft | Corner::TopRight) {
                    child.top(y)
                } else {
                    child.bottom(y)
                };
            }
            el = el.child(child);
        }
        el
    }
    fn draw(mut self, recipe: &Recipe, (w, h): (f32, f32)) -> Option<AnyElement> {
        if !self.visible(&recipe.root, w) || w <= 0. || h <= 0. {
            return None;
        }
        let color = if self.values.accent == Some(false) {
            self.fg.opacity(0.04)
        } else {
            self.accent.opacity(0.085)
        };
        Some(
            self.paint(&recipe.root, w, h)
                .w(rems(w * self.scale))
                .max_w_full()
                .h(rems(h * self.scale))
                .rounded_md()
                .bg(color)
                .into_any_element(),
        )
    }
}

pub fn named(
    game: &Arc<GameInfo>,
    name: &str,
    size: (f32, f32),
    state: (bool, bool),
    image: Option<irori_packs::desktop::ImageSpec>,
    cx: &App,
) -> Option<AnyElement> {
    draw_live(
        game,
        Slot::Shelf,
        size,
        state,
        None,
        cx,
        Some((name, image)),
    )
}
pub fn live(
    game: &Arc<GameInfo>,
    slot: Slot,
    size: (f32, f32),
    state: (bool, bool),
    window: Option<&Window>,
    cx: &App,
) -> Option<AnyElement> {
    draw_live(game, slot, size, state, window, cx, None)
}
fn draw_live(
    game: &Arc<GameInfo>,
    slot: Slot,
    size: (f32, f32),
    (active, selected): (bool, bool),
    window: Option<&Window>,
    cx: &App,
    named: Option<(&str, Option<irori_packs::desktop::ImageSpec>)>,
) -> Option<AnyElement> {
    let name = named.map(|n| n.0);
    let (prepared, choice) = scene::desktop(
        if slot == Slot::Game {
            "desktop.game"
        } else {
            "desktop.library"
        },
        cx,
    )?;
    if !choice.layout {
        return None;
    }
    let book = prepared.cards.as_deref()?;
    let image = named.and_then(|n| n.1).unwrap_or_else(|| {
        crate::widgets::images::resolve(
            cx,
            match slot {
                Slot::Game => "game",
                Slot::Grid => "grid",
                Slot::List => "list",
                Slot::Shelf => "shelf",
                Slot::Feature => "feature",
                Slot::Details => "details",
            },
            name.or_else(|| book.bindings.get(&slot).map(|b| b.use_id.as_str())),
        )
    });
    let (recipe, values) = if let Some(name) = name {
        let r = book.definitions.get(name)?.as_ref();
        (r, r.defaults)
    } else {
        book.resolve(slot)?
    };
    let id = game.id();
    let lib = models(cx).library.read(cx);
    let badge = if values.badges != Some(false) && recipe.root.contains(Field::Badge) {
        let badges = addons::named_badge(&id, recipe.provider.as_deref().unwrap_or(""), cx);
        (!badges.is_empty()).then(|| h_flex().children(badges).into_any_element())
    } else {
        None
    };
    let facts = Facts {
        focused: Some(active),
        selected: Some(selected),
        usable_rem: size.0,
        wide: Some(size.0 >= size.1 * 1.7),
        media: game.wide_cover_art().is_some() || game.cover_art().is_some(),
        installed: game.is_installed,
        provider: badge.is_some(),
        ..Default::default()
    };
    let data = Data {
        game: Some(game),
        title: game.title.clone().into(),
        developer: game
            .developer
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(|s| s.to_owned().into()),
        store: runner_name(game.runner_ref()),
        year: lib
            .snapshot
            .release_date(game)
            .and_then(|s| s.get(..4))
            .map(|s| s.to_owned().into()),
        minutes: lib.playtime_minutes(&id),
        progress: models(cx)
            .statuses
            .read(cx)
            .get(&id)
            .and_then(|s| s.progress.and_then(|p| p.percent)),
        favourite: lib.user.favourites.contains(&id.key()),
        facts,
        badge,
        image: &|w, h, shape| {
            GameCover::new(game.clone())
                .image(image)
                .shape(match shape {
                    Shape::Portrait => CoverShape::Portrait,
                    Shape::Wide => CoverShape::Banner,
                    Shape::Square => CoverShape::Square,
                })
                .width(rems(w))
                .height(rems(h))
                .animated_active(active || selected)
                .into_any_element()
        },
    };
    let accent = cx.theme().primary;
    let content = Painter {
        data,
        scale: 1.,
        accent,
        fg: cx.theme().foreground,
        bg: cx.theme().background,
        values,
    }
    .draw(recipe, size)?;
    if choice.motion
        && let Some((trigger, seq)) = [
            (Trigger::Focus, active),
            (Trigger::Selection, selected),
            (Trigger::State, true),
        ]
        .into_iter()
        .find_map(|(t, yes)| {
            yes.then(|| recipe.on.get(&t))
                .flatten()
                .map(|name| (t, name))
        })
        && let Some(rule) = book.sequences.get(seq)
    {
        let key = SharedString::from(format!(
            "component-{slot:?}-{name:?}-{trigger:?}-{seq}-{}-{}",
            id.key(),
            facts.installed
        ));
        if let Some(win) = window {
            return Some(scene::animate(
                content,
                key,
                rule.start(facts, 0, scene::safety(win, cx)),
                accent,
                false,
            ));
        }
        return Some(
            Sequence {
                content,
                key,
                rule: rule.clone(),
                facts,
                accent,
            }
            .into_any_element(),
        );
    }
    Some(content)
}

// Board regions are assembled with an App reference. Resolve window
// accessibility settings at paint time, only for a requested sequence.
#[derive(IntoElement)]
struct Sequence {
    content: AnyElement,
    key: SharedString,
    rule: irori_packs::scenes::motion::Rule,
    facts: Facts,
    accent: Hsla,
}
impl RenderOnce for Sequence {
    fn render(self, win: &mut Window, cx: &mut App) -> impl IntoElement {
        let play = self.rule.start(self.facts, 0, scene::safety(win, cx));
        scene::animate(self.content, self.key, play, self.accent, false)
    }
}

pub(crate) fn preview(
    (r, values): (&Recipe, Values),
    size: (f32, f32),
    scale: f32,
    (bg, fg, accent): (gpui_kit::Rgba, gpui_kit::Rgba, Hsla),
    (title, game): (SharedString, Option<&GameInfo>),
    image: &dyn Fn(f32, f32, Shape) -> AnyElement,
) -> Option<AnyElement> {
    preview_state(
        (r, values),
        size,
        scale,
        (bg, fg, accent),
        (title, game),
        image,
        SampleState::default(),
    )
}
#[derive(Default)]
pub(crate) struct SampleState {
    pub installed: Option<bool>,
    pub favourite: Option<bool>,
    pub selected: Option<bool>,
    pub played: Option<bool>,
}
pub(crate) fn preview_state(
    (r, values): (&Recipe, Values),
    size: (f32, f32),
    scale: f32,
    (bg, fg, accent): (gpui_kit::Rgba, gpui_kit::Rgba, Hsla),
    (title, game): (SharedString, Option<&GameInfo>),
    image: &dyn Fn(f32, f32, Shape) -> AnyElement,
    state: SampleState,
) -> Option<AnyElement> {
    let data = Data {
        game,
        title,
        image,
        facts: Facts {
            selected: state.selected,
            installed: state
                .installed
                .unwrap_or_else(|| game.is_none_or(|g| g.is_installed)),
            media: game.is_none_or(|g| g.wide_cover_art().is_some() || g.cover_art().is_some()),
            wide: Some(size.0 >= size.1 * 1.7),
            ..Default::default()
        },
        developer: game.map_or_else(
            || Some("Studio Alpha".into()),
            |g| g.developer.clone().map(Into::into),
        ),
        store: game.map_or_else(|| "GOG".into(), |g| runner_name(g.runner_ref())),
        year: game.map_or_else(
            || Some("2026".into()),
            |g| {
                g.release_date
                    .as_deref()?
                    .get(..4)
                    .map(|y| y.to_owned().into())
            },
        ),
        minutes: if state.played.unwrap_or(game.is_none()) {
            94
        } else {
            0
        },
        progress: game.is_none().then_some(72.),
        favourite: state.favourite.unwrap_or(game.is_none()),
        badge: None,
    };
    Painter {
        data,
        scale,
        fg: fg.into(),
        bg: bg.into(),
        accent,
        values,
    }
    .draw(r, size)
}
