//! Editor-only state. Neither a screen nor its pack keeps a live editor.
//! Build the inspector and preflight commands on change, outside drawing.
use super::*;
use irori_packs::{
    PackTarget,
    scenes::{
        self, Conditions, Edit, Facts, Kind, Node, Prepared, Preset, Scene, Style, WidthControl,
        geometry::{self, Viewport},
        motion::{Event, Rule},
    },
    surfaces::Surface,
};
use irori_ui::theme_registry::screens;
use std::time::Instant;
const MENU_ROWS: usize = 4;

mod canvas;
mod chrome;
mod compare;
pub(super) mod fit;
mod flow;
mod focus;
mod gallery;
mod local;
mod market;
mod shelf;
pub(super) use compare::Comparison;
mod commands;
mod compact;
mod dashboard;
use compact::Area;
mod details;
mod gesture;
mod group;
mod inspector;
mod visual;
use inspector::Section;
pub(super) mod looks;
mod overview;
mod resize;
pub(super) mod samples;
mod scrub;
mod swatch;
#[cfg(test)]
mod tests;
mod variants;
mod view;
mod width;
pub(super) use view::Menu;

#[derive(Clone, Copy, Default, PartialEq)]
enum MotionTool {
    #[default]
    Style,
    Timeline,
    Conditions,
}
impl MotionTool {
    fn toggle(&mut self, tool: Self) {
        *self = if *self == tool { Self::Style } else { tool };
    }
}
#[derive(Clone, Copy, Default, PartialEq)]
enum Pane {
    #[default]
    Design,
    Structure,
    Motion,
    Preview,
}
#[derive(Clone, Copy, Default, PartialEq)]
enum Sample {
    #[default]
    Normal,
    Uninstalled,
    Long,
    Missing,
    Offline,
    NoAchievements,
    Empty,
    Loading,
    Error,
    Focus,
}
impl Sample {
    fn installed(self) -> bool {
        !matches!(self, Self::Uninstalled | Self::Empty)
    }
}
#[derive(Clone, Copy, Default, PartialEq)]
enum Play {
    #[default]
    Stop,
    Running(Instant, bool),
    Still(u64),
}
impl Play {
    fn elapsed(self) -> Option<u64> {
        match self {
            Self::Running(start, slow) => {
                Some((start.elapsed().as_millis() / if slow { 4 } else { 1 }) as u64)
            }
            Self::Still(ms) => Some(ms),
            Self::Stop => None,
        }
    }
}

#[derive(Clone, PartialEq)]
enum Action {
    Project(flow::ProjectEdit),
    ReadOnly,
    Styles,
    Outline,
    Fold(Section),
    FoldAll(bool),
    Options,
    Pick(String),
    Mark(String),
    Unmark,
    Align(bool, u8),
    Destinations,
    Screen(Surface),
    Mode(bool),
    Pane(Pane),
    Start(Preset),
    CompleteScreens,
    Restore,
    Legacy,
    Change(Edit),
    Portable,
    Variant(Option<String>),
    Shared,
    Event(Event),
    Timeline,
    Conditions,
    Track(Rule),
    CopyTiming(Rule),
    Sample(Sample),
    Width(u16),
    AdjustWidth(u16),
    ExactWidth,
    Zoom(u16),
    ActualSize,
    Pan(i8, i8),
    Light,
    Original,
    Play(Play),
    Pause,
    ClearExtras,
    Details,
    Finish(bool),
}

#[derive(Clone, PartialEq)]
struct OptionButton {
    label: SharedString,
    action: Action,
    active: bool,
    draggable: bool,
    layer: Option<(SharedString, usize, Kind)>,
    art: Option<gallery::Art>,
    detail: bool,
    section: Option<Section>,
    visual: Option<visual::Field>,
    error: Option<SharedString>,
    // The value in a stepper can be inherited even while the surrounding
    // variant is selected. Only explicit values have a reset action.
    origin: Option<SharedString>,
    hint: Option<SharedString>,
}
impl OptionButton {
    fn hint(&self) -> SharedString {
        self.hint
            .as_ref()
            .or(self.error.as_ref())
            .unwrap_or(&self.label)
            .clone()
    }

