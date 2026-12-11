//! The smart category editor: a name, colour/icon appearance, whether games
//! must pass all rules or any of them, the rules, and the "Leave out" rules,
//! with a live count and expandable game preview.
//!
//! Rows are edited as they were read: what a newer Irori added to a row stays
//! with it, a rule this version can't read stays as a row of its own (shown as
//! such, and removable), and a match mode this version can't read stays until
//! the user picks one.

mod kinds;
mod picker;
mod render;
mod rows;

#[cfg(test)]
pub(crate) use kinds::Group;
pub use kinds::{Kind, texts_of, with_texts};

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::select::SelectEvent;
use gpui_kit::{
    App, AppContext as _, Context, Entity, Focusable as _, ParentElement as _, SharedString,
    Subscription, Window,
};
use irori_services::smart_categories::{IndexKey, count_matches, format_hex_colour, rule_matches};
use irori_services::{Condition, Match, Rule, SmartCategory};
use irori_ui::components::{ColorWheel, ColorWheelLabels, ColorWheelPick, ColorWheelReset};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use kinds::{KindItems, KindSelect, kind_select};

use super::categories::{NameError, validate_name};
use super::collection_look::{IconPickerPopover, collection_quick_swatches, initial_wheel_hex};
use super::{dialog_width, text};
use crate::views::{self, TabKey};

/// Maximum matched titles listed in the expandable footer preview drawer.
const MAX_PREVIEW_GAMES: usize = 40;

/// One row being edited.
pub(super) struct Row {
    /// Stable id while rows are added, removed, or moved between lists.
    pub(super) id: usize,
    pub(super) kind: Entity<KindSelect>,
    /// The row as it was read: preserves unknown fields or unreadable rules.
    pub(super) original: Condition,
    /// `None` for a rule this version can't read (kept as it is).
    pub(super) rule: Option<Rule>,
    pub(super) a: Entity<InputState>,
    pub(super) b: Entity<InputState>,
}

impl Row {
    pub(super) fn condition(&self, cx: &App) -> Condition {
        match &self.rule {
            None => self.original.clone(),
            Some(rule) => {
                if Kind::of(rule).typed() {
                    self.original.with_rule(with_texts(
                        rule,
                        &text(&self.a, cx),
                        &text(&self.b, cx),
                    ))
                } else {
                    self.original.with_rule(rule.clone())
                }
            }
        }
    }
}

/// Which list a row is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum List {
    Rules,
    LeaveOut,
}

/// Cached live match count and sample game titles for a draft.
struct SmartPreview {
    draft: SmartCategory,
    key: IndexKey,
    count: usize,
    samples: Vec<(String, String)>,
}

/// The editor of one smart category, new or saved.
pub struct SmartEditor {
    /// The saved category's id; `None` for a new one.
    pub(super) id: Option<String>,
    /// The category as opened, for fields this editor doesn't touch.
    pub(super) base: SmartCategory,
    pub(super) name: Entity<InputState>,
    pub(super) matching: Match,
    pub(super) colour: Option<String>,
    pub(super) color_wheel: Entity<ColorWheel>,
    pub(super) color_popover_open: bool,
    pub(super) icon: Option<String>,
    pub(super) icon_popover: Entity<IconPickerPopover>,
    pub(super) icon_popover_open: bool,
    pub(super) look_open: bool,
    pub(super) rules: Vec<Row>,
    pub(super) leave_out: Vec<Row>,
    next_row: usize,
    /// The searchable "More rules" pickers for Incluir and Deixar de fora.
    pub(super) add_rule: Entity<KindSelect>,
    pub(super) add_leave_out: Entity<KindSelect>,
    /// Currently open multi-select popover `(list, row_id)` and its shared search field.
    pub(super) open_picker: Option<(List, usize)>,
    pub(super) picker_search: Entity<InputState>,
    /// Whether the matched-games preview drawer is expanded.
    pub(super) preview_open: bool,
    preview: Option<SmartPreview>,
    _subscriptions: Vec<Subscription>,
}

