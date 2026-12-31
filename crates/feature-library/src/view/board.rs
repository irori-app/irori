//! A single native grid/list and bounded strips of already known games.
//! Width is measured outside the scrollable body to avoid breakpoint feedback.
use super::*;
use irori_ui::pack_theme::library::{LIMIT, feature, strip};
use irori_ui::pack_theme::{
    scene,
    scenes::{Deck, Kind, Legend, Region, Style, board::Sources, geometry::Viewport},
};

fn arcade_games(favourites: &[Arc<GameInfo>], games: &[Arc<GameInfo>]) -> Arc<[Arc<GameInfo>]> {
    let first = favourites.first();
    first
        .into_iter()
        .chain(
            games
                .iter()
                .filter(|g| first.is_none_or(|f| f.id() != g.id())),
        )
        .take(LIMIT)
        .cloned()
        .collect()
}

#[derive(Default)]
pub(super) struct Board {
    orbit_index: usize,
    pub orbit_game: Option<Arc<GameInfo>>,
    bounds: Size<Pixels>,
    deck: Option<Deck>,
    active: bool,
    recent: TopCache,
    favourites: TopCache,
    installed: Vec<Arc<GameInfo>>,
    last: Option<std::sync::Weak<[Arc<GameInfo>]>>,
    pub style: Style,
}
impl Board {
    pub fn picture(&self, shape: CoverShape) -> CoverShape {
        self.style.picture.unwrap_or_default().resolve(shape)
    }
    pub fn legend(&self) -> Legend {
        self.style.legend.unwrap_or_default()
    }
}

use irori_ui::pack_theme::scenes::{
    Prepared,
    templates::stage::{Layout, View},
};

fn selected_layout<'a>(
    doc: &'a Prepared,
    filter: &crate::filter::ViewFilter,
    width: f32,
) -> Option<&'a Layout> {
    use crate::filter::CategoryFilter;
    doc.cards.as_ref()?.layouts.iter().find(|l| {
        let s = &l.when;
        s.min_width.is_none_or(|n| width >= f32::from(n))
            && s.platform.as_ref().is_none_or(|name| {
                filter
                    .platform
                    .is_some_and(|os| os.as_str().eq_ignore_ascii_case(name))
                    || filter.systems.contains(name)
            })
            && s.collection.as_ref().is_none_or(|name| {
                filter.ext_collections.contains(name)
                    || filter.exo_collections.contains(name)
                    || (name == "favourites" && filter.favourites_only)
            })
            && s.category.as_ref().is_none_or(|name| {
                filter.smart_categories.contains(name)
                    || filter
                        .categories
                        .iter()
                        .any(|c| matches!(c,CategoryFilter::Named(n) if n==name))
            })
    })
}

