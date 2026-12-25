//! The Wine or Proton build and the prefix a Windows game plays with, chosen
//! where a game enters the library (an added app, an existing install).
//!
//! The choice starts at what the game already uses: its own build and prefix
//! when it has them, else "Default", which follows the game defaults. Only a
//! choice that differs from that is written, as the per-game `wineVersion`
//! and `winePrefix` overrides, so a game left on "Default" keeps following
//! the defaults when they change.

use std::path::{Path, PathBuf};

use gpui_kit::assets::IconName;
use gpui_kit::component::IndexPath;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::select::{Select, SelectEvent, SelectItem, SelectState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, PathPromptOptions,
    Render, SharedString, Styled as _, Subscription, Window, div,
};
use irori_core::{GameId, GameInfo, WineInstallation};
use irori_runtime::discovery::WineSource;
use irori_services::{Backend, PrefixChoice};

use crate::i18n::{t, t_args};
use crate::nav::{Route, navigate};
use crate::state::backend;
use crate::theme::UiColors;

/// One build in the list; the value "" is "Default".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WineItem {
    value: SharedString,
    title: SharedString,
}

impl SelectItem for WineItem {
    type Value = SharedString;

    fn title(&self) -> SharedString {
        self.title.clone()
    }

    fn value(&self) -> &SharedString {
        &self.value
    }
}

type WineSelect = SelectState<Vec<WineItem>>;

/// A build's name in a picker, with where it was found when another build
/// has the same name ([`irori_runtime::wine_installations_with_sources`]).
pub fn build_label(wine: &WineInstallation, source: Option<WineSource>) -> SharedString {
    let Some(source) = source else {
        return wine.name.clone().into();
    };
    let source = match source {
        WineSource::System => t("ui.wine.source.system"),
        WineSource::Custom => t("ui.wine.source.custom"),
        other => other.label().into(),
    };
    t_args(
        "ui.wine.build_with_source",
        &[("name", &wine.name), ("source", &source)],
    )
}

/// What the user chose, as plain data to apply once the game exists.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WineSetup {
    /// The build picked; `None` for "Default".
    pub wine: Option<WineInstallation>,
    /// The prefix as entered; empty for the default location.
    pub prefix: String,
}

/// A per-game setting to write (`Some`) or reset to the defaults (`None`).
pub type SettingChange = (&'static str, Option<serde_json::Value>);

impl WineSetup {
    /// The overrides that make `id` use this choice, given the build and
    /// prefix it is pinned to now (its own overrides, not the defaults).
    pub fn changes(
        &self,
        pinned_wine: Option<&WineInstallation>,
        pinned_prefix: Option<&str>,
        default_prefix: &Path,
    ) -> Vec<SettingChange> {
        let mut out = Vec::new();
        match (&self.wine, pinned_wine) {
            (None, Some(_)) => out.push(("wineVersion", None)),
            (Some(w), pinned) if pinned.is_none_or(|p| p.bin != w.bin) => {
                if let Ok(v) = serde_json::to_value(w) {
                    out.push(("wineVersion", Some(v)));
                }
            }
            _ => {}
        }
        let prefix = self.prefix.trim();
        if prefix.is_empty() {
            if pinned_prefix.is_some() {
                out.push(("winePrefix", None));
            }
        } else if pinned_prefix != Some(prefix)
            && !(pinned_prefix.is_none()
                && irori_core::paths::expand_home(prefix) == default_prefix)
        {
            out.push((
                "winePrefix",
                Some(serde_json::Value::String(prefix.to_string())),
            ));
        }
        out
    }

    /// Write the choice into `game`'s settings.
    pub fn apply(&self, backend: &Backend, id: &GameId, game: &GameInfo) {
        let overrides = backend.settings.overrides(id);
        let effective = backend.settings.game(id);
        let pinned_wine = overrides
            .is_overridden("wineVersion")
            .then_some(&effective.wine_version)
            .filter(|w| w.is_set());
        let pinned_prefix = overrides
            .is_overridden("winePrefix")
            .then_some(effective.wine_prefix.as_str())
            .filter(|p| !p.is_empty());
        let default = irori_runtime::effective_default_prefix(&backend.settings.app(), game);
        for (key, value) in self.changes(pinned_wine, pinned_prefix, &default) {
            backend.settings.set_game_value(id, key, value);
        }
    }
}

/// The build list and prefix field.
pub struct WineChoice {
    /// Every build found; `None` while looking.
    wines: Option<Vec<WineInstallation>>,
    chosen: Option<WineInstallation>,
    select: Entity<WineSelect>,
    prefix: Entity<InputState>,
    per_game_prefix: PathBuf,
    shared_default: Option<PathBuf>,
    prefix_choices: Option<Vec<PrefixChoice>>,
    _subscriptions: Vec<Subscription>,
}

fn folder_basename(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| path.display().to_string())
}

