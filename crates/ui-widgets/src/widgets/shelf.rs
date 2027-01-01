//! Opt-in, paged desktop library. The library owns the view across details
//! navigation and passes an immutable slice with its existing filters applied.
use super::*;
use crate::host::models::UserData;
use gpui_kit::{AnyView, FocusHandle, KeyDownEvent, Task, component::input::InputState};
use plan::{Card, Kind, Map};
mod art;
mod console;
pub mod edit;
pub mod plan;
mod view;
use edit::Command;

type Games = Arc<[Arc<GameInfo>]>;
pub fn library_shelf(
    slot: &mut Option<AnyView>,
    focus_grid: bool,
    panel: Arc<Panel>,
    games: Games,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let user = crate::host::models(cx).library.read(cx).user.clone();
    let view = if let Some(view) = slot.clone().and_then(|v| v.downcast::<Deck>().ok()) {
        view.update(cx, |s, cx| {
            if !Arc::ptr_eq(&s.games, &games)
                || !Arc::ptr_eq(&s.user, &user)
                || !Arc::ptr_eq(&s.panel, &panel)
            {
                let changed = *s.panel != *panel;
                let updated = !Arc::ptr_eq(&s.games, &games) || !Arc::ptr_eq(&s.user, &user);
                s.panel = panel;
                if changed {
                    s.live = None;
                    s.folder.clear();
                    s.page = 0;
                    s.cancel();
                }
                s.games = games;
                s.user = user;
                if changed || updated {
                    s.rebuild(cx)
                }
            }
            let cols = columns(w, &s.panel);
            if s.cols != cols {
                s.cols = cols;
                s.rebuild(cx);
            }
        });
        view
    } else {
        let view = cx.new(|cx| Deck::new(panel, games, user, w, cx));
        *slot = Some(view.clone().into());
        view
    };
    if focus_grid {
        view.read(cx).focus.clone().focus(w, cx);
    }
    view.into_any_element()
}
fn columns(w: &Window, panel: &Panel) -> usize {
    let size = crate::host::style::visible_size(w);
    let width = size.width / w.rem_size();
    if let Some(style) = panel.desk.shelf.console {
        return usize::from(style.columns).clamp(
            2,
            if width < 36. {
                3
            } else if width < 54. {
                4
            } else {
                6
            },
        );
    }
    if width < 36. {
        3
    } else if width < 54.
        || (panel.desk.presentation() == Presentation::Dashboard && size.width < size.height * 1.45)
    {
        4
    } else {
        6
    }
}

pub fn preview(panel: &Panel, w: &mut Window, cx: &mut App) -> Option<gpui_kit::AnyView> {
    let library = crate::host::models(cx).library.read(cx);
    let games: Games = library
        .snapshot
        .games
        .iter()
        .take(256)
        .filter(|g| !library.is_hidden(&g.id()))
        .take(96)
        .cloned()
        .collect();
    if games.is_empty() {
        return None;
    }
    let user = library.user.clone();
    let mut p = panel.clone();
    p.expand_links();
    Some(
        cx.new(|cx| {
            let mut deck = Deck::new(Arc::new(p), games, user, w, cx);
            deck.preview = true;
            deck
        })
        .into(),
    )
}

