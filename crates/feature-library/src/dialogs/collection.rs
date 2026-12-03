//! Steam-style hybrid collection dialog ("New collection" / "Edit collection").
//!
//! Creates or edits a [`SmartCategory`] combining optional dynamic tag/genre
//! rules (`Match::Any` across `Rule::Tags` and `Rule::Genre`) with manual
//! game inclusions (`included_games`) and exclusions (`excluded_games`), plus
//! a curated colour and Lucide icon auto-suggested from picked tags.

use std::cell::Cell;
use std::collections::{BTreeSet, HashSet};
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _,
    VirtualListScrollHandle, WindowExt as _, h_flex, v_flex, v_virtual_list,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, Focusable as _, InteractiveElement as _,
    IntoElement, ParentElement as _, Pixels, Render, ScrollStrategy, SharedString, Size,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, rems,
};
use irori_services::search::tag_key;
use irori_services::smart_categories::{IndexKey, count_matches, format_hex_colour, rule_matches};
use irori_services::{Condition, Match, Rule, SmartCategory};
use irori_ui::components::{ColorWheel, ColorWheelLabels, ColorWheelPick, ColorWheelReset};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::{backend, models};

use super::categories::{NameError, validate_name};
use super::collection_games::{
    GameRow, GameRowActions, UnifiedGames, build_search_rows, build_unified_rows, render_game_row,
    row_sizes,
};
use super::collection_look::{
    IconPickerPopover, collection_quick_swatches, initial_wheel_hex, render_colour_picker,
    render_icon_picker,
};
use super::{dialog_width, text};
use crate::views::{self, TabKey};

/// Popular tag and genre suggestions offered alongside tags found in the user's library.
pub const POPULAR_TAGS: &[&str] = &[
    "Souls-like",
    "Metroidvania",
    "Roguelike",
    "Roguelite",
    "Anime",
    "JRPG",
    "CRPG",
    "ARPG",
    "Action",
    "Adventure",
    "RPG",
    "Indie",
    "Strategy",
    "Simulation",
    "Horror",
    "Survival",
    "Survival Horror",
    "Psychological Horror",
    "Open World",
    "Sandbox",
    "Platformer",
    "2D Platformer",
    "3D Platformer",
    "Puzzle",
    "FPS",
    "Third-Person Shooter",
    "Shooter",
    "Looter Shooter",
    "Tactical",
    "Turn-Based",
    "Deckbuilder",
    "Bullet Hell",
    "Hack and Slash",
    "Beat 'em up",
    "Stealth",
    "RTS",
    "4X",
    "Grand Strategy",
    "City Builder",
    "Tower Defense",
    "Management",
    "Farming Sim",
    "Life Sim",
    "Cozy",
    "Relaxing",
    "Visual Novel",
    "Point & Click",
    "Narrative",
    "Story Rich",
    "Choices Matter",
    "Mystery",
    "Detective",
    "Cyberpunk",
    "Sci-Fi",
    "Fantasy",
    "Dark Fantasy",
    "Post-Apocalyptic",
    "Medieval",
    "Pixel Graphics",
    "Retro",
    "Isometric",
    "Top-Down",
    "Co-op",
    "Local Co-op",
    "Online Co-op",
    "Multiplayer",
    "PvP",
    "Singleplayer",
    "MMO",
    "Racing",
    "Sports",
    "Fighting",
    "Rhythm",
    "VR",
    "Arcade",
    "Casual",
    "Free to Play",
    "Crafting",
    "Base Building",
    "Exploration",
];

/// Whether `category` is a simple `Match::Any` tag/genre (or manual-only)
/// collection that can be edited safely in [`CollectionDialog`] without losing
/// other rule types or `Match::All` semantics.
pub(crate) fn is_simple_tag_collection(category: &SmartCategory) -> bool {
    !category.is_unreadable()
        && category.matching == Match::Any
        && category
            .rules
            .iter()
            .all(|c| matches!(c.rule, Some(Rule::Tags { .. } | Rule::Genre { .. })))
}