impl WineChoice {
    /// The choice for a game not in the library yet: "Default" and the
    /// effective default prefix (shared default if configured, else
    /// `per_game_prefix`).
    pub fn new(per_game_prefix: &Path, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let shared = irori_runtime::shared_default_prefix(&backend(cx).settings.app());
        Self::with(
            None,
            String::new(),
            per_game_prefix.to_path_buf(),
            shared,
            None,
            window,
            cx,
        )
    }

    /// The choice for `id`, starting at the build and prefix it is pinned to.
    pub fn for_game(
        id: &GameId,
        game: &GameInfo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let b = backend(cx);
        let app = b.settings.app();
        let overrides = b.settings.overrides(id);
        let effective = b.settings.game(id);
        let wine = (overrides.is_overridden("wineVersion") && effective.wine_version.is_set())
            .then(|| effective.wine_version.clone());
        let prefix = if overrides.is_overridden("winePrefix") {
            effective.wine_prefix.clone()
        } else {
            String::new()
        };
        let per_game = irori_runtime::default_prefix(&app, game);
        let shared = irori_runtime::shared_default_prefix(&app);
        Self::with(wine, prefix, per_game, shared, Some(id.clone()), window, cx)
    }

    fn with(
        wine: Option<WineInstallation>,
        prefix: String,
        per_game_prefix: PathBuf,
        shared_default: Option<PathBuf>,
        exclude: Option<GameId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let select = cx.new(|cx| SelectState::new(Vec::<WineItem>::new(), None, window, cx));
        let effective_default = shared_default.as_deref().unwrap_or(&per_game_prefix);
        let placeholder = SharedString::from(effective_default.to_string_lossy().into_owned());
        let prefix = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(placeholder)
                .default_value(prefix)
        });
        let subscriptions = vec![
            cx.subscribe_in(
                &select,
                window,
                |this, _, e: &SelectEvent<Vec<WineItem>>, _, cx| {
                    let SelectEvent::Confirm(value) = e;
                    this.chosen = value.as_ref().filter(|v| !v.is_empty()).and_then(|v| {
                        this.wines
                            .as_ref()?
                            .iter()
                            .find(|w| w.bin == v.as_ref())
                            .cloned()
                    });
                    cx.notify();
                },
            ),
            cx.subscribe(&prefix, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
        ];
        let mut this = Self {
            wines: None,
            chosen: wine,
            select,
            prefix,
            per_game_prefix,
            shared_default,
            prefix_choices: None,
            _subscriptions: subscriptions,
        };
        this.look_for_builds(window, cx);
        this.load_prefix_choices(exclude, window, cx);
        this
    }

    fn effective_default(&self) -> &Path {
        self.shared_default
            .as_deref()
            .unwrap_or(&self.per_game_prefix)
    }

    fn load_prefix_choices(
        &mut self,
        exclude: Option<GameId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = backend(cx);
        let job = b.spawn_blocking({
            let b = b.clone();
            move || match exclude {
                Some(ref id) => b.prefix_choices(id),
                None => b.all_prefix_choices(),
            }
        });
        let task = crate::state::run(cx, async move { Ok(job.await?) });
        cx.spawn_in(window, async move |this, cx| {
            let choices = task.await.unwrap_or_default();
            if let Err(e) = this.update(cx, |this, cx| {
                this.prefix_choices = Some(choices);
                cx.notify();
            }) {
                tracing::debug!("wine choice dropped before prefix list loaded: {e:#}");
            }
        })
        .detach();
    }

    fn look_for_builds(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let app = backend(cx).settings.app();
        let default_name = app.game.wine_version.name.clone();
        let task = crate::state::run(cx, async move {
            Ok(irori_runtime::wine_installations_with_sources(&app).await)
        });
        cx.spawn_in(window, async move |this, cx| {
            let mut found = task.await.unwrap_or_default();
            let _ = this.update_in(cx, |this, window, cx| {
                // A pinned build that is gone stays listed, so it isn't
                // dropped without the user choosing another.
                if let Some(current) = &this.chosen
                    && !found.iter().any(|(w, _)| w.bin == current.bin)
                {
                    found.insert(0, (current.clone(), None));
                }
                let default = if default_name.is_empty() {
                    t("ui.wine.default")
                } else {
                    t_args("ui.wine.default_named", &[("name", &default_name)])
                };
                let items: Vec<WineItem> = std::iter::once(WineItem {
                    value: SharedString::default(),
                    title: default,
                })
                .chain(found.iter().map(|(w, source)| WineItem {
                    value: w.bin.clone().into(),
                    title: build_label(w, *source),
                }))
                .collect();
                let list: Vec<WineInstallation> = found.into_iter().map(|(w, _)| w).collect();
                let selected = this
                    .chosen
                    .as_ref()
                    .and_then(|c| list.iter().position(|w| w.bin == c.bin))
                    .map_or(0, |ix| ix + 1);
                this.select.update(cx, |state, cx| {
                    state.set_items(items, window, cx);
                    state.set_selected_index(Some(IndexPath::default().row(selected)), window, cx);
                });
                this.wines = Some(list);
                cx.notify();
            });
        })
        .detach();
    }

    /// Update the game's isolated per-game prefix target (an added app's
    /// follows its title) and keep the placeholder synced to the effective
    /// default (the shared default when active, else `prefix`).
    pub fn set_default_prefix(&mut self, prefix: &Path, window: &mut Window, cx: &mut App) {
        self.per_game_prefix = prefix.to_path_buf();
        let text = SharedString::from(self.effective_default().to_string_lossy().into_owned());
        self.prefix
            .update(cx, |s, cx| s.set_placeholder(text, window, cx));
    }

    /// Put `prefix` in the prefix field (an installer pinned it).
    pub fn set_prefix(&mut self, prefix: &Path, window: &mut Window, cx: &mut App) {
        let text = prefix.to_string_lossy().into_owned();
        self.prefix
            .update(cx, |s, cx| s.set_value(text, window, cx));
    }

    /// Clear any custom per-game prefix so the game follows the effective default.
    pub fn clear_prefix(&mut self, window: &mut Window, cx: &mut App) {
        self.prefix
            .update(cx, |s, cx| s.set_value(String::new(), window, cx));
    }

    /// The choice as it stands.
    pub fn setup(&self, cx: &App) -> WineSetup {
        WineSetup {
            wine: self.chosen.clone(),
            prefix: self.prefix.read(cx).value().trim().to_string(),
        }
    }

    /// Whether the prefix input overrides the effective default prefix.
    pub fn has_custom_prefix(&self, cx: &App) -> bool {
        let raw = self.prefix.read(cx).value();
        let trimmed = raw.trim();
        !trimmed.is_empty() && irori_core::paths::expand_home(trimmed) != self.effective_default()
    }

    /// Whether this choice is currently inheriting a shared default prefix.
    pub fn uses_shared_default(&self, cx: &App) -> bool {
        self.shared_default.is_some() && !self.has_custom_prefix(cx)
    }

    /// Short display name for the active Wine or Proton build, suitable for
    /// a collapsed compatibility summary row.
    pub fn build_summary(&self, cx: &App) -> SharedString {
        if let Some(chosen) = &self.chosen {
            return chosen.name.clone().into();
        }
        let default_name = backend(cx).settings.app().game.wine_version.name.clone();
        if !default_name.is_empty() {
            return default_name.into();
        }
        if self.wines.is_none() {
            return t("ui.wine.looking");
        }
        t("ui.wine.default")
    }

    /// Whether the user picked a non-default build or custom prefix path.
    pub fn is_customized(&self, cx: &App) -> bool {
        self.chosen.is_some() || self.has_custom_prefix(cx)
    }

    /// Whether build discovery finished without finding any Wine or Proton build.
    pub fn has_no_builds(&self) -> bool {
        self.wines.as_ref().is_some_and(Vec::is_empty)
    }

    fn browse_prefix(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t("ui.wine.select_prefix")),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Some(path) = rx
                .await
                .ok()
                .and_then(Result::ok)
                .flatten()
                .and_then(|paths: Vec<PathBuf>| paths.into_iter().next())
            else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                if path == this.effective_default() {
                    this.clear_prefix(window, cx);
                } else {
                    this.set_prefix(&path, window, cx);
                }
            });
        })
        .detach();
    }

    fn render_prefix_action(
        &self,
        has_custom: bool,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let is_shared = self.shared_default.is_some();
        let existing = self.prefix_choices.clone().unwrap_or_default();
        if !is_shared && !has_custom && existing.is_empty() {
            return Button::new("wine-choice-browse-prefix")
                .outline()
                .rounded_full()
                .icon(IconName::FolderOpen)
                .label(t("ui.wine.browse"))
                .on_click(cx.listener(|this, _, window, cx| this.browse_prefix(window, cx)))
                .into_any_element();
        }
        let view = cx.entity().downgrade();
        let shared = self.shared_default.clone();
        let per_game = self.per_game_prefix.clone();
        let effective = self.effective_default().to_path_buf();
        let current_raw = self.prefix.read(cx).value().trim().to_string();
        let current_expanded =
            (!current_raw.is_empty()).then(|| irori_core::paths::expand_home(&current_raw));

        Button::new("wine-choice-prefix-menu")
            .outline()
            .rounded_full()
            .label(t("ui.wine.change"))
            .icon(IconName::ChevronDown)
            .dropdown_menu(move |mut menu, window, _| {
                menu = menu.scrollable(true).max_h(window.rem_size() * 24.);
                let mut had_section = false;

                if let Some(ref shared_path) = shared {
                    let shared_name = folder_basename(shared_path);
                    let per_game_name = folder_basename(&per_game);
                    let v_shared = view.clone();
                    let v_iso = view.clone();
                    let iso_path = per_game.clone();
                    let is_iso_checked = current_expanded.as_deref() == Some(per_game.as_path());
                    menu = menu
                        .item(
                            PopupMenuItem::new(t_args(
                                "ui.wine.use_shared_default",
                                &[("folder", &shared_name)],
                            ))
                            .checked(!has_custom)
                            .on_click(move |_, window, cx| {
                                if let Err(e) = v_shared.update(cx, |this, cx| {
                                    this.clear_prefix(window, cx);
                                    cx.notify();
                                }) {
                                    tracing::debug!("wine choice dropped on clear prefix: {e:#}");
                                }
                            }),
                        )
                        .item(
                            PopupMenuItem::new(t_args(
                                "ui.wine.use_per_game_prefix",
                                &[("name", &per_game_name)],
                            ))
                            .checked(is_iso_checked)
                            .on_click(move |_, window, cx| {
                                let p = iso_path.clone();
                                if let Err(e) = v_iso.update(cx, |this, cx| {
                                    this.set_prefix(&p, window, cx);
                                    cx.notify();
                                }) {
                                    tracing::debug!("wine choice dropped on isolate prefix: {e:#}");
                                }
                            }),
                        );
                    had_section = true;
                } else if has_custom {
                    let per_game_name = folder_basename(&per_game);
                    let v_iso = view.clone();
                    menu = menu.item(
                        PopupMenuItem::new(t_args(
                            "ui.wine.use_per_game_prefix",
                            &[("name", &per_game_name)],
                        ))
                        .on_click(move |_, window, cx| {
                            if let Err(e) = v_iso.update(cx, |this, cx| {
                                this.clear_prefix(window, cx);
                                cx.notify();
                            }) {
                                tracing::debug!("wine choice dropped on reset prefix: {e:#}");
                            }
                        }),
                    );
                    had_section = true;
                }

                if !existing.is_empty() {
                    if had_section {
                        menu = menu.separator();
                    }
                    menu = menu.label(t("ui.wine.existing_prefixes"));
                    for choice in &existing {
                        let path_str = choice.path.to_string_lossy().into_owned();
                        let display = choice.name.as_deref().unwrap_or(&path_str);
                        let label: SharedString = match choice.games.as_slice() {
                            [] => display.to_string().into(),
                            games => t_args(
                                "ui.wine.prefix_used_by",
                                &[("path", display), ("games", &games.join(", "))],
                            ),
                        };
                        let v_pick = view.clone();
                        let picked = choice.path.clone();
                        let eff = effective.clone();
                        menu =
                            menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                                let p = picked.clone();
                                let eff = eff.clone();
                                if let Err(e) = v_pick.update(cx, |this, cx| {
                                    if p == eff {
                                        this.clear_prefix(window, cx);
                                    } else {
                                        this.set_prefix(&p, window, cx);
                                    }
                                    cx.notify();
                                }) {
                                    tracing::debug!("wine choice dropped on pick prefix: {e:#}");
                                }
                            }));
                    }
                    had_section = true;
                }

                if had_section {
                    menu = menu.separator();
                }
                let v_browse = view.clone();
                menu.item(
                    PopupMenuItem::new(t("ui.wine.browse_folder"))
                        .icon(IconName::FolderOpen)
                        .on_click(move |_, window, cx| {
                            if let Err(e) =
                                v_browse.update(cx, |this, cx| this.browse_prefix(window, cx))
                            {
                                tracing::debug!("wine choice dropped on browse prefix: {e:#}");
                            }
                        }),
                )
            })
            .into_any_element()
    }
}