    fn unavailable(label: impl Into<SharedString>, reason: &str) -> Self {
        let mut b = Self::new(label, Action::ReadOnly, false);
        b.error = Some(t(reason));
        b
    }

    fn read_only(&self) -> bool {
        matches!(self.action, Action::ReadOnly)
    }
    fn new(label: impl Into<SharedString>, action: Action, active: bool) -> Self {
        Self {
            label: label.into(),
            action,
            active,
            draggable: false,
            layer: None,
            art: None,
            detail: false,
            section: None,
            visual: None,
            error: None,
            origin: None,
            hint: None,
        }
    }
}
type Row = Vec<OptionButton>;

/// Reuse the resolved default controls across animation frames. Current and
/// original each own their choices so comparison never reuses stale overrides.
struct PreviewScene {
    doc: Prepared,
    choices: geometry::Choices,
}

impl PreviewScene {
    fn new(doc: Prepared) -> Self {
        let choices = doc.choices(&Default::default()).unwrap_or_default();
        Self { doc, choices }
    }
}

#[derive(Default)]
pub(super) struct Workspace {
    pub(super) legacy: bool,
    revision: u64,
    grip_start: resize::Start,
    clip_start: Rc<std::cell::Cell<Option<(u16, scrub::Part)>>>,
    projection: std::rc::Weak<gesture::Projection>,
    destinations: bool,
    styles: bool,
    outline: bool,
    options_open: bool,
    folded: u8,
    expanded: bool,
    guides: bool,
    demo: gallery::Demo,
    local: local::Library,
    form: Option<details::Details>,
    compact: compact::Compact,
    inspector_scroll: gpui_kit::ScrollHandle,
    timeline_scroll: gpui_kit::ScrollHandle,
    page_scroll: gpui_kit::ScrollHandle,
    reveal_command: std::cell::Cell<bool>,
    last_viewport: std::cell::Cell<Option<gpui_kit::Size<f32>>>,
    canvas_scroll: gpui_kit::ScrollHandle,
    reveal: std::cell::Cell<bool>,
    actual_size: bool,
    source: Option<PreviewScene>,
    advanced: bool,
    pub(super) surface: Option<Surface>,
    selected: String,
    marked: group::Selection,
    pane: Pane,
    variant: Option<String>,
    shared: bool,
    event: Option<Event>,
    audition: Option<Event>,
    timing: Option<Rule>,
    motion_tool: MotionTool,
    sample: Sample,
    art_index: usize,
    light: bool,
    swatches: swatch::Swatches,
    pub(super) original: bool,
    zoom: u16,
    pub(super) preset_width: Option<u16>,
    play: std::cell::Cell<Play>,
    cursor: Option<(usize, usize)>,
    rows: Vec<Row>,
    menu: Rc<[Row]>,
    prepared: Option<PreviewScene>,
    problem: Option<SharedString>,
}

impl Workspace {
    fn playback(&self, action: Action, w: &Window, cx: &App) {
        let policy = irori_ui::pack_theme::scene::safety(w, cx);
        let play = if self.pane != Pane::Motion || self.legacy || policy.immediate() {
            Play::Stop
        } else {
            match action {
                Action::Play(Play::Running(_, slow)) => Play::Running(Instant::now(), slow),
                Action::Play(sample) => sample,
                Action::Pause => self.play.get().elapsed().map_or(Play::Stop, Play::Still),
                _ => return,
            }
        };
        self.play.set(play);
    }
}