/// Extract every tag and genre currently matched by `category`, deduplicated by [`tag_key`].
pub(crate) fn extract_terms(category: &SmartCategory) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for cond in &category.rules {
        let items: &[String] = match &cond.rule {
            Some(Rule::Tags { tags }) => tags,
            Some(Rule::Genre { genres }) => genres,
            _ => continue,
        };
        for raw in items {
            let trimmed = raw.trim();
            let key = tag_key(trimmed);
            if !key.is_empty() && seen.insert(key) {
                out.push(trimmed.to_owned());
            }
        }
    }
    out
}

/// Build a [`SmartCategory`] from `base`, replacing its name, colour, icon,
/// sidebar pin state, tag/genre rules, manually included games, and manually
/// excluded games while preserving any unknown fields and `leave_out` rows.
#[allow(clippy::too_many_arguments)] // Pure builder mirroring CollectionDialog fields.
pub(crate) fn build_collection_category(
    base: &SmartCategory,
    name: String,
    colour: Option<String>,
    icon: Option<String>,
    pinned: bool,
    terms: &[String],
    included_games: &BTreeSet<String>,
    excluded_games: &BTreeSet<String>,
) -> SmartCategory {
    let mut next = base.clone();
    next.name = name;
    next.matching = Match::Any;
    next.look.pinned = pinned;
    next.look.colour = colour;
    next.look.icon = icon.filter(|slug| slug != "sparkles");
    next.included_games = included_games.clone();
    next.excluded_games = excluded_games.clone();
    let cleaned: Vec<String> = {
        let mut seen = HashSet::new();
        let mut list = Vec::new();
        for term in terms {
            let trimmed = term.trim();
            let key = tag_key(trimmed);
            if !key.is_empty() && seen.insert(key) {
                list.push(trimmed.to_owned());
            }
        }
        list
    };
    next.manual_only = cleaned.is_empty();
    next.rules = if cleaned.is_empty() {
        Vec::new()
    } else {
        vec![
            Condition::new(Rule::Tags {
                tags: cleaned.clone(),
            }),
            Condition::new(Rule::Genre { genres: cleaned }),
        ]
    };
    next
}

/// Combine library tags, library genres, and [`POPULAR_TAGS`] into a deduplicated
/// list of `(key, display_name)`. Tags actually present in the user's library come
/// first (ordered by frequency descending, then alphabetically) so real library
/// genres appear immediately for 1-click picking, followed by remaining popular tags.
pub(crate) fn available_terms(library: &irori_services::LibrarySnapshot) -> Vec<(String, String)> {
    let mut map: std::collections::HashMap<String, (String, usize)> =
        std::collections::HashMap::new();
    for game in &library.games {
        let mut seen_in_game = HashSet::new();
        for raw in game.store_tags.iter().chain(game.genres.iter()) {
            let trimmed = raw.trim();
            let key = tag_key(trimmed);
            if key.is_empty() || !seen_in_game.insert(key.clone()) {
                continue;
            }
            let entry = map
                .entry(key)
                .or_insert_with(|| (trimmed.to_owned(), 0usize));
            entry.1 += 1;
        }
    }
    for (k, name) in crate::filter::present_genres(library) {
        let key = tag_key(&name);
        let resolved = if !key.is_empty() { key } else { k };
        if !resolved.is_empty() {
            map.entry(resolved).or_insert((name, 1));
        }
    }
    for &popular in POPULAR_TAGS {
        let key = tag_key(popular);
        map.entry(key).or_insert_with(|| (popular.to_owned(), 0));
    }
    let mut out: Vec<(String, String, usize)> = map
        .into_iter()
        .map(|(k, (name, count))| (k, name, count))
        .collect();
    out.sort_by(|(ka, na, ca), (kb, nb, cb)| {
        cb.cmp(ca)
            .then_with(|| na.to_lowercase().cmp(&nb.to_lowercase()))
            .then_with(|| ka.cmp(kb))
    });
    out.into_iter().map(|(k, name, _)| (k, name)).collect()
}

