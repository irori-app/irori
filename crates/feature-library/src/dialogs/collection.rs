//! Steam-style hybrid collection dialog ("New collection" / "Edit collection").
//!
//! Creates or edits a [`SmartCategory`] combining optional dynamic tag/genre
//! rules (`Match::Any` across `Rule::Tags` and `Rule::Genre`) with manual
//! game inclusions (`included_games`) and exclusions (`excluded_games`), plus
//! a curated colour and Lucide icon auto-suggested from picked tags.

pub(crate) mod banner;
mod model;
mod pane;
pub(super) use pane::{GamesEditor, GamesPane};
mod render;

#[cfg(test)]
use std::collections::BTreeSet;
#[cfg(test)]
use std::collections::HashSet;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{App, AppContext as _, Context, Entity, Subscription, Window};
use irori_services::SmartCategory;
use irori_services::search::tag_key;

#[cfg(test)]
use irori_services::{Match, Rule};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use super::categories::NameError;
use super::collection_look::LookPickerState;
use super::{labeled_input, open_modal_focused, subscribe_enter, text};

pub use super::collection_tags::POPULAR_TAGS;

pub(crate) use model::{
    available_terms, build_collection_category, delete_collection_with_undo, extract_terms,
    is_simple_tag_collection, match_count_label, save_category_and_notify, validate_category_name,
};

/// The hybrid Steam-style collection editor dialog.
pub struct CollectionDialog {
    id: Option<String>,
    base: SmartCategory,
    name: Entity<InputState>,
    tag_input: Entity<InputState>,
    pane: GamesPane,
    look: LookPickerState,
    pub(super) music: Option<String>,
    pub(super) music_tracks: Option<usize>,
    pub(super) music_missing: bool,
    icon_customized: bool,
    auto_named: Option<String>,
    pinned: bool,
    picked: Vec<String>,

    suggestions: Vec<(String, String, usize)>,

    _subscriptions: Vec<Subscription>,
}

