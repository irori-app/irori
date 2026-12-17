//! Steam-style hybrid collection dialog ("New collection" / "Edit collection").
//!
//! Creates or edits a [`SmartCategory`] combining optional dynamic tag/genre
//! rules (`Match::Any` across `Rule::Tags` and `Rule::Genre`) with manual
//! game inclusions (`included_games`) and exclusions (`excluded_games`), plus
//! a curated colour and Lucide icon auto-suggested from picked tags.

mod model;
mod render;

use std::cell::Cell;
use std::collections::BTreeSet;
#[cfg(test)]
use std::collections::HashSet;
use std::ops::Range;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{VirtualListScrollHandle, WindowExt as _};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, Focusable as _, ParentElement as _, Pixels,
    ScrollStrategy, Subscription, Window,
};
use irori_services::SmartCategory;
use irori_services::search::tag_key;
use irori_services::smart_categories::{IndexKey, count_matches, format_hex_colour, rule_matches};
#[cfg(test)]
use irori_services::{Match, Rule};
use irori_ui::components::{ColorWheel, ColorWheelLabels, ColorWheelPick, ColorWheelReset};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use super::categories::{NameError, validate_name};
use super::collection_games::{
    GameRowActions, build_search_rows, build_unified_rows, render_game_row, row_sizes,
};
use super::collection_look::{IconPickerPopover, collection_quick_swatches, initial_wheel_hex};
use super::{dialog_width, text};
use crate::views::{self, TabKey};

pub use super::collection_tags::POPULAR_TAGS;
use model::{CollectionPreview, GamesListCache, PreviewInput};
pub(crate) use model::{
    available_terms, build_collection_category, delete_collection_with_undo, extract_terms,
    is_simple_tag_collection,
};