/// Delete smart category `id`, remove its tab metadata, and push an Undo notification.
pub(crate) fn delete_collection_with_undo(id: String, window: &mut Window, cx: &mut App) {
    let saved = models(cx)
        .library
        .read(cx)
        .user
        .smart_categories
        .get(&id)
        .cloned();
    let Some(removed) = saved else {
        return;
    };
    let name = removed.name.clone();
    let b = backend(cx);
    let delete_id = id.clone();
    irori_ui::state::run_infallible(cx, async move {
        b.userdata.delete_smart_category(&delete_id);
    })
    .detach();
    let tab_key = TabKey::Collection(id.clone());
    let saved_prefs = views::saved_views(cx).update(cx, |m, cx| {
        m.update(
            |v| {
                let prefs = v.take_tab_prefs(&tab_key);
                v.forget_tab(&tab_key);
                prefs
            },
            cx,
        )
    });
    if let Some(filters) = crate::filters_panel::active_filters(cx) {
        let forget_id = id.clone();
        filters.update(cx, |m, cx| m.update(|f| f.forget_smart(&forget_id), cx));
    }

    let restore_backend = backend(cx);
    let restore_id = id.clone();
    let restore_cat = removed.clone();
    window.push_notification(
        Notification::info(t_args("library.collection.deleted", &[("name", &name)]))
            .action(move |_, _, cx| {
                let note = cx.entity().downgrade();
                let b = restore_backend.clone();
                let id = restore_id.clone();
                let cat = restore_cat.clone();
                let prefs = saved_prefs.clone();
                Button::new("undo-delete-collection")
                    .label(t("library.bulk.undo"))
                    .small()
                    .on_click(move |_, window, cx| {
                        let b = b.clone();
                        let id_copy = id.clone();
                        let cat_copy = cat.clone();
                        irori_ui::state::run_infallible(cx, async move {
                            b.userdata.save_smart_category(Some(&id_copy), cat_copy);
                        })
                        .detach();
                        let key = TabKey::Collection(id.clone());
                        let prefs = prefs.clone();
                        views::saved_views(cx).update(cx, |m, cx| {
                            m.update(
                                |v| {
                                    v.ensure_tab_visible(&key);
                                    if let Some(prefs) = prefs {
                                        v.restore_tab_prefs(&key, prefs);
                                    }
                                },
                                cx,
                            )
                        });
                        let _ = note.update(cx, |n, cx| n.dismiss(window, cx));
                    })
            })
            .autohide(true),
        cx,
    );
}

/// Inputs that affect rule evaluation and the unified `Games` pane.
///
/// Excluding cosmetic fields (`name`, `look`) keeps name edits, colour picks,
/// and icon changes from re-evaluating the library.
#[derive(Clone, PartialEq)]
struct PreviewInput {
    matching: Match,
    rules: Vec<Condition>,
    leave_out: Vec<Condition>,
    manual_only: bool,
    included_games: BTreeSet<String>,
    excluded_games: BTreeSet<String>,
    index: IndexKey,
}

impl PreviewInput {
    fn from_draft(draft: &SmartCategory, index: IndexKey) -> Self {
        Self {
            matching: draft.matching.clone(),
            rules: draft.rules.clone(),
            leave_out: draft.leave_out.clone(),
            manual_only: draft.manual_only,
            included_games: draft.included_games.clone(),
            excluded_games: draft.excluded_games.clone(),
            index,
        }
    }
}

struct CollectionPreview {
    input: PreviewInput,
    count: usize,
    rule_matched: HashSet<irori_core::GameId>,
    unified: UnifiedGames,
}