impl SmartEditor {
    pub(crate) fn new(
        id: Option<String>,
        base: SmartCategory,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("library.smart.name_placeholder"))
                .default_value(base.name.clone())
        });
        let picker_search =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("library.smart.picker_search")));
        let library = models(cx).library.clone();
        let has_exo = library
            .read(cx)
            .snapshot
            .games
            .iter()
            .any(|g| g.exo_collection.is_some());
        let add_rule = kind_select(None, has_exo, window, cx);
        let add_leave_out = kind_select(None, has_exo, window, cx);

        let colour = base.look.colour.clone();
        let icon = base.look.icon.clone();
        let initial_hex = initial_wheel_hex(colour.as_deref(), cx);
        let fallback_hex = initial_wheel_hex(None, cx);
        let quick_swatches = collection_quick_swatches(cx);
        let weak_for_wheel = cx.entity().downgrade();
        let color_wheel = cx.new(|cx| {
            ColorWheel::new(
                &initial_hex,
                &fallback_hex,
                ColorWheelReset::Clear {
                    has_value: colour.is_some(),
                },
                None,
                ColorWheelLabels::standard(
                    t("library.categories.colour"),
                    t("ui.category.colour.none"),
                ),
                quick_swatches,
                move |pick, _released, _window, cx| {
                    let _ = weak_for_wheel.update(cx, |this, cx| {
                        match pick {
                            ColorWheelPick::Hex(hex) => {
                                this.colour = format_hex_colour(&hex);
                            }
                            ColorWheelPick::Named(name) => {
                                this.colour = Some(name);
                                this.color_popover_open = false;
                            }
                            ColorWheelPick::Cleared => {
                                this.colour = None;
                                this.color_popover_open = false;
                            }
                        }
                        this.sync_icon_popover(cx);
                        cx.notify();
                    });
                },
                window,
                cx,
            )
        });
        let weak_for_icon = cx.entity().downgrade();
        let icon_popover = cx.new(|cx| {
            IconPickerPopover::new(
                icon.as_deref(),
                colour.clone(),
                move |slug, _window, cx| {
                    let _ = weak_for_icon.update(cx, |this, cx| {
                        this.set_icon(slug, cx);
                        this.icon_popover_open = false;
                    });
                },
                window,
                cx,
            )
        });

        let mut subscriptions = vec![
            cx.observe(&library, |_, _, cx| cx.notify()),
            cx.subscribe_in(&name, window, |this, _, event, window, cx| match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => this.save(window, cx),
                _ => {}
            }),
            cx.subscribe(&picker_search, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
        ];
        for (list, select) in [(List::Rules, &add_rule), (List::LeaveOut, &add_leave_out)] {
            subscriptions.push(cx.subscribe_in(
                select,
                window,
                move |this, select, event: &SelectEvent<KindItems>, window, cx| {
                    if let SelectEvent::Confirm(Some(kind)) = event {
                        this.add(list, *kind, window, cx);
                        select.update(cx, |s, cx| s.set_selected_index(None, window, cx));
                    }
                },
            ));
        }

        let mut this = Self {
            id,
            matching: base.matching.clone(),
            colour,
            color_wheel,
            color_popover_open: false,
            icon,
            icon_popover,
            icon_popover_open: false,
            look_open: false,
            rules: Vec::new(),
            leave_out: Vec::new(),
            next_row: 0,
            add_rule,
            add_leave_out,
            open_picker: None,
            picker_search,
            preview_open: false,
            preview: None,
            name,
            base: base.clone(),
            _subscriptions: subscriptions,
        };
        for c in &base.rules {
            this.push_row(List::Rules, c.clone(), has_exo, window, cx);
        }
        for c in &base.leave_out {
            this.push_row(List::LeaveOut, c.clone(), has_exo, window, cx);
        }
        this
    }

    pub(super) fn sync_icon_popover(&self, cx: &mut Context<Self>) {
        let icon = self.icon.clone();
        let colour = self.colour.clone();
        self.icon_popover
            .update(cx, |p, cx| p.sync(icon.as_deref(), colour, cx));
    }

    pub(super) fn set_icon(&mut self, slug: &str, cx: &mut Context<Self>) {
        self.icon = (slug != "sparkles").then(|| slug.to_owned());
        self.sync_icon_popover(cx);
        cx.notify();
    }

    pub(super) fn set_colour(&mut self, colour: Option<String>, cx: &mut Context<Self>) {
        self.colour = colour;
        self.color_popover_open = false;
        self.sync_icon_popover(cx);
        cx.notify();
    }

    pub(super) fn on_colour_popover_toggle(
        &mut self,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.color_popover_open = open;
        if open {
            let hex = initial_wheel_hex(self.colour.as_deref(), cx);
            let fallback = initial_wheel_hex(None, cx);
            let swatches = collection_quick_swatches(cx);
            let has_value = self.colour.is_some();
            self.color_wheel.update(cx, |w, cx| {
                w.set_quick_swatches(swatches, cx);
                w.rebind(
                    t("library.categories.colour"),
                    &hex,
                    &fallback,
                    ColorWheelReset::Clear { has_value },
                    None,
                    window,
                    cx,
                );
            });
        }
        cx.notify();
    }

    pub(super) fn on_icon_popover_toggle(
        &mut self,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.icon_popover_open = open;
        if open {
            self.sync_icon_popover(cx);
            self.icon_popover
                .update(cx, |p, cx| p.clear_search(window, cx));
        }
        cx.notify();
    }

    pub(super) fn set_picker_open(
        &mut self,
        list: List,
        row_id: usize,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if open {
            self.open_picker = Some((list, row_id));
            self.picker_search
                .update(cx, |s, cx| s.set_value(String::new(), window, cx));
        } else if self.open_picker == Some((list, row_id)) {
            self.open_picker = None;
        }
        cx.notify();
    }

    fn push_row(
        &mut self,
        list: List,
        original: Condition,
        has_exo: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> usize {
        let (a_text, b_text) = original.rule.as_ref().map(texts_of).unwrap_or_default();
        let kind = original.rule.as_ref().map(Kind::of);
        let placeholders = match kind {
            Some(Kind::Developer | Kind::Publisher) => (
                t("library.smart.company_placeholder"),
                SharedString::default(),
            ),
            Some(Kind::Query) => (
                t("library.smart.query_placeholder"),
                SharedString::default(),
            ),
            _ => (t("library.smart.at_least"), t("library.smart.at_most")),
        };
        let a = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(placeholders.0)
                .default_value(a_text)
        });
        let b = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(placeholders.1)
                .default_value(b_text)
        });
        for input in [&a, &b] {
            self._subscriptions
                .push(cx.subscribe(input, |_, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        cx.notify();
                    }
                }));
        }
        let id = self.next_row;
        self.next_row += 1;
        let kind_state = kind_select(kind, has_exo, window, cx);
        self._subscriptions.push(cx.subscribe_in(
            &kind_state,
            window,
            move |this, _, event: &SelectEvent<KindItems>, window, cx| {
                if let SelectEvent::Confirm(Some(kind)) = event {
                    this.set_kind_by_id(id, *kind, window, cx);
                }
            },
        ));
        let row = Row {
            id,
            kind: kind_state,
            rule: original.rule.clone(),
            original,
            a,
            b,
        };
        match list {
            List::Rules => self.rules.push(row),
            List::LeaveOut => self.leave_out.push(row),
        }
        id
    }

    fn rows_mut(&mut self, list: List) -> &mut Vec<Row> {
        match list {
            List::Rules => &mut self.rules,
            List::LeaveOut => &mut self.leave_out,
        }
    }

    pub(super) fn add(
        &mut self,
        list: List,
        kind: Kind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let has_exo = models(cx)
            .library
            .read(cx)
            .snapshot
            .games
            .iter()
            .any(|g| g.exo_collection.is_some());
        let row_id = self.push_row(list, Condition::new(kind.new_rule()), has_exo, window, cx);
        if kind.opens_multi_picker() {
            self.set_picker_open(list, row_id, true, window, cx);
        } else {
            self.open_picker = None;
            cx.notify();
        }
    }

    /// Change a row's kind regardless of which list it currently sits in
    /// (rows may move between Rules and LeaveOut via [`Self::move_row`]).
    fn set_kind_by_id(
        &mut self,
        id: usize,
        kind: Kind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let found = [List::Rules, List::LeaveOut].into_iter().find_map(|list| {
            self.rows_mut(list)
                .iter()
                .position(|r| r.id == id)
                .map(|ix| (list, ix))
        });
        let Some((list, ix)) = found else {
            return;
        };
        let Some(existing) = self.rows_mut(list).get(ix) else {
            return;
        };
        if existing.rule.as_ref().map(Kind::of) == Some(kind) {
            return;
        }
        let original = existing.original.with_rule(kind.new_rule());
        let has_exo = models(cx)
            .library
            .read(cx)
            .snapshot
            .games
            .iter()
            .any(|g| g.exo_collection.is_some());
        self.rows_mut(list).remove(ix);
        let len = self.rows_mut(list).len();
        let new_id = self.push_row(list, original, has_exo, window, cx);
        let rows = self.rows_mut(list);
        let row = rows.remove(len);
        rows.insert(ix, row);
        if kind.opens_multi_picker() {
            self.set_picker_open(list, new_id, true, window, cx);
        } else {
            self.open_picker = None;
            cx.notify();
        }
    }

    pub(super) fn edit_rule_by_id(
        &mut self,
        list: List,
        row_id: usize,
        f: impl FnOnce(&mut Rule),
        cx: &mut Context<Self>,
    ) {
        if let Some(Some(rule)) = self
            .rows_mut(list)
            .iter_mut()
            .find(|r| r.id == row_id)
            .map(|r| r.rule.as_mut())
        {
            f(rule);
            cx.notify();
        }
    }

    pub(super) fn move_row(&mut self, list: List, ix: usize, cx: &mut Context<Self>) {
        let rows = self.rows_mut(list);
        if ix >= rows.len() {
            return;
        }
        let row = rows.remove(ix);
        let target = match list {
            List::Rules => List::LeaveOut,
            List::LeaveOut => List::Rules,
        };
        if self.open_picker == Some((list, row.id)) {
            self.open_picker = None;
        }
        self.rows_mut(target).push(row);
        cx.notify();
    }

    pub(super) fn remove(&mut self, list: List, ix: usize, cx: &mut Context<Self>) {
        let rows = self.rows_mut(list);
        if ix < rows.len() {
            let removed = rows.remove(ix);
            if self.open_picker == Some((list, removed.id)) {
                self.open_picker = None;
            }
            cx.notify();
        }
    }

    /// How its rules combine, as shown.
    #[cfg(test)]
    pub(crate) fn matching(&self) -> &Match {
        &self.matching
    }

    /// The category as it would be saved.
    pub(crate) fn draft(&self, cx: &App) -> SmartCategory {
        let mut draft = self.base.clone();
        draft.name = text(&self.name, cx);
        draft.matching = self.matching.clone();
        draft.look.colour = self.colour.clone();
        draft.look.icon = self.icon.clone().filter(|slug| slug != "sparkles");
        draft.rules = self.rules.iter().map(|r| r.condition(cx)).collect();
        draft.leave_out = self.leave_out.iter().map(|r| r.condition(cx)).collect();
        if !draft.rules.is_empty() || !draft.leave_out.is_empty() {
            draft.manual_only = false;
        }
        draft
    }

    pub(super) fn name_result(&self, cx: &App) -> Result<String, NameError> {
        let user = &models(cx).library.read(cx).user;
        let existing: Vec<String> = user
            .categories_in_order()
            .into_iter()
            .map(|(_, n)| n)
            .collect();
        let renaming = self.id.as_ref().map(|_| self.base.name.as_str());
        match validate_name(&text(&self.name, cx), &existing, renaming) {
            Err(NameError::Unchanged) => Ok(self.base.name.clone()),
            other => other,
        }
    }

    /// Live match count and sample matched titles, recomputed only when the
    /// draft or library changes.
    pub(super) fn preview_matches(
        &mut self,
        draft: &SmartCategory,
        cx: &App,
    ) -> (usize, Vec<(String, String)>) {
        let inputs = backend(cx).category_inputs();
        let lib = models(cx).library.read(cx);
        let key = IndexKey::new(&lib.snapshot, &lib.user, &inputs);
        if let Some(cache) = &self.preview
            && cache.draft == *draft
            && cache.key == key
        {
            return (cache.count, cache.samples.clone());
        }
        let today = chrono::Local::now().date_naive();
        let tz = chrono::Local;
        let count = count_matches(draft, &lib.snapshot, &lib.user, &inputs, today, &tz);
        let matched_ids = rule_matches(draft, &lib.snapshot, &lib.user, &inputs, today, &tz);
        let samples: Vec<(String, String)> = lib
            .snapshot
            .games
            .iter()
            .filter(|g| {
                let id = g.id();
                let key = id.key();
                !draft.excluded_games.contains(&key)
                    && (draft.included_games.contains(&key) || matched_ids.contains(&id))
            })
            .take(MAX_PREVIEW_GAMES)
            .map(|g| {
                let source = g
                    .exo_collection
                    .clone()
                    .or_else(|| {
                        g.system.as_deref().map(|s| {
                            irori_engines::systems::get(s)
                                .map_or_else(|| s.to_owned(), |sys| sys.short.clone())
                        })
                    })
                    .unwrap_or_else(|| g.runner().store_name().to_owned());
                (g.title.clone(), source)
            })
            .collect();
        self.preview = Some(SmartPreview {
            draft: draft.clone(),
            key,
            count,
            samples: samples.clone(),
        });
        (count, samples)
    }

    pub(super) fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(name) = self.name_result(cx) else {
            return;
        };
        let mut category = self.draft(cx);
        category.name = name.clone();
        let is_new = self.id.is_none();
        let target_id = self
            .id
            .clone()
            .unwrap_or_else(irori_services::smart_categories::new_id);
        let save_id = target_id.clone();
        let b = backend(cx);
        irori_ui::state::run_infallible(cx, async move {
            b.userdata.save_smart_category(Some(&save_id), category);
        })
        .detach();
        if is_new {
            let tab = TabKey::Collection(target_id);
            views::saved_views(cx).update(cx, |m, cx| m.update(|v| v.ensure_tab_visible(&tab), cx));
        }
        window.close_dialog(cx);
        window.push_notification(
            Notification::success(t_args("library.smart.saved", &[("name", &name)])),
            cx,
        );
    }
}

