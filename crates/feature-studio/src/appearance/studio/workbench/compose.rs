//! Desktop-only board authoring. No live launcher data enters the design.
use super::*;
use crate::host::pack_theme::studio_art::region_title;
use gpui_kit::{Div, StatefulInteractiveElement as _, component::StyledExt as _, px, relative};
use irori_packs::share::studio::compose as model;
use model::{Change, PointKind, Selection, Value, edit, orbit_key, stage as layout_at};
use scenes::{
    Region,
    templates::{
        self,
        stage::{self, Layout, Orbit, View},
    },
};
mod board;
mod controls;
mod drag;
mod inspector;
mod layers;
#[cfg(test)]
mod tests;
const LIB: &str = "desktop.library";
#[derive(Clone, Copy, PartialEq, Default)]
enum Tool {
    #[default]
    Simple,
    Arrange,
    Orbit,
    Timing,
    Layers,
    Scope,
    Play,
}
struct Transition {
    start: Instant,
    pose: String,
    delta: i32,
}
type OrbitCache = std::cell::RefCell<Option<(u64, Vec<(usize, i32, [f32; 6])>)>>;
pub(in crate::appearance) struct Desk {
    // Pointer-down can invalidate the element before the first drag frame.
    origin: Rc<std::cell::Cell<gpui_kit::Point<gpui_kit::Pixels>>>,
    local: Option<local::Library>,
    sel: Selection,
    tool: Tool,
    input: Entity<InputState>,
    filter: usize,
    game: usize,
    installed: bool,
    fav: bool,
    played: bool,
    detail: Option<usize>,
    play: Option<Transition>,
    error: Option<SharedString>,
    drag: Option<(Scene, Selection)>,
    pending_drag: Option<Change>,
    drag_raf_scheduled: bool,
    orbit_cache: OrbitCache,
    revision: u64,
    confirm: Option<bool>,
    preset: bool,
    point: usize,
}
#[derive(Clone)]
enum Command {
    Close,
    Tool(Tool),
    Node(String),
    Pose(String),
    Step(usize),
    Path(Vec<usize>),
    Point(usize),
    Snap,
    Modify(Change),
    Rule(usize),
    Filter(usize),
    Create,
    Move(i32),
    Toggle,
    Pick(usize),
    Detail(usize),
    Played,
    Installed,
    Favourite,
    Confirm(bool),
    Cancel,
    Presets,
    Local,
}
impl From<Change> for Command {
    fn from(change: Change) -> Self {
        Self::Modify(change)
    }
}
impl Desk {
    fn new(doc: Option<&Scene>, w: &mut Window, cx: &mut Context<Sheet>) -> Self {
        let index = doc
            .and_then(|d| d.cards.as_ref())
            .and_then(|b| {
                b.layouts.iter().position(|l| {
                    let q = &l.when;
                    q.platform.is_none() && q.category.is_none() && q.collection.is_none()
                })
            })
            .unwrap_or(0);
        let input =
            cx.new(|cx| InputState::new(w, cx).placeholder(t("library.smart.name_placeholder")));
        let mut desk = Self {
            origin: Default::default(),
            local: None,
            sel: Selection {
                index,
                snap: true,
                ..Default::default()
            },
            tool: Tool::Simple,
            input,
            filter: 0,
            game: 0,
            installed: true,
            fav: true,
            played: true,
            detail: None,
            play: None,
            error: None,
            drag: None,
            pending_drag: None,
            drag_raf_scheduled: false,
            orbit_cache: std::cell::RefCell::new(None),
            revision: 0,
            confirm: None,
            preset: false,
            point: 0,
        };
        desk.reconcile(doc);
        desk
    }
    fn reconcile(&mut self, doc: Option<&Scene>) {
        self.drag = None;
        self.play = None;
        self.confirm = None;
        self.revision = self.revision.wrapping_add(1);
        let Some(doc) = doc else { return };
        let Some(b) = &doc.cards else { return };
        self.sel.index = self.sel.index.min(b.layouts.len().saturating_sub(1));
        let Some(l) = layout_at(doc, self.sel.index) else {
            return;
        };
        if !l.areas.contains_key(&self.sel.node) {
            self.sel.node = model::nodes(doc)
                .into_iter()
                .find(|(_, r)| r.is_none())
                .map(|p| p.0)
                .unwrap_or_default();
        }
        if let Some(o) = &l.orbit {
            self.sel.step = self.sel.step.min(o.steps.len().saturating_sub(1));
            if !o.states.contains_key(&self.sel.pose) {
                self.sel.pose = o.initial.clone();
            }
        } else if matches!(self.tool, Tool::Timing | Tool::Orbit) {
            self.tool = Tool::Arrange;
        }
        if let Some(r) = model::card_id(doc, l.view).and_then(|k| b.definitions.get(k))
            && (self.sel.path.is_empty() || model::get_part(&r.root, &self.sel.path).is_none())
        {
            self.sel.path = r.root.children.len().checked_sub(1).into_iter().collect();
        }
    }
    fn play(&mut self, doc: &Scene, delta: i32, toggle: bool, animate: bool) {
        self.game = (self.game as i32 + delta).rem_euclid(9) as usize;
        let Some(o) = layout_at(doc, self.sel.index).and_then(|l| l.orbit.as_ref()) else {
            return;
        };
        let key = orbit_key(o, &self.sel).to_string();
        let event = if toggle {
            stage::Event::Toggle
        } else if delta < 0 {
            stage::Event::Previous
        } else {
            stage::Event::Next
        };
        if let Some(k) = o.states.get(&key).and_then(|p| p.on.get(&event)) {
            self.sel.pose = k.clone();
        }
        self.play = (animate && !o.steps.is_empty()).then(|| Transition {
            start: Instant::now(),
            pose: key,
            delta,
        });
    }
}
impl Sheet {
    pub(in crate::appearance) fn visual_toggle(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.studio.is_none() {
            return;
        }
        if self.desk.take().is_none() {
            self.change_page(Page::Layout, w, cx);
            self.desk = Some(Box::new(Desk::new(
                self.session.current().scenes.get(LIB),
                w,
                cx,
            )));
        } else {
            self.sync_layout(cx);
            if let Some(s) = &self.studio {
                s.focus.focus(w, cx);
            }
        }
        cx.notify();
    }
    pub(in crate::appearance) fn sync_desk(&mut self) {
        if let Some(d) = &mut self.desk {
            d.reconcile(self.session.current().scenes.get(LIB));
        }
    }
    fn command(&mut self, cmd: Command, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(d) = &mut self.desk else { return };
        let old = self.session.current().scenes.get(LIB);
        d.error = None;
        d.drag = None;
        d.play = None;
        d.revision = d.revision.wrapping_add(1);
        let change = match cmd {
            Command::Local => {
                d.local = if d.local.is_some() {
                    None
                } else {
                    Some(local::Library::open(cx))
                };
                None
            }
            Command::Close => return self.visual_toggle(w, cx),
            Command::Presets => {
                d.preset = !d.preset;
                d.confirm = None;
                None
            }
            Command::Cancel => {
                d.confirm = None;
                None
            }
            Command::Confirm(clear) => {
                d.confirm = Some(clear);
                None
            }
            Command::Tool(t) => {
                d.tool = t;
                d.detail = None;
                d.confirm = None;
                d.preset = false;
                if t == Tool::Play {
                    d.sel.pose.clear();
                    d.game = 0;
                    d.reconcile(old);
                }
                None
            }
            Command::Node(key) => {
                d.sel.node = key;
                if d.tool == Tool::Simple {
                    d.tool = Tool::Arrange;
                }
                None
            }
            Command::Pose(key) => {
                d.sel.pose = key;
                None
            }
            Command::Point(i) => {
                d.point = i;
                None
            }
            Command::Step(i) => {
                d.sel.step = i;
                None
            }
            Command::Path(path) => {
                d.sel.path = path;
                None
            }
            Command::Snap => {
                d.sel.snap = !d.sel.snap;
                None
            }
            Command::Rule(i) => {
                d.detail = None;
                d.sel.index = i;
                d.sel.pose.clear();
                d.game = 0;
                d.reconcile(old);
                None
            }
            Command::Filter(i) => {
                d.filter = i;
                None
            }
            Command::Create => {
                let text = d.input.read(cx).value().trim().to_owned();
                let mut scope = stage::Scope::default();
                match d.filter {
                    0 => scope.platform = Some(text),
                    1 => scope.collection = Some(text),
                    _ => scope.category = Some(text),
                }
                Some(Change::Rule(scope))
            }
            Command::Installed => {
                d.installed = !d.installed;
                None
            }
            Command::Favourite => {
                d.fav = !d.fav;
                None
            }
            Command::Pick(i) => {
                d.game = i;
                d.detail = None;
                None
            }
            Command::Played => {
                d.played = !d.played;
                None
            }
            Command::Detail(i) => {
                d.detail = Some(i);
                None
            }
            Command::Move(_) | Command::Toggle => {
                if let Some(doc) = old {
                    let delta = if let Command::Move(i) = cmd { i } else { 0 };
                    d.play(
                        doc,
                        delta,
                        delta == 0,
                        !pack_theme::scene::safety(w, cx).immediate(),
                    );
                }
                None
            }
            Command::Modify(c) => Some(c),
        };
        if let Some(c) = change {
            let mut sel = d.sel.clone();
            let reset = matches!(c, Change::Start(_) | Change::Convert);
            let carousel = matches!(c, Change::Orbit(true));
            match edit(old, &mut sel, c) {
                Ok(next) => {
                    if reset {
                        d.preset = false;
                        d.tool = Tool::Simple;
                        sel.snap = true;
                    }
                    if carousel {
                        d.tool = Tool::Orbit;
                    }
                    d.sel = sel;
                    d.reconcile(Some(&next));
                    self.session.change(|design| {
                        design.scenes_mut().insert(LIB.into(), next);
                    });
                }
                Err(e) => {
                    tracing::debug!("library composition rejected: {e:#}");
                    d.error = Some(t("addons.share.wrong"));
                }
            }
        }
        cx.notify();
    }
}