struct GamesListCache {
    input: PreviewInput,
    query_lower: String,
    rem_size: Pixels,
    rows: Vec<GameRow>,
    sizes: Rc<Vec<Size<Pixels>>>,
}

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

    fn render_games_rows(
        &mut self,
        range: Range<usize>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(cache) = self.games_cache.as_ref() else {
            return Vec::new();
        };
        let actions = GameRowActions {
            add_manual: Self::add_manual_game,
            remove_manual: Self::remove_manual_game,
            exclude: Self::exclude_game,
            restore: Self::restore_excluded,
        };
        let visible: Vec<(usize, GameRow)> = range
            .filter_map(|ix| cache.rows.get(ix).cloned().map(|row| (ix, row)))
            .collect();
        visible
            .iter()
            .map(|(ix, row)| render_game_row(*ix, row, actions, cx))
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

    fn render_colour_picker(&self, cx: &mut Context<Self>) -> AnyElement {
        let picker = render_colour_picker(
            self.colour.as_deref(),
            self.color_popover_open,
            self.color_wheel.clone(),
            |this, _, cx| this.set_colour(None, cx),
            |this, c, _, cx| this.set_colour(Some(c.to_owned()), cx),
            |this, open, window, cx| this.on_colour_popover_toggle(open, window, cx),
            cx,
        );
        h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .flex_wrap()
            .gap_3()
            .child(div().flex_1().min_w_0().child(picker))
            .child(
                div()
                    .flex_none()
                    .debug_selector(|| "collection-pin-sidebar".into())
                    .child(
                        Checkbox::new("collection-pin-sidebar")
                            .label(t("library.categories.pin"))
                            .checked(self.pinned)
                            .on_change(cx.listener(|this, checked: &bool, _, cx| {
                                this.pinned = *checked;
                                cx.notify();
                            })),
                    ),
            )
            .into_any_element()
    }

    fn render_icon_picker(&self, cx: &mut Context<Self>) -> AnyElement {
        render_icon_picker(
            self.colour.as_deref(),
            self.icon.as_deref(),
            self.icon_popover_open,
            self.icon_popover.clone(),
            |this, slug, _, cx| this.set_icon(slug, cx),
            |this, open, window, cx| this.on_icon_popover_toggle(open, window, cx),
            cx,
        )
    }

    fn render_games_column(
        &mut self,
        draft: &SmartCategory,
        rem_size: Pixels,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let query = text(&self.game_search, cx);
        let query_lower = query.to_lowercase();
        self.sync_games_list(draft, &query_lower, rem_size, cx);

        let active_count = self
            .preview
            .as_ref()
            .map_or(0, |prev| prev.unified.active_count);
        let sizes = self
            .games_cache
            .as_ref()
            .map(|cache| cache.sizes.clone())
            .unwrap_or_else(|| Rc::new(Vec::new()));
        let is_empty = sizes.is_empty();

        let theme = cx.theme();
        let primary = theme.primary;
        let active_fg = legible(primary, &[theme.background], TEXT_CONTRAST, cx);
        let muted = theme.muted_foreground;
        let picker_bg = theme.secondary.opacity(0.24);

        let body: AnyElement = if is_empty {
            if !query_lower.is_empty() {
                div()
                    .debug_selector(|| "collection-games-no-match".into())
                    .w_full()
                    .py_6()
                    .px_3()
                    .text_xs()
                    .text_color(muted)
                    .flex()
                    .justify_center()
                    .child(t_args(
                        "library.collection.no_games_match",
                        &[("query", query.as_str())],
                    ))
                    .into_any_element()
            } else {
                div()
                    .debug_selector(|| "collection-games-empty".into())
                    .w_full()
                    .p_3()
                    .text_xs()
                    .text_color(muted)
                    .child(t("library.collection.games_empty"))
                    .into_any_element()
            }
        } else {
            div()
                .size_full()
                .p_2()
                .pr_3()
                .child(
                    v_virtual_list(
                        cx.entity(),
                        "collection-games-virtual-list",
                        sizes,
                        |this, range, _, cx| this.render_games_rows(range, cx),
                    )
                    .track_scroll(&self.games_scroll)
                    .size_full(),
                )
                .into_any_element()
        };

        v_flex()
            .flex_1()
            .min_w_0()
            .gap_1p5()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .debug_selector(|| "collection-games-heading".into())
                            .text_xs()
                            .font_semibold()
                            .text_color(muted)
                            .child(t("library.collection.games_heading")),
                    )
                    .when(active_count > 0, |el| {
                        el.child(
                            div()
                                .debug_selector(|| "collection-games-count".into())
                                .text_xs()
                                .font_medium()
                                .text_color(active_fg)
                                .child(active_count.to_string()),
                        )
                    }),
            )
            .child(
                div()
                    .w_full()
                    .debug_selector(|| "collection-game-search".into())
                    .child(
                        Input::new(&self.game_search)
                            .small()
                            .cleanable(true)
                            .prefix(Icon::new(IconName::Search).xsmall()),
                    ),
            )
            .child(
                div()
                    .debug_selector(|| "collection-games-viewport".into())
                    .w_full()
                    .rounded(rems(0.75))
                    .bg(picker_bg)
                    .border_1()
                    .border_color(irori_ui::surface::hairline_color(cx))
                    .overflow_hidden()
                    .child(
                        div()
                            .id("collection-games-picker")
                            .debug_selector(|| "collection-games-picker".into())
                            .relative()
                            .w_full()
                            .h(rems(15.5))
                            .child(body)
                            .when(!is_empty, |el| el.vertical_scrollbar(&self.games_scroll)),
                    ),
            )
            .into_any_element()
    }
}