impl GamesEditor for CollectionDialog {
    fn pane(&self) -> &GamesPane {
        &self.pane
    }
    fn pane_mut(&mut self) -> &mut GamesPane {
        &mut self.pane
    }
}
impl CollectionDialog {
    pub fn new(
        id: Option<String>,
        base: SmartCategory,
        initial_games: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let picked = if is_simple_tag_collection(&base) {
            extract_terms(&base)
        } else {
            Vec::new()
        };
        let pinned = base.look.pinned;
        let music = base.look.music.clone();
        let icon_customized = base.look.icon.is_some();
        let icon =
            base.look.icon.clone().or_else(|| {
                irori_ui::categories::suggest_icon_for_terms(&picked).map(str::to_owned)
            });
        let mut included_games = base.included_games.clone();
        let mut excluded_games = base.excluded_games.clone();
        for key in initial_games.into_iter().filter(|k| !k.is_empty()) {
            excluded_games.remove(&key);
            included_games.insert(key);
        }
        let name = labeled_input(
            t("library.collection.name_placeholder"),
            Some(base.name.clone()),
            window,
            cx,
        );
        let tag_input = labeled_input(t("library.collection.tag_placeholder"), None, window, cx);
        let mut pane = GamesPane::new(&base, window, cx);
        pane.included_games = included_games;
        pane.excluded_games = excluded_games;
        let look = LookPickerState::new(
            base.look.colour.clone(),
            icon,
            |this: &mut Self| &mut this.look,
            Some(|this: &mut Self| this.icon_customized = true),
            window,
            cx,
        );
        let library = models(cx).library.clone();
        let ambient = irori_ui::ambient_media::controller(cx);
        let suggestions = available_terms(&library.read(cx).snapshot);
        cx.on_release(|_, cx| irori_ui::ambient_media::stop_audition(cx))
            .detach();
        let subscriptions = vec![
            cx.observe(&ambient, |_, _, cx| cx.notify()),
            cx.observe(&library, |this, library, cx| {
                this.suggestions = available_terms(&library.read(cx).snapshot);
                cx.notify();
            }),
            cx.subscribe_in(&name, window, |this, _, event, window, cx| match event {
                InputEvent::Change => {
                    if this.auto_named.as_deref() != Some(text(&this.name, cx).as_str()) {
                        this.auto_named = None;
                    }
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => this.save(window, cx),
                _ => {}
            }),
            subscribe_enter(&tag_input, window, cx, Self::add_typed_tag),
        ];
        let mut this = Self {
            id,
            base,
            name,
            tag_input,
            pane,
            look,
            music,
            music_tracks: None,
            music_missing: false,
            icon_customized,
            auto_named: None,
            pinned,
            picked,

            suggestions,

            _subscriptions: subscriptions,
        };
        this.probe_music(cx);
        this
    }

    pub(super) fn set_music(&mut self, next: Option<String>, cx: &mut Context<Self>) {
        self.music = next;
        self.music_tracks = None;
        self.music_missing = false;
        self.probe_music(cx);
        cx.notify();
    }

    fn probe_music(&mut self, cx: &mut Context<Self>) {
        let Some(raw) = self
            .music
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            return;
        };
        let path = std::path::PathBuf::from(raw);
        let key = raw.to_string();
        let b = backend(cx);
        let task = irori_ui::state::run_infallible(cx, async move {
            let info = b.metadata.probe_local_media(path.clone()).await;
            let count = if info.is_dir {
                Some(b.metadata.list_audio_folder(path).await.len())
            } else {
                None
            };
            (info.exists, count)
        });
        cx.spawn(async move |this, cx| {
            let Some((exists, count)) = task.await else {
                return;
            };
            this.update(cx, |this, cx| {
                if this.music.as_deref().map(str::trim) == Some(key.as_str()) {
                    this.music_missing = !exists;
                    this.music_tracks = count;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn sync_auto_icon(&mut self) {
        if !self.icon_customized {
            self.look.icon =
                irori_ui::categories::suggest_icon_for_terms(&self.picked).map(str::to_owned);
        }
    }

    fn sync_auto_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.id.is_some() {
            return;
        }
        let current = text(&self.name, cx);
        if !current.is_empty() && self.auto_named.as_deref() != Some(current.as_str()) {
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
        for trimmed in raw.split(',').map(str::trim) {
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

    fn draft(&self, cx: &App) -> SmartCategory {
        let mut next = build_collection_category(
            &self.base,
            text(&self.name, cx),
            self.look.colour.clone(),
            self.look.icon.clone(),
            self.pinned,
            &self.picked,
            &self.pane.included_games,
            &self.pane.excluded_games,
        );
        if self.picked.is_empty() && self.base.rules.is_empty() && !self.base.manual_only {
            next.manual_only = false;
            next.matching = self.base.matching.clone();
        }
        next.look.music = self
            .music
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        self.pane.banner.apply(&mut next);
        next
    }

    fn name_result(&self, cx: &App) -> Result<String, NameError> {
        validate_category_name(
            self.id.as_deref(),
            &self.base.name,
            &text(&self.name, cx),
            cx,
        )
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(name) = self.name_result(cx) else {
            return;
        };
        let category = self.draft(cx);
        save_category_and_notify(self.id.as_deref(), name, category, window, cx);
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
        None => {
            let mut base = SmartCategory::default();
            base.manual_only = true;
            base
        }
    };
    open_collection_draft(editing, base, initial_games, window, cx);
}
pub(crate) fn open_collection_draft(
    editing: Option<String>,
    base: SmartCategory,
    initial_games: Vec<String>,
    window: &mut Window,
    cx: &mut App,
) {
    let title = match &editing {
        Some(_) => t_args("library.collection.edit_title", &[("name", &base.name)]),
        None => t("library.collection.new_title"),
    };
    let view = cx.new(|cx| CollectionDialog::new(editing, base, initial_games, window, cx));
    let focus = view.read(cx).name.clone();
    open_modal_focused(title, 52.0, view, focus, window, cx);
}

#[cfg(test)]
mod tests;