// Both display and dispatch receive the registry filtered by draft scope.
// Never shadow opaque scenes retained from a newer version of the editor.
fn missing_screens(d: &Design, list: &[Surface]) -> Vec<Surface> {
    let reserved = d.exclusions();
    list.iter()
        .copied()
        .filter(|s| {
            s.template().is_some()
                && !d.scenes.contains_key(s.id)
                && !reserved
                    .iter()
                    .any(|key| key.strip_prefix("scenes.") == Some(s.id))
        })
        .collect()
}

fn complete_screens(d: &mut Design, list: &[Surface]) {
    for s in missing_screens(d, list) {
        if let Some(template) = s.template() {
            let mut scene = Preset::Compact.scene(template);
            // Start with every native block and no unsolicited animation.
            scene.motion = None;
            scene.options = Default::default();
            if scene.prepare(s.id).is_ok() {
                d.scenes_mut().insert(s.id.to_owned(), scene);
            }
        }
    }
}

fn available(scope: Scope, cx: &App) -> Vec<Surface> {
    let mut targets: Vec<_> = screens(cx)
        .into_iter()
        .flat_map(|r| r.editable())
        .filter(|s| scope.desktop() && s.id.starts_with("desktop."))
        .collect();
    // Keep the primary destinations first when a new route sorts before Game.
    targets.sort_by_key(|s| {
        matches!(
            s.template(),
            Some(irori_packs::surfaces::Template::Dashboard)
        )
    });
    targets
}

impl Workspace {
    fn facts(&self) -> Facts {
        if let Some(game) = self.local.game(0) {
            return Facts {
                installed: game.is_installed,
                media: game.hero_art().is_some(),
                ..Default::default()
            };
        }
        Facts {
            media: !matches!(
                self.sample,
                Sample::Missing | Sample::Empty | Sample::Loading | Sample::Error
            ),
            installed: self.sample.installed(),
            provider: !matches!(self.sample, Sample::Offline | Sample::Empty),
            achievements: !matches!(self.sample, Sample::NoAchievements | Sample::Empty),
            ..Default::default()
        }
    }
    fn reload(&mut self, original: &Design, d: &Design, width: u16, cx: &App) {
        self.load_screens(original, d, width, available(d.draft.scope, cx), cx);
    }
    fn choose_surface(&mut self, d: &Design, list: &[Surface]) {
        self.surface = self
            .surface
            .filter(|s| list.contains(s))
            .or_else(|| list.iter().find(|s| d.scenes.contains_key(s.id)).copied())
            .or_else(|| {
                list.iter()
                    .find(|s| {
                        matches!(
                            s.template(),
                            Some(
                                irori_packs::surfaces::Template::Game
                                    | irori_packs::surfaces::Template::Home
                            )
                        )
                    })
                    .copied()
            })
            .or_else(|| list.first().copied());
    }
    fn load_screens(
        &mut self,
        original: &Design,
        d: &Design,
        width: u16,
        list: Vec<Surface>,
        cx: &App,
    ) {
        self.choose_surface(d, &list);
        self.demo.clear();
        self.revision = self.revision.wrapping_add(1);
        self.projection = Default::default();
        self.rows.clear();
        self.audition = None;
        self.source = None;
        self.prepared = None;
        let Some(surface) = self.surface else {
            self.menu = Default::default();
            self.legacy = true;
            return;
        };
        if self.zoom == 0 {
            self.zoom = 100;
        }
        self.source = original
            .scenes
            .get(surface.id)
            .and_then(|scene| scene.prepare(surface.id).ok())
            .map(PreviewScene::new);
        let scene = d.scenes.get(surface.id);
        if let Some(scene) = scene {
            match scene.prepare(surface.id) {
                Ok(prepared) => self.prepared = Some(PreviewScene::new(prepared)),
                Err(err) => self.problem = Some(format!("{err:#}").into()),
            }
        }
        if let Some(doc) = scene.and_then(|s| s.composition.as_ref())
            && doc.root.find(&self.selected).is_none()
        {
            self.selected = doc.root.find("cover").unwrap_or(&doc.root).id.clone();
        }

        self.commands(d, width, list, surface, cx);
        if let Some(p) = &mut self.prepared {
            p.choices.selected = self.variant.clone();
        }
        self.rows.retain(|r| !r.is_empty());
        let grouped = self.inspector_active();
        // Prepare contextual labels on changes only. The focused controller
        // caption and the pointer/accessibility hint use the same text.
        for row in &mut self.rows {
            let Some(value) = row.iter().find_map(|b| {
                b.origin
                    .as_ref()
                    .map(|source| format!("{} · {source}", b.label))
            }) else {
                continue;
            };
            for b in row {
                let mut hint =
                    if grouped && b.active && b.origin.is_some() && b.label.ends_with(" ↺") {
                        format!("{} · {value}", t("bigpicture.perf.reset"))
                    } else {
                        value.clone()
                    };
                if b.origin.is_none() {
                    hint.push_str(" · ");
                    if b.label.as_ref() == "↺" {
                        hint.push_str(&t("bigpicture.perf.reset"));
                    } else {
                        hint.push_str(&b.label);
                    }
                }
                if let Some(error) = &b.error {
                    hint.push_str(" · ");
                    hint.push_str(error);
                }
                b.hint = Some(hint.into());
            }
        }
        // Only these rows sit above the scroller. Keep a single snapshot
        // for the view instead of cloning every command on every key press.
        let menu = &self.rows[..self.rows.len().min(MENU_ROWS)];
        if self.menu.as_ref() != menu {
            self.menu = menu.into();
        }
        if let Some((row, col)) = self.cursor {
            self.reveal_command.set(true);
            let row = row.min(self.rows.len().saturating_sub(1));
            self.cursor = self
                .rows
                .get(row)
                .map(|r| self.visible_field((row, col.min(r.len().saturating_sub(1)))));
        }
    }
}

