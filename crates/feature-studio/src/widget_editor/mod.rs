//! Edits stay in the modal until Apply. The Studio commits one history entry,
//! while the quick editor only changes the local preference.
use std::sync::Arc;

use crate::host::{
    GameInfo,
    components::{CapsuleBtn, CapsuleBtnExt as _, clamped_modal_width, modal_footer},
    hooks::addons,
    i18n::t,
    settings::widgets::*,
    style::KeyboardFocusable as _,
};
use gpui_kit::{
    App, AppContext as _, Context, Div, Entity, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, Render, SharedString, Stateful, StatefulInteractiveElement as _,
    Styled as _, StyledImage as _, Window,
    component::{
        ActiveTheme as _, StyledExt as _, WindowExt as _, h_flex,
        input::{Input, InputEvent, InputState},
        v_flex,
    },
    div, img,
    prelude::FluentBuilder as _,
    rems,
};
use irori_packs::desktop::Inheritance as _;
#[cfg(test)]
use irori_packs::share::studio::widgets_edit::move_tile;
use irori_packs::share::studio::widgets_edit::{PanelMutation, apply_panel_mutation};
use irori_ui_widgets::widgets::{Labels as _, art, caption, grid, images, media, panel, shelf};
use pictures::supports_game_image;

const SOURCES: [Source; 23] = [
    Source::Resume,
    Source::Pin,
    Source::Random,
    Source::Shelf,
    Source::Count,
    Source::Playtime,
    Source::Activity,
    Source::Achievements,
    Source::Retro,
    Source::Downloads,
    Source::News,
    Source::Text,
    Source::Picture,
    Source::Clock,
    Source::Extension,
    Source::Selection,
    Source::Rediscover,
    Source::Latest,
    Source::Media,
    Source::Decor,
    Source::Slideshow,
    Source::Music,
    Source::Friends,
];
mod desktop;
mod gallery;
mod recipes_shelf;
mod stage;
use desktop::{Set, Tool};
mod inspector;
mod pictures;
mod recipes;
pub use recipes::{Catalog, Destination};
mod transfer;
pub(crate) const STUDIO_WIDTH: f32 = 96.;
const LIB: &str = "desktop.library";
type Exit = Box<dyn Fn(&mut App)>;
type Apply = Box<dyn Fn(Option<Arc<Panel>>, &mut Window, &mut App)>;
struct Editor {
    templates: irori_ui_dialogs::pane_designer::templates::Templates,
    designer: irori_ui_dialogs::pane_designer::Designer,
    image_cache: Entity<crate::host::art::LruImageCache>,
    real_games: bool,
    advanced_shelf: bool,
    live_shelf: Option<gpui_kit::AnyView>,
    panel: Panel,
    original: Panel,
    selection: usize,
    layer: usize,
    append: bool,
    tool: Tool,
    folder: Entity<InputState>,
    page: Entity<InputState>,
    name: Entity<InputState>,
    value: Entity<InputState>,
    apply: Apply,
    exit: Option<Exit>,
    query: Entity<InputState>,
    category: u8,
    image_slot: String,
    catalog: Catalog,
    personal: bool,
    reset: bool,
    error: Option<SharedString>,
    busy: bool,
    preview: Option<Arc<Panel>>,
}
#[derive(Clone)]
enum Edit {
    AdvancedShelf,
    Tool(Tool),
    Category(u8),
    Slot(String),
    Set(Set),
    Copy,
    Paste,
    Choose,
    Add(Source),
    Select(usize, usize),
    Remove,
    RemovePart,
    Clone,
    Move(usize),
    Append,
    Finish(Finish),
    Span(u8),
    Rows(u8),
    Filter(Filter),
    Value(String),
    Hide,
    Import,
    Export,
    Reset,
    Preview,
    Apply,
}
fn theme(cx: &App) -> Panel {
    crate::host::pack_theme::scene::desktop(LIB, cx)
        .filter(|(_, v)| v.layout)
        .and_then(|(d, _)| d.widgets.as_deref())
        .cloned()
        .unwrap_or_default()
}
pub fn quick(w: &mut Window, cx: &mut App) {
    if w.has_active_dialog(cx)
        || crate::host::backend(cx).boot_guard.is_suppressed()
        || crate::host::models::viewer_mode(cx)
    {
        return;
    }
    let panel = crate::host::pack_theme::scene::dashboard(cx)
        .as_deref()
        .cloned()
        .unwrap_or_default();
    let base = theme(cx);
    let view = create(
        panel,
        Catalog::active(cx),
        None,
        Box::new(move |mut p, _, cx| {
            if base.inheritable()
                && let Some(personal) = p.as_mut()
            {
                Arc::make_mut(personal).base = Some(Box::new(base.snapshot()));
            }
            crate::host::state::enqueue_blocking(cx, move |b| {
                b.settings
                    .update_app(|settings| settings.ui.library_widgets = p)
            });
        }),
        w,
        cx,
    );
    quick_dialog(view, w, cx);
}
pub fn project(
    panel: Panel,
    catalog: Catalog,
    commit: impl Fn(Option<Arc<Panel>>, &mut Window, &mut App) + 'static,
    exit: impl Fn(&mut App) + 'static,
    w: &mut Window,
    cx: &mut App,
) -> gpui_kit::AnyView {
    create(
        panel,
        catalog,
        Some(Box::new(exit)),
        Box::new(commit),
        w,
        cx,
    )
    .into()
}
fn create(
    panel: Panel,
    catalog: Catalog,
    exit: Option<Exit>,
    apply: Apply,
    w: &mut Window,
    cx: &mut App,
) -> Entity<Editor> {
    let personal = exit.is_none();
    let image_cache = crate::host::art::LruImageCache::new(32, cx);
    cx.new(|cx: &mut Context<Editor>| {
        cx.on_release(|ed: &mut Editor, cx| {
            ed.image_cache.update(cx, |cache, cx| cache.clear(None, cx));
        })
        .detach();
        let name = cx.new(|cx| InputState::new(w, cx));
        let value = cx.new(|cx| InputState::new(w, cx));
        for (input, title) in [(&name, true), (&value, false)] {
            cx.subscribe_in(input, w, move |ed, field, event, _, cx| {
                if matches!(event, InputEvent::Change) && !ed.busy {
                    let text = field.read(cx).value().to_string();
                    if let Some(p) = ed.part_mut() {
                        let target = if title { &mut p.title } else { &mut p.value };
                        if *target != text {
                            *target = text;
                            ed.reset = false;
                            ed.preview = None;
                            ed.error = None;
                            cx.notify();
                        }
                    }
                }
            })
            .detach();
        }
        let folder = cx.new(|cx| InputState::new(w, cx));
        let page = cx.new(|cx| InputState::new(w, cx));
        for (input, is_page) in [(&folder, false), (&page, true)] {
            cx.subscribe_in(input, w, move |ed, input, event, _, cx| {
                if matches!(event, InputEvent::Change)
                    && !ed.busy
                    && let Some(t) = ed.panel.tiles.get_mut(ed.selection)
                {
                    let text: String = input
                        .read(cx)
                        .value()
                        .chars()
                        .filter(|c| !c.is_control())
                        .take(32)
                        .collect();
                    if is_page {
                        let i = t.layout.page as usize;
                        if ed.panel.desk.pages.get(i).map_or("", String::as_str) == text {
                            return;
                        }
                        if ed.panel.desk.pages.len() <= i {
                            ed.panel.desk.pages.resize(i + 1, String::new());
                        }
                        if let Some(slot) = ed.panel.desk.pages.get_mut(i) {
                            *slot = text;
                        }
                    } else {
                        if t.layout.folder == text || t.layout.locked {
                            return;
                        }
                        t.layout.folder = text;
                    }
                    ed.preview = None;
                    ed.reset = false;
                    cx.notify();
                }
            })
            .detach();
        }
        let query = cx.new(|cx| InputState::new(w, cx));
        cx.subscribe(&query, |_, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify()
            }
        })
        .detach();
        let entry = catalog.entry.clone();
        let mut ed = Editor {
            templates: Default::default(),
            designer: Default::default(),
            image_cache,
            real_games: false,
            advanced_shelf: false,
            live_shelf: None,
            catalog,
            exit,
            query,
            category: 0,
            image_slot: String::new(),
            folder,
            page,
            tool: Tool::Gallery,
            original: panel.clone(),
            panel,
            personal,
            apply,
            name,
            value,
            selection: 0,
            layer: 0,
            reset: false,
            append: false,
            error: None,
            busy: false,
            preview: None,
        };
        match entry {
            Destination::Image(id) => {
                ed.tool = Tool::Images;
                ed.image_slot = id;
            }
            Destination::Part(i, j) => {
                ed.selection = i;
                ed.layer = j;
            }
            Destination::Gallery => {}
        }
        ed.sync(w, cx);
        ed
    })
}
fn quick_dialog(view: Entity<Editor>, w: &mut Window, cx: &mut App) {
    crate::host::native::dialog(w, cx, move |dialog, w, cx| {
        let owner = view.clone();
        let ed = view.read(cx);
        let foot = modal_footer(
            None,
            vec![
                CapsuleBtn::ghost("widgets-cancel", t("settings.common.cancel"))
                    .debug("widgets-cancel")
                    .on_press(|_, w, cx| w.close_dialog(cx))
                    .into_any_element(),
                CapsuleBtn::primary("widgets-apply", t("settings.addons.action.apply"))
                    .debug("widgets-apply")
                    .off(ed.busy)
                    .on_press(move |_, w, cx| {
                        owner.update(cx, |ed, cx| ed.edit(Edit::Apply, w, cx))
                    })
                    .into_any_element(),
            ],
            cx,
        );
        dialog
            .title(t("ui.studio.widgets"))
            .overlay_closable(false)
            .w(clamped_modal_width(66., w))
            .child(view.clone())
            .footer(foot)
    });
}
impl Editor {
    fn part_mut(&mut self) -> Option<&mut Part> {
        self.panel
            .tiles
            .get_mut(self.selection)?
            .parts
            .get_mut(self.layer)
    }
    fn sync(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.selection = self.selection.min(self.panel.tiles.len().saturating_sub(1));
        if let Some(tile) = self.panel.tiles.get(self.selection) {
            self.layer = self.layer.min(tile.parts.len().saturating_sub(1));
            let Some(p) = tile.parts.get(self.layer) else {
                return;
            };
            let empty = String::new();
            let page = self
                .panel
                .desk
                .pages
                .get(tile.layout.page as usize)
                .unwrap_or(&empty);
            for (e, v) in [
                (&self.name, &p.title),
                (&self.value, &p.value),
                (&self.folder, &tile.layout.folder),
                (&self.page, page),
            ] {
                if e.read(cx).value().as_ref() != v {
                    e.update(cx, |s, cx| s.set_value(v.clone(), w, cx));
                }
            }
        }
    }
    fn edit(&mut self, op: Edit, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.error = None;
        cx.notify();
        self.live_shelf = None;
        if matches!(op, Edit::Set(Set::MyGames)) {
            self.real_games = !self.real_games;
            return;
        }
        if matches!(op, Edit::Copy | Edit::Paste) {
            self.clipboard(matches!(op, Edit::Copy), w, cx);
            return;
        }
        if let Edit::Category(n) = op {
            self.category = n;
            return;
        }
        if let Edit::Slot(slot) = op {
            self.image_slot = slot;
            return;
        }
        if let Edit::Tool(t) = op {
            self.tool = t;
            return;
        }
        if self
            .panel
            .tiles
            .get(self.selection)
            .is_some_and(|t| t.layout.locked)
            && matches!(
                op,
                Edit::Move(_)
                    | Edit::Remove
                    | Edit::Span(_)
                    | Edit::Set(Set::Layout(_) | Set::Place(_))
            )
        {
            self.error = Some(t("addons.widgets.lock"));
            return;
        }
        if !self.panel.valid() && !matches!(op, Edit::Reset | Edit::Remove | Edit::RemovePart) {
            self.error = Some(t("addons.widgets.length"));
            return;
        }
        if !matches!(
            op,
            Edit::Select(..)
                | Edit::Apply
                | Edit::Export
                | Edit::Preview
                | Edit::Append
                | Edit::Import
        ) {
            self.reset = false;
        }
        if !matches!(op, Edit::Preview) {
            self.preview = None;
        }
        let len = self.panel.tiles.len();
        match op {
            Edit::AdvancedShelf => {
                self.advanced_shelf = !self.advanced_shelf;
                return;
            }
            Edit::Set(set) => self.change(set),
            Edit::Choose => return self.choose_file(true, w, cx),
            Edit::Preview => {
                self.preview = if self.preview.is_some() {
                    None
                } else {
                    Some(Arc::new(self.projected()))
                };
            }
            Edit::Reset => {
                self.panel = if self.personal {
                    theme(cx)
                } else {
                    self.original.clone()
                };
                self.reset = true;
                self.selection = 0;
                self.layer = 0;
                self.append = false;
            }
            Edit::Apply => {
                if self.reset && self.personal {
                    (self.apply)(None, w, cx)
                } else if self.panel != self.original {
                    (self.apply)(
                        (self.personal || self.panel != Panel::default())
                            .then(|| Arc::new(self.panel.clone())),
                        w,
                        cx,
                    );
                }
                if let Some(exit) = &self.exit {
                    exit(cx)
                } else {
                    w.close_dialog(cx)
                }
                return;
            }
            Edit::Import if len < LIMIT => return self.choose_file(false, w, cx),
            Edit::Export if len > 0 => return self.export(w, cx),
            Edit::Append => {
                self.append = !self.append;
                self.tool = Tool::Gallery;
            }
            Edit::Select(idx, layer) if idx < len => {
                self.selection = idx;
                self.layer = layer;
                self.append = false;
            }
            other => {
                let mutation = match other {
                    Edit::Add(source) => Some(PanelMutation::Add(source)),
                    Edit::Rows(rows) => Some(PanelMutation::Rows(rows)),
                    Edit::Remove => Some(PanelMutation::Remove),
                    Edit::RemovePart => Some(PanelMutation::RemovePart),
                    Edit::Clone => Some(PanelMutation::Clone),
                    Edit::Move(j) => Some(PanelMutation::Move(j)),
                    Edit::Span(n) => Some(PanelMutation::Span(n)),
                    Edit::Finish(f) => Some(PanelMutation::Finish(f)),
                    Edit::Filter(f) => Some(PanelMutation::Filter(f)),
                    Edit::Value(v) => Some(PanelMutation::Value(v)),
                    Edit::Hide => Some(PanelMutation::Hide),
                    _ => None,
                };
                match mutation {
                    Some(op) => {
                        if let Err(key) = apply_panel_mutation(
                            &mut self.panel,
                            &mut self.selection,
                            &mut self.layer,
                            &mut self.append,
                            op,
                        ) {
                            self.error = Some(t(key));
                        }
                    }
                    None => self.error = Some(t("addons.widgets.limit")),
                }
            }
        }
        self.sync(w, cx);
    }
}
fn row() -> Div {
    h_flex()
        .items_center()
        .gap_1()
        .flex_wrap()
        .w_full()
        .min_w_0()
}
fn choice_row<T: Copy + PartialEq + std::fmt::Debug>(
    mut group: Div,
    prefix: &str,
    current: T,
    options: impl IntoIterator<Item = (T, SharedString)>,
    select: impl Fn(T) -> Edit,
    cx: &Context<Editor>,
) -> Div {
    for (value, name) in options {
        let id = format!("{prefix}-{value:?}");
        group = group.child(button(id, name, current == value, select(value), cx));
    }
    group
}
fn label(s: impl Into<SharedString>) -> Div {
    div()
        .min_w_0()
        .truncate()
        .text_sm()
        .font_semibold()
        .child(s.into())
}
fn button(
    id: impl Into<SharedString>,
    title: impl Into<SharedString>,
    on: bool,
    op: Edit,
    cx: &Context<Editor>,
) -> Stateful<Div> {
    let accent = cx.theme().primary;
    let title = title.into();
    let id = id.into();
    div()
        .id(id.clone())
        .debug_selector(move || id.clone().into())
        .keyboard_focusable(cx)
        .aria_label(title.clone())
        .cursor_pointer()
        .role(gpui_kit::Role::Button)
        .flex()
        .items_center()
        .justify_center()
        .min_w_0()
        .max_w_full()
        .min_h(rems(2.))
        .px_2()
        .rounded_lg()
        .border_1()
        .border_color(if on {
            accent.opacity(0.8)
        } else {
            cx.theme().border.opacity(0.6)
        })
        .bg(if on {
            accent.opacity(0.16)
        } else {
            cx.theme().foreground.opacity(0.055)
        })
        .hover(move |s| s.bg(accent.opacity(0.22)))
        .child(div().min_w_0().text_sm().truncate().child(title))
        .on_click(cx.listener(move |ed, _, w, cx| {
            cx.stop_propagation();
            ed.edit(op.clone(), w, cx)
        }))
}
impl Render for Editor {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let available = crate::host::style::visible_size(w);
        let width = (clamped_modal_width(
            if self.personal {
                66.
            } else {
                crate::widgets::editor::STUDIO_WIDTH
            },
            w,
        ) / w.rem_size()
            - 3.)
            .max(12.);
        let height = (available.height / w.rem_size() - 12.5).clamp(9., 55.);
        let narrow = width < 39.;
        let mut tools = row()
            .child(button(
                "widget-import",
                t("addons.label.import"),
                false,
                Edit::Import,
                cx,
            ))
            .child(button(
                "widget-reset",
                if self.personal {
                    t("addons.widgets.restore")
                } else {
                    t("library.look.reset")
                },
                self.reset,
                Edit::Reset,
                cx,
            ))
            .child(button(
                "widget-preview",
                t("addons.label.preview"),
                self.preview.is_some(),
                Edit::Preview,
                cx,
            ))
            .child(label(t("library.look.focus_sidebar_rows")));
        for n in 1..=3 {
            tools = tools.child(button(
                format!("widget-rows-{n}"),
                n.to_string(),
                self.panel.rows == n,
                Edit::Rows(n),
                cx,
            ));
        }
        let heading = if self.personal {
            "addons.widgets.local"
        } else {
            "addons.widgets.theme"
        };
        let mut body = v_flex()
            .w_full()
            .min_w_0()
            .gap_2()
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(t(heading)),
            )
            .child(self.tabs(cx))
            .when(matches!(self.tool, Tool::Layout | Tool::Gallery), |d| {
                d.child(tools)
            });
        if let Some(e) = &self.error {
            body = body.child(label(e.clone()));
        }
        if let Some(p) = &self.preview {
            body = body.child(
                div()
                    .w_full()
                    .relative()
                    .child(panel::render(
                        (
                            p.clone(),
                            p.tiles
                                .get(self.selection)
                                .map_or(Zone::Top, |t| t.layout.zone),
                            self.example(cx),
                        ),
                        w,
                        cx,
                    ))
                    .child(div().absolute().inset_0().occlude()),
            );
        }
        let side_w = if matches!(self.tool, Tool::Search | Tool::Images) {
            (width * 0.46).max(18.5)
        } else {
            18.5
        };
        let col = if narrow { width } else { width - side_w - 1. };
        let main = v_flex()
            .gap_2()
            .w(rems(col))
            .max_w_full()
            .min_w_0()
            .when(matches!(self.tool, Tool::Gallery | Tool::Layout), |d| {
                d.child(self.board(cx))
            })
            .child(match self.tool {
                Tool::Gallery => self.gallery(col, cx),
                Tool::Layout => self.layout_panel(cx),
                Tool::Shelf => self.shelf_preview(col, w, cx),
                Tool::Stage => self.stage_preview(col, cx),
                Tool::Search => self.search_panel(cx),
                Tool::Images => self.image_panel(cx),
                Tool::History => self.history(cx),
            });
        let side = (match self.tool {
            Tool::Search => self.search_preview(if narrow { width } else { side_w }, cx),
            Tool::Images => self.image_preview(cx),
            Tool::Layout => self.position(cx),
            Tool::Shelf => self.shelf_options(cx),
            Tool::Stage => self.stage_options(cx),
            Tool::History => self.board(cx),
            _ => self.inspector(cx),
        })
        .w(rems(if narrow { width } else { side_w }))
        .p_3()
        .bg(cx.theme().secondary.opacity(0.55))
        .rounded_lg()
        .max_w_full();
        let split = h_flex()
            .w_full()
            .gap_3()
            .items_start()
            .when(narrow, |d| d.flex_col())
            .child(main)
            .child(side);
        let scroll = div()
            .w_full()
            .max_h(rems(height))
            .id("widgets-scroll")
            .overflow_y_scroll()
            .child(body.child(split));
        let shell = v_flex()
            .w_full()
            .image_cache(self.image_cache.clone())
            .gap_2()
            .child(scroll);
        if self.personal {
            return shell;
        }
        let cancel = cx.entity().downgrade();
        let apply = cx.entity().downgrade();
        shell.child(modal_footer(
            None,
            vec![
                CapsuleBtn::ghost("widgets-cancel", t("settings.common.cancel"))
                    .debug("widgets-cancel")
                    .on_press(move |_, _, cx| {
                        if let Some(ed) = cancel.upgrade() {
                            ed.update(cx, |e, cx| {
                                if let Some(exit) = &e.exit {
                                    exit(cx)
                                }
                            })
                        }
                    })
                    .into_any_element(),
                CapsuleBtn::primary("widgets-apply", t("settings.addons.action.apply"))
                    .debug("widgets-apply")
                    .off(self.busy)
                    .on_press(move |_, w, cx| {
                        if let Some(ed) = apply.upgrade() {
                            ed.update(cx, |e, cx| e.edit(Edit::Apply, w, cx))
                        }
                    })
                    .into_any_element(),
            ],
            cx,
        ))
    }
}

#[cfg(test)]
mod tests;
pub fn is_image_surface(id: &str) -> bool {
    pictures::TARGETS.iter().any(|(key, _)| *key == id)
}