struct Deck {
    preview: bool,
    area: (f32, f32),
    games: Games,
    user: Arc<UserData>,
    panel: Arc<Panel>,
    live: Option<Entity<data::Live>>,
    local: Arc<Arrangement>,
    original: Arc<Arrangement>,
    undo: Vec<Arc<Arrangement>>,
    redo: Vec<Arc<Arrangement>>,
    map: Map,
    page: usize,
    cols: usize,
    folder: String,
    linking: Option<usize>,
    selected: usize,
    hover: Option<usize>,
    carry: Option<Card>,
    editing: bool,
    focus: FocusHandle,
    name: Entity<InputState>,
    error: Option<SharedString>,
    task: Option<Task<()>>,
    busy: bool,
    generation: u64,
    selection_key: Option<String>,
}
impl Deck {
    fn new(
        panel: Arc<Panel>,
        games: Games,
        user: Arc<UserData>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let local = crate::host::models(cx)
            .settings
            .read(cx)
            .app
            .ui
            .library_arrangement
            .clone()
            .filter(|v| v.valid())
            .unwrap_or_default();
        if let Some(store) = crate::host::art::try_art_store(cx) {
            cx.observe(&store, |_, _, cx| cx.notify()).detach()
        }
        let cols = columns(w, &panel);
        let mut s = Self {
            preview: false,
            area: (40., 20.),
            panel,
            games,
            user,
            local: local.clone(),
            original: local,
            undo: vec![],
            redo: vec![],
            live: None,
            cols,
            map: Map::default(),
            page: 0,
            linking: None,
            folder: String::new(),
            selected: 0,
            hover: None,
            carry: None,
            focus: cx.focus_handle().tab_stop(true),
            name: cx.new(|cx| InputState::new(w, cx)),
            editing: false,
            error: None,
            task: None,
            busy: false,
            generation: 0,
            selection_key: None,
        };
        s.rebuild(cx);
        s
    }
    fn sheet(&self) -> &[Place] {
        self.local.sheet(self.panel.desk.shelf.recipe)
    }
    fn cards(&self) -> &[Card] {
        self.map.pages.get(self.page).map_or(&[], Vec::as_slice)
    }
    fn active(&self) -> Option<Card> {
        self.cards()
            .iter()
            .find(|c| c.cell == self.selected)
            .copied()
    }
    fn saved(&self, c: Card) -> Option<&Place> {
        self.sheet().get(c.saved?)
    }
    fn usable(&self, c: Card) -> bool {
        self.editing
            || match c.kind {
                Kind::Empty => false,
                Kind::Personal => self.saved(c).is_some_and(|s| {
                    matches!(s.item, Item::Folder(_))
                        || s.stats
                        || self.map.targets.contains_key(&s.target)
                }),
                Kind::Widget(i) => self.panel.tiles.get(i).is_some_and(|t| {
                    t.parts.iter().any(|p| {
                        !matches!(
                            p.source,
                            Source::Decor | Source::Media | Source::Text | Source::Clock
                        )
                    })
                }),
                _ => true,
            }
    }
    fn focus_card(&mut self, c: Card) {
        self.hover = None;
        self.selected = c.cell;
        self.selection_key = if let Kind::Game(i, _) = c.kind {
            self.games.get(i).map(|g| g.key_str().to_string())
        } else {
            None
        };
    }
    fn rebuild(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        self.linking = None;
        self.hover = None;
        self.carry = None;
        let (panel, games, user, local) = (
            self.panel.clone(),
            self.games.clone(),
            self.user.clone(),
            self.local.clone(),
        );
        let (folder, cols, editing, key) = (
            self.folder.clone(),
            self.cols,
            self.editing,
            self.selection_key.clone(),
        );
        let compute = move || {
            let map = plan::build(&panel, &games, &user, &local, &folder, cols, editing);
            let pos = key.and_then(|k| {
                map.pages.iter().enumerate().find_map(|(page, list)| {
                    list.iter()
                        .find(
                            |c| matches!(c.kind,Kind::Game(i,_) if games[i].key_str().as_str()==k),
                        )
                        .map(|c| (page, c.cell))
                })
            });
            (map, pos)
        };
        // Bound immediate work to one small collection, including modal drafts.
        // Large and sparse layouts always run on the worker executor.
        self.task = None;
        if self.games.len() <= 32
            && self.sheet().len() <= 24
            && self.sheet().iter().all(|s| s.cell < 72)
        {
            let (map, pos) = compute();
            self.install(map, pos, cx);
            return;
        }
        let work = cx.background_executor().spawn(async move { compute() });
        self.map = Map::default();
        self.task = Some(cx.spawn(async move |this, cx| {
            let (map, pos) = work.await;
            if let Err(err) = this.update(cx, |s, cx| s.install(map, pos, cx)) {
                tracing::debug!("Library closed: {err:#}")
            }
        }));
        cx.notify();
    }
    fn install(&mut self, map: Map, pos: Option<(usize, usize)>, cx: &mut Context<Self>) {
        self.map = map;
        if let Some((page, cell)) = pos {
            self.page = page;
            self.selected = cell
        }
        self.page = self.page.min(self.map.pages.len().saturating_sub(1));
        if let Some(card) = self
            .active()
            .filter(|&c| self.usable(c))
            .or_else(|| self.cards().iter().copied().find(|&c| self.usable(c)))
        {
            self.focus_card(card)
        }
        cx.notify()
    }
    fn step(&mut self, step: isize) {
        let page = self
            .page
            .saturating_add_signed(step)
            .min(self.map.pages.len().saturating_sub(1));
        if page == self.page {
            return;
        }
        self.page = page;
        self.hover = None;
        self.selection_key = None;
        self.selected = usize::MAX;
        if let Some(c) = self.cards().iter().copied().find(|&c| self.usable(c)) {
            self.focus_card(c)
        }
    }
    fn enter(&mut self, folder: String, cx: &mut Context<Self>) {
        self.folder = folder;
        self.page = 0;
        self.selected = 0;
        self.selection_key = None;
        self.rebuild(cx);
    }
    fn activate(&mut self, c: Card, cx: &mut Context<Self>) {
        if self.editing {
            if self.link(c, cx) {
                return;
            }
            if let Some(src) = self.carry.take() {
                self.relocate(src, c, cx)
            }
            return;
        }
        match c.kind {
            Kind::Game(i, _) => navigate(Route::Game(self.games[i].id()), cx),
            Kind::Personal => {
                if let Some(s) = self.saved(c) {
                    if let Item::Folder(name) = &s.item {
                        self.enter(name.clone(), cx)
                    } else if s.stats {
                        navigate(Route::Stats, cx)
                    } else if let Some(&i) = self.map.targets.get(&s.target) {
                        navigate(Route::Game(self.games[i].id()), cx)
                    }
                }
            }
            Kind::Widget(i) => {
                let Some(live) = &self.live else { return };
                let n = self.part_index(i);
                let first = live
                    .read(cx)
                    .values
                    .get(n)
                    .and_then(|r| r.games.first())
                    .cloned();
                let p = &self.panel.tiles[i].parts[0];
                let same = first
                    .as_ref()
                    .zip(live.read(cx).selected.as_ref())
                    .is_some_and(|(a, b)| a.id() == b.id());
                match p.binding.as_ref().map_or(Action::Details, |b| b.click) {
                    Action::Stats => navigate(Route::Stats, cx),
                    Action::Next => live.update(cx, |s, cx| {
                        s.advance(n);
                        cx.notify()
                    }),
                    Action::Toggle if same => live.update(cx, |s, cx| {
                        s.selected = None;
                        cx.notify()
                    }),
                    Action::Inspect if same => {
                        if let Some(g) = first {
                            navigate(Route::Game(g.id()), cx)
                        }
                    }
                    Action::Inspect | Action::Toggle | Action::Select => {
                        live.update(cx, |s, cx| {
                            s.selected = first;
                            cx.notify()
                        })
                    }
                    Action::Details => {
                        if let Some(g) = first {
                            navigate(Route::Game(g.id()), cx)
                        } else if p.source == Source::Downloads {
                            navigate(Route::Downloads, cx)
                        } else {
                            navigate(Route::Stats, cx)
                        }
                    }
                }
            }
            Kind::Empty => {}
        }
    }
    fn part_index(&self, i: usize) -> usize {
        self.panel.tiles.iter().take(i).map(|t| t.parts.len()).sum()
    }
    fn key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        if k.modifiers.control || k.modifiers.platform || k.modifiers.alt {
            cx.propagate();
            return;
        }
        let dir = match k.key.as_str() {
            "up" => (0, -1),
            "down" => (0, 1),
            "left" => (-1, 0),
            "right" => (1, 0),
            _ => (0, 0),
        };
        match k.key.as_str() {
            "pageup" => self.step(-1),
            "pagedown" => self.step(1),
            "escape" if self.linking.is_some() => self.linking = None,
            "escape" if self.carry.is_some() => self.carry = None,
            "escape" if !self.folder.is_empty() => self.enter(String::new(), cx),
            "escape" if self.editing => self.act(Command::Cancel, w, cx),
            "enter" | "space" => {
                if let Some(c) = self.active() {
                    if self.editing && self.carry.is_none() && self.linking.is_none() {
                        self.carry = Some(c)
                    } else {
                        self.activate(c, cx)
                    }
                }
            }
            _ if dir != (0, 0) => {
                let best = self.active().and_then(|from| {
                    self.cards()
                        .iter()
                        .copied()
                        .filter(|&c| self.usable(c))
                        .filter_map(|c| from.direction(c, self.map.cols, dir).map(|d| (d, c)))
                        .min_by_key(|v| v.0)
                });
                if let Some((_, c)) = best {
                    self.focus_card(c)
                } else {
                    cx.propagate();
                    return;
                }
            }
            _ => {
                cx.propagate();
                return;
            }
        }
        cx.stop_propagation();
        cx.notify()
    }
}