impl Render for WineChoice {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = UiColors::of(cx);
        let muted = c.muted;
        let label = |text: SharedString| div().text_sm().font_semibold().child(text);
        let none_found = self.wines.as_ref().is_some_and(Vec::is_empty);
        let has_custom = self.has_custom_prefix(cx);
        let is_shared = self.shared_default.is_some();
        let help_text = if has_custom {
            t("ui.wine.prefix_help_custom")
        } else if is_shared {
            t("ui.wine.prefix_help_shared")
        } else {
            t("ui.wine.prefix_help_per_game")
        };

        let prefix_shell = h_flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .pl_3()
            .pr_1p5()
            .rounded_full()
            .bg(c.secondary.opacity(0.6))
            .border_1()
            .border_color(c.hairline)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Input::new(&self.prefix).appearance(false)),
            )
            .when(has_custom, |row| {
                row.child(
                    Button::new("wine-choice-clear-prefix")
                        .ghost()
                        .xsmall()
                        .rounded_full()
                        .icon(IconName::X)
                        .tooltip(t("ui.wine.reset_prefix"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.clear_prefix(window, cx);
                            cx.notify();
                        })),
                )
            });

        v_flex()
            .w_full()
            .min_w_0()
            .gap_3()
            .child(
                v_flex()
                    .gap_1()
                    .child(label(t("ui.wine.build")))
                    .map(|col| match &self.wines {
                        None => col.child(
                            h_flex()
                                .gap_2()
                                .text_sm()
                                .text_color(muted)
                                .child(Spinner::new().small())
                                .child(div().min_w_0().child(t("ui.wine.looking"))),
                        ),
                        Some(_) => col.child(Select::new(&self.select)),
                    })
                    .when(none_found, |col| {
                        col.child(Alert::warning("wine-choice-none", t("ui.wine.none")))
                            .child(
                                h_flex().child(
                                    Button::new("wine-choice-manager")
                                        .small()
                                        .outline()
                                        .label(t("ui.wine.open_manager"))
                                        .on_click(|_, window, cx| {
                                            window.close_dialog(cx);
                                            window.close_sheet(cx);
                                            navigate(Route::WineManager, cx);
                                        }),
                                ),
                            )
                    }),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(label(t("ui.wine.prefix")))
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .gap_2()
                            .child(prefix_shell)
                            .child(self.render_prefix_action(has_custom, cx)),
                    )
                    .child(div().text_xs().text_color(muted).child(help_text)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wine(bin: &str) -> WineInstallation {
        WineInstallation {
            bin: bin.into(),
            name: bin.into(),
            ..Default::default()
        }
    }

    fn keys(changes: &[SettingChange]) -> Vec<(&str, bool)> {
        changes.iter().map(|(k, v)| (*k, v.is_some())).collect()
    }

    #[test]
    fn default_and_the_default_prefix_write_nothing() {
        let setup = WineSetup::default();
        assert!(setup.changes(None, None, Path::new("/p/Game")).is_empty());
        let same = WineSetup {
            wine: None,
            prefix: "/p/Game".into(),
        };
        assert!(same.changes(None, None, Path::new("/p/Game")).is_empty());
    }

    #[test]
    fn a_picked_build_and_prefix_are_written() {
        let setup = WineSetup {
            wine: Some(wine("/w/proton")),
            prefix: "/elsewhere".into(),
        };
        let changes = setup.changes(None, None, Path::new("/p/Game"));
        assert_eq!(
            keys(&changes),
            [("wineVersion", true), ("winePrefix", true)]
        );
        assert_eq!(
            changes[1].1,
            Some(serde_json::Value::String("/elsewhere".into()))
        );
        // The same pins again write nothing.
        assert!(
            setup
                .changes(
                    Some(&wine("/w/proton")),
                    Some("/elsewhere"),
                    Path::new("/p/Game")
                )
                .is_empty()
        );
    }

    #[test]
    fn going_back_to_default_resets_the_pins() {
        let setup = WineSetup::default();
        let changes = setup.changes(Some(&wine("/w/a")), Some("/x"), Path::new("/p/Game"));
        assert_eq!(
            keys(&changes),
            [("wineVersion", false), ("winePrefix", false)]
        );
    }

    #[test]
    fn another_build_replaces_the_pinned_one() {
        let setup = WineSetup {
            wine: Some(wine("/w/b")),
            prefix: String::new(),
        };
        let changes = setup.changes(Some(&wine("/w/a")), None, Path::new("/p/Game"));
        assert_eq!(keys(&changes), [("wineVersion", true)]);
    }

    #[test]
    fn shared_default_prefix_writes_no_override_unless_isolated() {
        let shared = Path::new("/p/Default");
        let blank = WineSetup::default();
        assert!(blank.changes(None, None, shared).is_empty());

        let same_as_shared = WineSetup {
            wine: None,
            prefix: "/p/Default".into(),
        };
        assert!(same_as_shared.changes(None, None, shared).is_empty());

        let isolated = WineSetup {
            wine: None,
            prefix: "/p/Hollow Knight".into(),
        };
        let changes = isolated.changes(None, None, shared);
        assert_eq!(keys(&changes), [("winePrefix", true)]);
        assert_eq!(
            changes[0].1,
            Some(serde_json::Value::String("/p/Hollow Knight".into()))
        );
    }
}