impl LibraryView {
    pub(super) fn sync_board(&mut self, window: &Window, cx: &mut Context<Self>) {
        let request = scene::desktop("desktop.library", cx).and_then(|(s, p)| {
            if !p.layout {
                return None;
            }
            let mut f = scene::facts(window);
            if self.board.bounds.width > px(0.) {
                f.usable_rem = self.board.bounds.width / window.rem_size();
            }
            let mut style = s.native_style(p, Kind::Cards, f).unwrap_or_default();
            if let Some(v) = selected_layout(s, self.filters.read(cx).filter(), f.usable_rem)
                .and_then(|l| l.view)
            {
                style.deck = Some(match v {
                    View::List => Deck::List,
                    View::Grid => Deck::Grid,
                });
            }
            Some((style, s.board_enabled() || s.v2.is_some()))
        });
        let (style, active) = request.unwrap_or_default();
        let deck = style.deck;
        if self.board.deck != deck {
            if self.layout != LibraryLayout::Focus && !self.ui_prefs.library_auto_layout {
                let next = match deck {
                    Some(Deck::List) => LibraryLayout::List,
                    Some(Deck::Grid) => LibraryLayout::Grid,
                    _ => self.chosen_layout,
                };
                if self.layout != next {
                    self.layout = next;
                    self.scroll_to_focused();
                    if !self.compat_active() {
                        self.cancel_compat()
                    }
                }
            }
            self.board.deck = deck;
        }
        self.board.active =
            active && self.layout != LibraryLayout::Focus && !self.panels.drawer_open;
        self.board.style = if self.board.active {
            style
        } else {
            Style::default()
        };
        if !active && self.board.bounds.width > px(0.) {
            self.board = Board::default();
        }
    }
    pub(super) fn board_active(&self) -> bool {
        self.board.active && self.layout != LibraryLayout::Focus && !self.panels.drawer_open
    }
    fn board_measure_frame(&self, cx: &Context<Self>) -> gpui_kit::Div {
        let view = cx.entity().downgrade();
        let measure = canvas(
            move |b, _, cx| {
                view.update(cx, |this, cx| {
                    let old = this.board.bounds;
                    if (old.width - b.size.width).abs() > px(0.5)
                        || (old.height - b.size.height).abs() > px(0.5)
                    {
                        this.board.bounds = b.size;
                        cx.notify();
                    }
                })
                .ok();
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
        .size_full();
        div()
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .child(measure)
    }
    pub(super) fn render_board(
        &mut self,
        body: AnyElement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.board.orbit_game = None;
        let mut body_slot = Some(body);
        let sel = self
            .frame
            .games
            .get(self.focused_ix.unwrap_or_default())
            .or_else(|| self.frame.games.first())
            .cloned();
        let data = (
            self.frame.games.clone(),
            sel,
            SharedString::from(self.filters.read(cx).filter().query.clone()),
        );
        if let Some(el) = irori_ui::hooks::V2SceneInput::render_desktop(
            "desktop.library",
            data,
            Some(&mut body_slot),
            window,
            cx,
        ) {
            return el;
        }
        let body = body_slot.unwrap_or_else(|| div().into_any_element());
        let size = self.board.bounds;
        let width = size.width / window.rem_size();
        let height = size.height / window.rem_size();
        let frame = self.board_measure_frame(cx);
        let Some((scene, prefs)) = scene::desktop("desktop.library", cx) else {
            return body;
        };
        let wanted = scene.wanted_shelves();
        let lib = models(cx).library.read(cx);
        let visible =
            !self.frame.games.is_empty() && self.filters.read(cx).filter().query.trim().is_empty();
        use irori_settings_schema::LibraryTopSection as Top;
        let load = |c: &mut TopCache, setting| {
            c.get(setting, LIMIT, false, &lib.snapshot, &lib.user)
                .map(|(_, games)| games)
        };
        let recent = (visible && wanted[0])
            .then(|| load(&mut self.board.recent, Top::RecentlyPlayedInstalled))
            .flatten();
        let mut fav = (visible && wanted[1])
            .then(|| load(&mut self.board.favourites, Top::Favourites))
            .flatten();
        if visible
            && wanted[1]
            && fav.as_ref().is_none_or(|v| v.len() < 2)
            && scene::dashboard(cx).is_some_and(|p| {
                p.desk.presentation()
                    == irori_settings_schema::settings::widgets::Presentation::Arcade
            })
        {
            fav = Some(arcade_games(
                fav.as_deref().unwrap_or_default(),
                &self.frame.games,
            ));
        }
        if wanted[2] && visible {
            let current = Arc::downgrade(&self.frame.games);
            if !self
                .board
                .last
                .as_ref()
                .is_some_and(|prev| prev.ptr_eq(&current))
            {
                self.board.installed = self
                    .frame
                    .games
                    .iter()
                    .filter(|g| g.is_installed)
                    .take(LIMIT)
                    .cloned()
                    .collect();
                self.board.last = Some(current);
            }
        }
        let selected = self
            .frame
            .games
            .get(self.focused_ix.unwrap_or_default())
            .or_else(|| self.frame.games.first());
        let sources = Sources {
            selection: selected.is_some(),
            recent: recent.is_some(),
            favourites: fav.is_some(),
            installed: visible && !self.board.installed.is_empty(),
        };
        let plan = scene.choices(prefs).and_then(|choices| {
            scene.board(
                Viewport::content(width, 1.),
                height,
                scene::facts(window),
                &choices,
                sources,
            )
        });
        let Some(mut plan) = plan else {
            return frame
                .child(v_flex().size_full().child(body))
                .into_any_element();
        };
        let custom = selected_layout(scene, self.filters.read(cx).filter(), width);
        if let Some(spec) = custom {
            plan.arrange(spec, width);
        }
        let linked = scene::dashboard(cx)
            .is_some_and(|panel| panel.desk.stage.as_deref().is_some_and(|s| s.follow_orbit));
        let source = |region| match region {
            Region::Recent => recent.as_deref(),
            Region::Favourites => fav.as_deref(),
            Region::Installed => Some(self.board.installed.as_slice()),
            _ => None,
        };
        let orbit = custom.and_then(|l| l.orbit.as_ref());
        if linked
            && let Some(spec) = orbit
            && let Some(node) = plan.nodes.iter().find(|node| node.id == spec.node)
            && let Some(games) = source(node.style.region.unwrap_or_default())
            && games.len() >= 2
            && irori_ui::hooks::addons::hook(cx, |a| a.orbit).is_some()
            && node.rect.width - 2. * node.style.inset.unwrap_or_default() >= 16.
            && node.rect.height - 2. * node.style.inset.unwrap_or_default() >= 6.
        {
            self.board.orbit_index %= games.len().min(LIMIT);
            self.board.orbit_game = games.get(self.board.orbit_index).cloned();
        }
        let selected = self.board.orbit_game.as_ref().or(selected);
        let mut content = Some(body);
        let mut layout = frame;
        for node in plan.nodes.iter().filter(|p| !p.kind.container()) {
            let r = node.rect;
            let s = node.style;
            let inset = s.inset.unwrap_or_default();
            let (w, h) = (r.width - 2. * inset, r.height - 2. * inset);
            let area = v_flex()
                .absolute()
                .left(rems(r.x + inset))
                .top(rems(r.y + inset))
                .w(rems(w))
                .h(rems(h))
                .overflow_hidden();
            if node.kind == Kind::Cards {
                layout = layout.child(area.children(content.take()));
                continue;
            }
            let region = s.region.unwrap_or_default();
            let games = source(region);
            if region == Region::Space
                && let Some(panel) = scene::mounted(node.id, selected, false, cx)
            {
                layout = layout.child(area.child(panel));
            } else if let Some(games) = games {
                let shelf = if let Some(spec) = custom
                    .and_then(|l| l.orbit.as_ref())
                    .filter(|o| o.node == node.id)
                    && let Some(render) = irori_ui::hooks::addons::hook(cx, |a| a.orbit)
                    && games.len() >= 2
                    && w >= 16.
                    && h >= 6.
                {
                    let link: Option<irori_ui::hooks::addons::OrbitLink> =
                        if self.board.orbit_game.is_some() {
                            let weak = cx.entity().downgrade();
                            Some((
                                self.board.orbit_index,
                                std::rc::Rc::new(move |index, cx| {
                                    weak.update(cx, |this, cx| {
                                        this.board.orbit_index = index;
                                        cx.notify();
                                    })
                                    .ok();
                                }),
                            ))
                        } else {
                            None
                        };
                    render(spec, games, (w, h), prefs.motion, self.images.clone(), link)
                } else {
                    strip(node.id, region, s, games, w, h, cx)
                };
                layout = layout.child(area.child(shelf));
            } else if region != Region::Space
                && let Some(game) = selected
            {
                layout = layout.child(area.child(feature(node.id, game, region, s, w, h, cx)));
            }
        }
        layout.into_any_element()
    }
}

#[cfg(test)]
mod tests;