impl Render for CollectionDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rem_size = window.rem_size();
        let draft = self.draft(cx);
        let count = self.ensure_preview(&draft, cx);
        let name = self.name_result(cx);
        let can_save = name.is_ok();
        let query = text(&self.tag_input, cx);
        let query_key = tag_key(&query);
        let query_lower = query.to_lowercase();
        let picked_keys: HashSet<String> = self.picked.iter().map(|p| tag_key(p)).collect();

        let theme = cx.theme();
        let primary = theme.primary;
        let active_fg = legible(primary, &[theme.background], TEXT_CONTRAST, cx);
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let border = theme.border;
        let idle_bg = theme.secondary.opacity(0.35);
        let hover_bg = theme.secondary.opacity(0.8);
        let picker_bg = theme.secondary.opacity(0.24);
        let count_idle_bg = theme.secondary.opacity(0.45);
        let mono = theme.mono_font_family.clone();
        let danger = theme.danger;

        let colour_row = self.render_colour_picker(cx);
        let icon_picker = self.render_icon_picker(cx);
        let games_column = self.render_games_column(&draft, rem_size, cx);
        let has_picked = !self.picked.is_empty();
        let picked_chips: Vec<AnyElement> = self
            .picked
            .iter()
            .enumerate()
            .map(|(ix, label)| {
                let remove_label = label.clone();
                h_flex()
                    .id(SharedString::from(format!("collection-picked-{ix}")))
                    .items_center()
                    .gap_1()
                    .px_2()
                    .py_0p5()
                    .rounded_md()
                    .bg(primary.opacity(0.18))
                    .border_1()
                    .border_color(primary)
                    .text_xs()
                    .font_semibold()
                    .text_color(active_fg)
                    .cursor_pointer()
                    .child(label.clone())
                    .child(Icon::new(IconName::X).xsmall())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.toggle_term(remove_label.clone(), window, cx);
                    }))
                    .into_any_element()
            })
            .collect();

        let suggestion_chips: Vec<AnyElement> = self
            .suggestions
            .iter()
            .filter(|(k, label)| {
                query_key.is_empty()
                    || k.contains(&query_key)
                    || label.to_lowercase().contains(&query_lower)
            })
            .enumerate()
            .map(|(ix, (key, label))| {
                let selected = picked_keys.contains(key);
                let click_label = label.clone();
                let slug = key.clone();
                h_flex()
                    .id(SharedString::from(format!("collection-tag-{ix}")))
                    .debug_selector(move || format!("collection-tag-{slug}"))
                    .max_w_full()
                    .min_w_0()
                    .items_center()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .cursor_pointer()
                    .keyboard_focusable(cx)
                    .text_xs()
                    .when(selected, |el| {
                        el.bg(primary.opacity(0.18))
                            .border_color(primary)
                            .text_color(active_fg)
                            .font_semibold()
                    })
                    .when(!selected, |el| {
                        el.bg(idle_bg)
                            .border_color(border)
                            .text_color(muted)
                            .hover(move |s| s.bg(hover_bg).text_color(fg))
                    })
                    .child(div().min_w_0().truncate().child(label.clone()))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.toggle_term(click_label.clone(), window, cx);
                    }))
                    .into_any_element()
            })
            .collect();

        let editing_id = self.id.clone();
        let count_label = match count {
            0 => t("library.collection.zero_games"),
            1 => t("library.smart.matches_one"),
            n => t_args("library.smart.matches_other", &[("count", &n.to_string())]),
        };

        let tags_column = v_flex()
            .flex_1()
            .min_w_0()
            .gap_1p5()
            .child(
                div()
                    .text_xs()
                    .font_semibold()
                    .text_color(muted)
                    .child(t("library.collection.tags_heading")),
            )
            .child(
                h_flex()
                    .w_full()
                    .gap_1p5()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .debug_selector(|| "collection-tag-input".into())
                            .child(Input::new(&self.tag_input).small().cleanable(true)),
                    )
                    .child(
                        Button::new("collection-add-tag")
                            .small()
                            .outline()
                            .icon(IconName::Plus)
                            .label(t("library.collection.add_tag"))
                            .disabled(query.is_empty())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.add_typed_tag(window, cx);
                            })),
                    ),
            )
            .when(has_picked, |el| {
                el.child(h_flex().w_full().flex_wrap().gap_1().children(picked_chips))
            })
            .child(
                div()
                    .debug_selector(|| "collection-tag-viewport".into())
                    .w_full()
                    .rounded(rems(0.75))
                    .bg(picker_bg)
                    .border_1()
                    .border_color(irori_ui::surface::hairline_color(cx))
                    .overflow_hidden()
                    .child(
                        v_flex()
                            .id("collection-tag-picker")
                            .debug_selector(|| "collection-tag-picker".into())
                            .w_full()
                            .h(rems(15.5))
                            .overflow_y_scrollbar()
                            .p_2()
                            .pr_3()
                            .child(
                                h_flex()
                                    .w_full()
                                    .flex_wrap()
                                    .gap_1p5()
                                    .children(suggestion_chips),
                            ),
                    ),
            );

        let hairline = irori_ui::surface::hairline_color(cx);
        let count_pill = h_flex()
            .items_center()
            .px_2p5()
            .py_0p5()
            .rounded_full()
            .font_family(mono)
            .text_xs()
            .font_semibold()
            .border_1()
            .when_else(
                count > 0,
                |el| {
                    el.bg(primary.opacity(0.14))
                        .border_color(primary.opacity(0.35))
                        .text_color(active_fg)
                },
                |el| {
                    el.bg(count_idle_bg)
                        .border_color(hairline)
                        .text_color(muted)
                },
            )
            .child(count_label);

        let preview_glyph =
            irori_ui::categories::icon_by_name(self.icon.as_deref(), IconName::Sparkles);
        let preview_tint =
            irori_ui::categories::colour(self.colour.as_deref(), cx).unwrap_or(active_fg);

        v_flex()
            .id("collection-dialog")
            .debug_selector(|| "collection-dialog".into())
            .w_full()
            .gap_3()
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        Input::new(&self.name)
                            .prefix(Icon::new(preview_glyph).small().text_color(preview_tint)),
                    )
                    .when(name == Err(NameError::Exists), |el| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(danger)
                                .child(NameError::Exists.message()),
                        )
                    }),
            )
            .child(
                v_flex()
                    .w_full()
                    .gap_2p5()
                    .px_3()
                    .py_2p5()
                    .rounded(rems(0.75))
                    .bg(picker_bg)
                    .border_1()
                    .border_color(hairline)
                    .child(colour_row)
                    .child(icon_picker),
            )
            .child(
                h_flex()
                    .w_full()
                    .gap_3()
                    .items_start()
                    .child(tags_column)
                    .child(games_column),
            )
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .pt_2()
                    .border_t_1()
                    .border_color(hairline)
                    .child(h_flex().items_center().gap_2().child(count_pill).when_some(
                        editing_id,
                        |el, id| {
                            el.child(
                                Button::new("collection-advanced-rules")
                                    .xsmall()
                                    .ghost()
                                    .icon(IconName::Settings2)
                                    .label(t("library.categories.edit_rules"))
                                    .on_click(move |_, window, cx| {
                                        window.close_dialog(cx);
                                        super::smart::open_smart_category_editor(
                                            Some(id.clone()),
                                            None,
                                            window,
                                            cx,
                                        );
                                    }),
                            )
                        },
                    ))
                    .child(
                        h_flex()
                            .justify_end()
                            .gap_2()
                            .child(
                                Button::new("collection-cancel")
                                    .ghost()
                                    .rounded_full()
                                    .label(t("library.common.cancel"))
                                    .on_click(|_, window, cx| window.close_dialog(cx)),
                            )
                            .child(
                                Button::new("collection-save")
                                    .primary()
                                    .rounded_full()
                                    .icon(if self.id.is_some() {
                                        IconName::Check
                                    } else {
                                        IconName::Plus
                                    })
                                    .label(if self.id.is_some() {
                                        t("library.common.save")
                                    } else {
                                        t("library.collection.create")
                                    })
                                    .disabled(!can_save)
                                    .on_click(
                                        cx.listener(|this, _, window, cx| this.save(window, cx)),
                                    ),
                            ),
                    ),
            )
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
mod tests {
    use super::*;