/// The hybrid Steam-style collection editor dialog.
pub struct CollectionDialog {
    id: Option<String>,
    base: SmartCategory,
    name: Entity<InputState>,
    tag_input: Entity<InputState>,
    game_search: Entity<InputState>,
    colour: Option<String>,
    color_wheel: Entity<ColorWheel>,
    color_popover_open: bool,
    icon: Option<String>,
    icon_popover: Entity<IconPickerPopover>,
    icon_popover_open: bool,
    icon_customized: bool,
    auto_named: Option<String>,
    pinned: bool,
    picked: Vec<String>,
    included_games: BTreeSet<String>,
    excluded_games: BTreeSet<String>,
    suggestions: Vec<(String, String)>,
    preview: Option<CollectionPreview>,
    games_cache: Option<GamesListCache>,
    games_scroll: VirtualListScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl CollectionDialog {
    pub fn new(
        id: Option<String>,
        base: SmartCategory,
        initial_games: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let picked = extract_terms(&base);
        let colour = base.look.colour.clone();
        let pinned = base.look.pinned;
        let icon_customized = base.look.icon.is_some();
        let icon =
            base.look.icon.clone().or_else(|| {
                irori_ui::categories::suggest_icon_for_terms(&picked).map(str::to_owned)
            });
        let mut included_games = base.included_games.clone();
        let mut excluded_games = base.excluded_games.clone();
        for key in initial_games {
            if !key.is_empty() {
                excluded_games.remove(&key);
                included_games.insert(key);
            }
        }
        let name = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("library.collection.name_placeholder"))
                .default_value(base.name.clone())
        });
        let tag_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t("library.collection.tag_placeholder"))
        });
        let game_search = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t("library.collection.game_search_placeholder"))
        });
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
        let suggestions = {
            let lib = models(cx).library.read(cx);
            available_terms(&lib.snapshot)
        };
        let library = models(cx).library.clone();
        let subscriptions = vec![
            cx.observe(&library, |this, library, cx| {
                this.suggestions = available_terms(&library.read(cx).snapshot);
                cx.notify();
            }),
            cx.subscribe_in(&name, window, |this, _, event, window, cx| match event {
                InputEvent::Change => {
                    let current = text(&this.name, cx);
                    if this.auto_named.as_deref() != Some(current.as_str()) {
                        this.auto_named = None;
                    }
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => this.save(window, cx),
                _ => {}
            }),
            cx.subscribe_in(
                &tag_input,
                window,
                |this, _, event, window, cx| match event {
                    InputEvent::Change => cx.notify(),
                    InputEvent::PressEnter { .. } => this.add_typed_tag(window, cx),
                    _ => {}
                },
            ),
            cx.subscribe_in(&game_search, window, |this, _, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.games_scroll.scroll_to_item(0, ScrollStrategy::Top);
                    cx.notify();
                }
            }),
        ];
        Self {
            id,
            base,
            name,
            tag_input,
            game_search,
            colour,
            color_wheel,
            color_popover_open: false,
            icon,
            icon_popover,
            icon_popover_open: false,
            icon_customized,
            auto_named: None,
            pinned,
            picked,
            included_games,
            excluded_games,
            suggestions,
            preview: None,
            games_cache: None,
            games_scroll: VirtualListScrollHandle::new(),
            _subscriptions: subscriptions,
        }
    }

    fn sync_icon_popover(&self, cx: &mut Context<Self>) {
        let icon = self.icon.clone();
        let colour = self.colour.clone();
        self.icon_popover
            .update(cx, |p, cx| p.sync(icon.as_deref(), colour, cx));
    }

    fn set_icon(&mut self, slug: &str, cx: &mut Context<Self>) {
        self.icon = (slug != "sparkles").then(|| slug.to_owned());
        self.icon_customized = true;
        self.sync_icon_popover(cx);
        cx.notify();
    }

    fn set_colour(&mut self, colour: Option<String>, cx: &mut Context<Self>) {
        self.colour = colour;
        self.color_popover_open = false;
        self.sync_icon_popover(cx);
        cx.notify();
    }

    fn on_colour_popover_toggle(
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

    fn on_icon_popover_toggle(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.icon_popover_open = open;
        if open {
            let icon = self.icon.clone();
            let colour = self.colour.clone();
            self.icon_popover.update(cx, |p, cx| {
                p.clear_search(window, cx);
                p.sync(icon.as_deref(), colour, cx);
            });
        }
        cx.notify();
    }

    fn sync_auto_icon(&mut self) {
        if !self.icon_customized {
            self.icon =
                irori_ui::categories::suggest_icon_for_terms(&self.picked).map(str::to_owned);
        }
    }

    fn sync_auto_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.id.is_some() {
            return;
        }
        let current = text(&self.name, cx);
        let is_auto_owned = current.is_empty()
            || self
                .auto_named
                .as_deref()
                .is_some_and(|auto| auto == current);
        if !is_auto_owned {
            return;
        }
        let next = self.picked.first().cloned().unwrap_or_default();
        if next != current {
            self.auto_named = (!next.is_empty()).then(|| next.clone());
            self.name.update(cx, |s, cx| s.set_value(next, window, cx));
        }
    }

    fn toggle_term(&mut self, label: String, window: &mut Window, cx: &mut Context<Self>) {
        let key = tag_key(&label);
        if key.is_empty() {
            return;
        }
        let before = self.picked.len();
        self.picked.retain(|t| tag_key(t) != key);
        if self.picked.len() == before {
            self.picked.push(label.trim().to_owned());
        }
        self.sync_auto_icon();
        self.sync_auto_name(window, cx);
        cx.notify();
    }

    fn add_typed_tag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let raw = text(&self.tag_input, cx);
        if raw.is_empty() {
            return;
        }
        for part in raw.split(',') {
            let trimmed = part.trim();
            let key = tag_key(trimmed);
            if !key.is_empty() && !self.picked.iter().any(|t| tag_key(t) == key) {
                self.picked.push(trimmed.to_owned());
            }
        }
        self.tag_input
            .update(cx, |s, cx| s.set_value(String::new(), window, cx));
        self.sync_auto_icon();
        self.sync_auto_name(window, cx);
        cx.notify();
    }

    fn add_manual_game(
        &mut self,
        primary_key: String,
        copy_keys: &[String],
        cx: &mut Context<Self>,
    ) {
        for key in copy_keys {
            self.excluded_games.remove(key);
        }
        self.included_games.insert(primary_key);
        cx.notify();
    }

    fn remove_manual_game(&mut self, copy_keys: &[String], cx: &mut Context<Self>) {
        let mut changed = false;
        for key in copy_keys {
            changed |= self.included_games.remove(key);
        }
        if changed {
            cx.notify();
        }
    }

    fn exclude_game(&mut self, primary_key: String, copy_keys: &[String], cx: &mut Context<Self>) {
        for key in copy_keys {
            self.included_games.remove(key);
        }
        self.excluded_games.insert(primary_key);
        cx.notify();
    }

    fn restore_excluded(&mut self, copy_keys: &[String], cx: &mut Context<Self>) {
        let mut changed = false;
        for key in copy_keys {
            changed |= self.excluded_games.remove(key);
        }
        if changed {
            cx.notify();
        }
    }

    fn draft(&self, cx: &App) -> SmartCategory {
        build_collection_category(
            &self.base,
            text(&self.name, cx),
            self.colour.clone(),
            self.icon.clone(),
            self.pinned,
            &self.picked,
            &self.included_games,
            &self.excluded_games,
        )
    }

    fn name_result(&self, cx: &App) -> Result<String, NameError> {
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

    fn ensure_preview(&mut self, draft: &SmartCategory, cx: &App) -> usize {
        let inputs = backend(cx).category_inputs();
        let lib = models(cx).library.read(cx);
        let key = IndexKey::new(&lib.snapshot, &lib.user, &inputs);
        let input = PreviewInput::from_draft(draft, key);
        if let Some(prev) = &self.preview
            && prev.input == input
        {
            return prev.count;
        }
        let today = chrono::Local::now().date_naive();
        let count = count_matches(
            draft,
            &lib.snapshot,
            &lib.user,
            &inputs,
            today,
            &chrono::Local,
        );
        let rule_matched = rule_matches(
            draft,
            &lib.snapshot,
            &lib.user,
            &inputs,
            today,
            &chrono::Local,
        );
        let unified = build_unified_rows(
            &lib.snapshot,
            &lib.user,
            &rule_matched,
            &self.included_games,
            &self.excluded_games,
        );
        self.preview = Some(CollectionPreview {
            input,
            count,
            rule_matched,
            unified,
        });
        count
    }

    fn sync_games_list(
        &mut self,
        draft: &SmartCategory,
        query_lower: &str,
        rem_size: Pixels,
        cx: &App,
    ) {
        self.ensure_preview(draft, cx);
        let Some(preview) = self.preview.as_ref() else {
            return;
        };
        if let Some(cache) = self.games_cache.as_ref()
            && cache.input == preview.input
            && cache.query_lower == query_lower
            && cache.rem_size == rem_size
        {
            return;
        }
        let rows = if query_lower.is_empty() {
            preview.unified.rows.clone()
        } else {
            let lib = models(cx).library.read(cx);
            build_search_rows(
                &lib.snapshot,
                query_lower,
                &preview.rule_matched,
                &self.included_games,
                &self.excluded_games,
            )
        };
        let sizes = row_sizes(&rows, rem_size);
        self.games_cache = Some(GamesListCache {
            input: preview.input.clone(),
            query_lower: query_lower.to_owned(),
            rem_size,
            rows,
            sizes,
        });
    }

    fn render_games_rows(&self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(cache) = self.games_cache.as_ref() else {
            return Vec::new();
        };
        let actions = GameRowActions {
            add_manual: Self::add_manual_game,
            remove_manual: Self::remove_manual_game,
            exclude: Self::exclude_game,
            restore: Self::restore_excluded,
        };
        range
            .filter_map(|ix| {
                let row = cache.rows.get(ix)?;
                Some(render_game_row(ix, row, actions, cx))
            })
            .collect()
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

/// Open the hybrid collection creator (`editing == None`) or editor (`Some(id)`).
///
/// Smart categories with non-tag/genre rules or `Match::All` automatically open
/// the full rule editor so saving never strips advanced rules.
pub fn open_collection_dialog(editing: Option<String>, window: &mut Window, cx: &mut App) {
    open_collection_dialog_with_games(editing, Vec::new(), window, cx);
}

/// Open the hybrid collection dialog with `initial_games` pre-added to the
/// collection's manual game list (used by "+ New collection…" from a game's
/// context menu or the bulk selection bar).
pub fn open_collection_dialog_with_games(
    editing: Option<String>,
    initial_games: Vec<String>,
    window: &mut Window,
    cx: &mut App,
) {
    let base = match &editing {
        Some(id) => {
            let Some(saved) = models(cx)
                .library
                .read(cx)
                .user
                .smart_categories
                .get(id)
                .cloned()
            else {
                return;
            };
            if saved.is_unreadable() {
                return;
            }
            if !is_simple_tag_collection(&saved) {
                super::smart::open_smart_category_editor(Some(id.clone()), None, window, cx);
                return;
            }
            saved
        }
        None => SmartCategory::default(),
    };
    let title = match &editing {
        Some(_) => t_args("library.collection.edit_title", &[("name", &base.name)]),
        None => t("library.collection.new_title"),
    };
    let view = cx.new(|cx| CollectionDialog::new(editing, base, initial_games, window, cx));
    let width = dialog_width(window, 44.);
    let focus = Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        if focus.replace(false) {
            view.read(cx).name.focus_handle(cx).focus(window, cx);
        }
        dialog.title(title.clone()).w(width).child(view.clone())
    });
}

#[cfg(test)]
mod tests;