impl Sheet {
    pub(in crate::appearance) fn stop_preview(&mut self) -> bool {
        self.studio.as_ref().is_some_and(|s| {
            let demo = s.work.demo.clear();
            s.work.play.take() != Play::Stop || demo
        })
    }

    pub(in crate::appearance) fn editing_details(&self) -> bool {
        self.studio
            .as_ref()
            .is_some_and(|s| s.pane == Page::Layout && s.work.form.is_some())
    }

    pub(super) fn sync_layout(&mut self, cx: &App) {
        if let Some(s) = &mut self.studio {
            s.work.play.set(Play::Stop);
            s.work.demo.clear();
            if matches!(s.pane, Page::Compare | Page::Start) && !s.trying {
                return;
            }
            s.work.form = None;
            if s.pane != Page::Layout || s.trying {
                s.prepare_look(self.session.current(), cx);
            } else {
                s.work
                    .reload(self.session.original(), self.session.current(), s.width, cx);
            }
        }
    }
    fn invoke(&mut self, action: Action, w: &mut Window, cx: &mut Context<Self>) {
        self.invoke_on(action, None, w, cx);
    }

    // A dragged item can differ from the selected block. Only a successful
    // drop may transfer selection to the item under the pointer.
    fn invoke_on(
        &mut self,
        action: Action,
        dropped: Option<&str>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy {
            return;
        }
        let Some(s) = &mut self.studio else { return };
        if s.pane != Page::Layout || s.trying {
            return;
        }
        if s.adjust_preview(&action, w, cx) {
            return;
        }
        let ws = &mut s.work;
        let Some(surface) = ws.surface else { return };
        let Some(template) = surface.template() else {
            return;
        };
        ws.problem = None;
        let mut refresh = true;
        let Dispatch {
            changes_project,
            reset_area,
            pick,
            switch,
        } = ws.begin_action(&action);
        let preview = matches!(action, Action::Project(flow::ProjectEdit::Sequence(_)));
        match action {
            Action::Project(op) => {
                if !ws.apply_project(op, &mut self.session, surface.id) {
                    cx.notify();
                    return;
                }
            }
            Action::ReadOnly => return,
            Action::Fold(_) | Action::FoldAll(_) => {
                ws.toggle_sections(action);
                refresh = false;
            }
            Action::Styles => ws.styles = !ws.styles,
            Action::Outline => ws.outline = !ws.outline,
            Action::Options => ws.options_open = !ws.options_open,
            Action::Mark(id) => {
                if !ws.can_mark() {
                    return;
                }
                ws.marked.toggle(&id);
            }
            Action::Unmark => ws.marked.clear(),
            Action::Align(vertical, position) => {
                if !ws.align_group(&mut self.session, surface, vertical, position) {
                    cx.notify();
                    return;
                }
            }
            Action::ActualSize => {
                ws.actual_size = !ws.actual_size;
                ws.canvas_scroll.set_offset(Default::default());
                ws.reveal.set(true);
            }
            Action::Pan(x, y) => {
                ws.pan(x, y);
                refresh = false;
            }
            Action::Details => {
                ws.form = self
                    .session
                    .current()
                    .scenes
                    .get(surface.id)
                    .and_then(|scene| scene.composition.as_ref())
                    .and_then(|doc| details::Details::open(doc, &ws.selected, w, cx));
                cx.notify();
                return;
            }
            Action::ExactWidth => {
                ws.form = Some(details::Details::width(s.width, w, cx));
                cx.notify();
                return;
            }
            Action::Finish(true) => return self.accept_details(w, cx),
            Action::Finish(false) => {
                ws.form = None;
                refresh = false;
                ws.reveal_command.set(true);
            }
            Action::Destinations => ws.destinations = !ws.destinations,
            Action::Screen(dest) => {
                ws.destinations = false;
                ws.surface = Some(dest);
                ws.variant = None;
                ws.selected.clear();
                ws.event = None;
                ws.shared = false;
                ws.original = false;
            }
            Action::Mode(flag) => ws.set_mode(flag),
            Action::Pane(pane) => {
                ws.pane = pane;
                if pane != Pane::Design {
                    ws.variant = None;
                    ws.shared = false;
                }
            }
            Action::Pick(id) => ws.select_track(id, ws.event),
            Action::Legacy => ws.legacy = !ws.legacy,
            Action::Portable => {
                ws.variant = (ws.variant.as_deref() != Some("portable")).then(|| "portable".into())
            }
            Action::Variant(name) => ws.variant = name,
            Action::Shared => ws.shared = !ws.shared,
            Action::Sample(sample) => ws.sample = sample,
            Action::Light => ws.light = !ws.light,
            // These controls are handled before rebuilding the command tree.
            Action::Width(_) | Action::AdjustWidth(_) => return,
            Action::Zoom(zoom) => ws.zoom = zoom.clamp(75, 250),
            Action::Original => ws.original = !ws.original,
            Action::Event(event) => {
                ws.marked.clear();
                ws.event = Some(event);
            }
            Action::Timeline => ws.motion_tool.toggle(MotionTool::Timeline),
            Action::Conditions => ws.motion_tool.toggle(MotionTool::Conditions),
            Action::CopyTiming(rule) => ws.timing = Some(rule),
            Action::Track(rule) => ws.select_track(rule.target, Some(rule.event)),
            Action::Play(_) | Action::Pause => {
                ws.playback(action, w, cx);
                refresh = false;
            }
            Action::ClearExtras => {
                self.session.change(Design::drop_optional_data);
            }
            Action::CompleteScreens => {
                let list = available(self.session.current().draft.scope, cx);
                self.session.change(|d| complete_screens(d, &list));
                ws.destinations = false;
            }
            Action::Start(preset) => {
                let scene = preset.scene(template);
                self.session.change(|d| {
                    d.scenes_mut().insert(surface.id.into(), scene);
                });
                ws.selected.clear();
                ws.original = false;
                ws.event = None;
                ws.shared = false;
                ws.variant = None;
                ws.pane = Pane::Design;
            }
            Action::Restore => {
                self.session.change(|d| {
                    d.scenes_mut().remove(surface.id);
                });
            }
            Action::Change(edit) => {
                let Some(scene) = self.session.current().scenes.get(surface.id) else {
                    return;
                };
                let Some(scene) = ws.edit_block(scene, surface, dropped, edit) else {
                    cx.notify();
                    return;
                };
                self.session.change(|d| {
                    d.scenes_mut().insert(surface.id.into(), scene);
                });
            }
        }
        if refresh {
            ws.play.set(Play::Stop);
            ws.reload(self.session.original(), self.session.current(), s.width, cx);
        }
        if preview {
            ws.playback(Action::Play(Play::Running(Instant::now(), false)), w, cx);
        }
        if reset_area {
            ws.compact = compact::Compact::default();
            ws.compact.reveal.set(!ws.advanced);
        }
        if ws.advanced && (pick || changes_project || switch == Some(Area::Inspector)) {
            ws.sync_selection();
        }
        if let Some(area) = switch
            && ws.area(w).is_some()
        {
            ws.show_area(area);
        }
        s.focus.focus(w, cx);
        if changes_project && s.work.problem.is_none() {
            self.edit(cx);
        } else {
            cx.notify();
        }
    }
}