    #[test]
    fn builds_and_extracts_hybrid_collection_preserving_inclusions_exclusions_and_icon() {
        let mut base = SmartCategory::default();
        base.excluded_games.insert("steam:570".into());
        let mut included = BTreeSet::new();
        included.insert("gog:42".into());
        let built = build_collection_category(
            &base,
            "Souls & Action".into(),
            Some("red".into()),
            Some("flame".into()),
            true,
            &[
                "Souls-like".into(),
                "souls-like".into(),
                " Action ".into(),
                "".into(),
            ],
            &included,
            &base.excluded_games,
        );
        assert!(is_simple_tag_collection(&built));
        assert!(!built.manual_only);
        assert_eq!(built.name, "Souls & Action");
        assert_eq!(built.matching, Match::Any);
        assert!(built.look.pinned);
        assert_eq!(built.look.colour.as_deref(), Some("red"));
        assert_eq!(built.look.icon.as_deref(), Some("flame"));
        assert_eq!(built.included_games, included);
        assert_eq!(built.excluded_games, base.excluded_games);
        assert_eq!(built.rules.len(), 2);
        assert_eq!(
            built.rules[0].rule,
            Some(Rule::Tags {
                tags: vec!["Souls-like".into(), "Action".into()]
            })
        );
        assert_eq!(
            built.rules[1].rule,
            Some(Rule::Genre {
                genres: vec!["Souls-like".into(), "Action".into()]
            })
        );
        assert_eq!(extract_terms(&built), vec!["Souls-like", "Action"]);

        // Manual-only collection (0 tags) marks `manual_only = true` and normalizes default icon.
        let manual = build_collection_category(
            &SmartCategory::default(),
            "Weekend Backlog".into(),
            None,
            Some("sparkles".into()),
            false,
            &[],
            &included,
            &BTreeSet::new(),
        );
        assert!(is_simple_tag_collection(&manual));
        assert!(manual.manual_only);
        assert!(!manual.look.pinned);
        assert!(manual.rules.is_empty());
        assert_eq!(manual.look.icon, None);
        assert_eq!(manual.included_games, included);
    }