/// Open the editor: of saved smart category `id`, else of a new one
/// starting from `draft` (a saved view's or collection dialog's rules) or empty.
/// A category this version can't read at all isn't opened: it can only be kept
/// or deleted.
pub fn open_smart_category_editor(
    id: Option<String>,
    draft: Option<SmartCategory>,
    window: &mut Window,
    cx: &mut App,
) {
    let saved = id.as_ref().and_then(|id| {
        models(cx)
            .library
            .read(cx)
            .user
            .smart_categories
            .get(id)
            .cloned()
    });
    let (id, base) = match (id, saved) {
        (Some(id), Some(saved)) if !saved.is_unreadable() => (Some(id), draft.unwrap_or(saved)),
        (Some(_), _) => return,
        (None, _) => (None, draft.unwrap_or_default()),
    };
    let title = match &id {
        Some(_) => t_args("library.smart.edit_title", &[("name", &base.name)]),
        None => t("library.smart.new_title"),
    };
    let view = cx.new(|cx| SmartEditor::new(id, base, window, cx));
    let width = dialog_width(window, 42.);
    let focus = std::cell::Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        if focus.replace(false) {
            let input = view.read(cx).name.clone();
            input.focus_handle(cx).focus(window, cx);
        }
        dialog.title(title.clone()).w(width).child(view.clone())
    });
}

#[cfg(test)]
#[path = "smart_tests.rs"]
mod tests;