trait PersonalSheet {
    const LIMIT: usize = 512;
    fn valid(&self) -> bool;
    fn sheet(&self, mode: Recipe) -> &[Place];
    fn edit(&mut self, mode: Recipe) -> &mut Vec<Place>;
}
impl PersonalSheet for Arrangement {
    fn valid(&self) -> bool {
        [&self.icons, &self.panel].iter().all(|v| {
            v.len() <= Self::LIMIT
                && v.iter().all(|s| {
                    s.cell < 1800
                        && s.size < 5
                        && s.folder.len() <= 128
                        && s.target.len() <= 1024
                        && (s.art.is_empty()
                            || s.art.len() == 16 && s.art.bytes().all(|b| b.is_ascii_hexdigit()))
                        && match &s.item {
                            Item::Game(id) | Item::Widget(id) => !id.is_empty() && id.len() <= 1024,
                            Item::Folder(name) => {
                                s.folder.is_empty() && !name.is_empty() && name.len() <= 128
                            }
                            Item::Media => !s.art.is_empty(),
                            Item::Space => true,
                        }
                })
        })
    }
    fn sheet(&self, mode: Recipe) -> &[Place] {
        if mode == Recipe::Icons {
            &self.icons
        } else {
            &self.panel
        }
    }
    fn edit(&mut self, mode: Recipe) -> &mut Vec<Place> {
        if mode == Recipe::Icons {
            &mut self.icons
        } else {
            &mut self.panel
        }
    }
}

#[cfg(test)]
mod tests;