struct Dispatch {
    changes_project: bool,
    reset_area: bool,
    pick: bool,
    switch: Option<Area>,
}

impl Workspace {
    fn set_mode(&mut self, advanced: bool) {
        self.advanced = advanced;
        self.motion_tool = MotionTool::Style;
        self.pane = Pane::Design;
        self.shared = false;
        self.variant = None;
    }

    fn pan(&self, x: i8, y: i8) {
        let frame = self.canvas_scroll.bounds().size;
        let mut offset = self.canvas_scroll.offset();
        offset.x -= frame.width * (0.75 * f32::from(x));
        offset.y -= frame.height * (0.75 * f32::from(y));
        self.canvas_scroll.set_offset(offset);
    }
    fn select_track(&mut self, id: String, event: Option<Event>) {
        self.reveal.set(!self.actual_size);
        self.selected = id;
        self.event = event;
        self.shared = false;
        self.original = false;
    }

    fn begin_action(&mut self, action: &Action) -> Dispatch {
        let changes_project = matches!(
            action,
            Action::ClearExtras
                | Action::Project(_)
                | Action::CompleteScreens
                | Action::Start(_)
                | Action::Restore
                | Action::Change(_)
                | Action::Align(..)
        );
        let reset_area = matches!(
            action,
            Action::Mode(_) | Action::Screen(_) | Action::Start(_) | Action::Restore
        );
        if reset_area
            || matches!(
                action,
                Action::Pane(_) | Action::Shared | Action::Variant(_) | Action::Portable
            )
        {
            self.marked.clear();
        }
        if reset_area || matches!(action, Action::Pane(_)) {
            self.actual_size = false;
            self.canvas_scroll.set_offset(Default::default());
        }
        let pick = matches!(action, Action::Pick(id) | Action::Track(Rule{target:id,..}) if *id != self.selected);
        let switch = match action {
            Action::Pane(_) => Some(Area::Inspector),
            Action::Mode(true) | Action::Start(_) => Some(Area::Canvas),
            Action::Play(Play::Running(..) | Play::Still(_))
            | Action::ActualSize
            | Action::Pan(..) => Some(Area::Canvas),
            _ => None,
        };
        self.demo.clear();
        if reset_area {
            self.styles = false;
            self.options_open = false;
            self.outline = false;
        }
        if pick {
            self.outline = false;
            self.timeline_scroll.set_offset(Default::default());
            self.inspector_scroll.set_offset(Default::default());
        }

        Dispatch {
            changes_project,
            reset_area,
            pick,
            switch,
        }
    }
}