    #[test]
    fn non_tag_or_match_all_smart_categories_are_not_simple_tag_collections() {
        let with_installed = SmartCategory::new(
            "Installed RPGs",
            Match::Any,
            vec![
                Rule::Tags {
                    tags: vec!["RPG".into()],
                },
                Rule::Installed { installed: true },
            ],
            vec![],
        );
        assert!(!is_simple_tag_collection(&with_installed));

        let match_all_tags = SmartCategory::new(
            "Action AND RPG",
            Match::All,
            vec![
                Rule::Tags {
                    tags: vec!["Action".into()],
                },
                Rule::Genre {
                    genres: vec!["RPG".into()],
                },
            ],
            vec![],
        );
        assert!(!is_simple_tag_collection(&match_all_tags));
    }

    #[test]
    fn popular_tags_include_souls_like_and_have_65_plus_unique_keys() {
        let mut keys = HashSet::new();
        for &tag in POPULAR_TAGS {
            let key = tag_key(tag);
            assert!(!key.is_empty(), "empty key for {tag}");
            assert!(keys.insert(key), "duplicate tag_key for {tag}");
        }
        assert!(
            keys.len() >= 65,
            "expected at least 65 curated gamer tags, got {}",
            keys.len()
        );
        assert!(
            keys.contains(&tag_key("Souls-like")),
            "POPULAR_TAGS must include Souls-like"
        );
    }
}
