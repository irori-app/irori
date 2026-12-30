//! A Windows file opened with Irori from the file manager (a double-clicked
//! `.exe`, `.msi`, `.bat`, `.cmd` or `.reg`), or a link of another program's
//! scheme pointed at Irori (`ddnet:…`): ask which Wine prefix opens it, then
//! open it there.

use std::path::{Path, PathBuf};

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::radio::Radio;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Entity, IntoElement, ParentElement, Render, SharedString, Styled,
    Subscription, Window, div, rems,
};
use irori_services::prefixes::PrefixEntry;
use irori_services_prefixes::PrefixServiceExt as _;
use irori_ui::components::{CapsuleBtn, inline_empty_state};
use irori_ui::theme::UiColors;
use irori_ui::{
    backend,
    i18n::{t, t_args},
};

use crate::ops::{notify_error, notify_success, open_entity_modal};

/// Ask which Wine prefix opens `file`, then open it there.
pub fn open_windows_file_dialog(file: PathBuf, window: &mut Window, cx: &mut gpui_kit::App) {
    open_picker(Opened::File(file), window, cx);
}

/// Ask which Wine prefix opens the link `uri` (a scheme another program
/// registered there), then open it there.
pub fn open_windows_uri_dialog(uri: String, window: &mut Window, cx: &mut gpui_kit::App) {
    open_picker(Opened::Uri(uri), window, cx);
}

fn open_picker(opened: Opened, window: &mut Window, cx: &mut gpui_kit::App) {
    let title = match &opened {
        Opened::File(_) => t("game.windows_file.title"),
        Opened::Uri(_) => t("game.windows_file.uri_title"),
    };
    let picker = cx.new(|cx| WindowsFilePicker::new(opened, window, cx));
    open_entity_modal(title, 32.0, picker, window, cx);
}

/// What the picker opens in the chosen Wine prefix.
#[derive(Clone)]
enum Opened {
    File(PathBuf),
    Uri(String),
}

impl Opened {
    /// How the picker and its notices name it: a file by its name, a link
    /// as it is (the user should see what a page or program handed over),
    /// shortened past [`LINK_SHOWN_CHARS`].
    fn name(&self) -> String {
        match self {
            Opened::File(file) => file
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| file.display().to_string()),
            Opened::Uri(uri) => shown_link(uri),
        }
    }
}

/// Characters of a link the picker shows; links may run to thousands.
const LINK_SHOWN_CHARS: usize = 160;

fn shown_link(uri: &str) -> String {
    match uri.char_indices().nth(LINK_SHOWN_CHARS) {
        Some((end, _)) => format!("{}…", uri.get(..end).unwrap_or(uri)),
        None => uri.to_string(),
    }
}

struct WindowsFilePicker {
    opened: Opened,
    /// Wine prefixes Irori knows about, recently played games first.
    prefixes: Vec<PrefixEntry>,
    /// Indices into `prefixes` that match the search.
    shown: Vec<usize>,
    chosen: Option<PathBuf>,
    query: Entity<InputState>,
    home: Option<PathBuf>,
    loading: bool,
    starting: bool,
    load_gen: u64,
    _subscriptions: Vec<Subscription>,
}

impl WindowsFilePicker {
    fn new(opened: Opened, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let query =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("game.windows_file.search")));
        let models = irori_ui::models(cx).clone();
        let subscriptions = vec![
            cx.subscribe_in(
                &query,
                window,
                |this: &mut Self, _, event, window, cx| match event {
                    InputEvent::Change => {
                        this.filter(cx);
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => this.open(window, cx),
                    _ => {}
                },
            ),
            cx.observe_in(&models.library, window, |this, _, window, cx| {
                this.reload(window, cx);
            }),
            cx.observe_in(&models.settings, window, |this, _, window, cx| {
                this.reload(window, cx);
            }),
        ];
        let mut picker = Self {
            opened,
            prefixes: Vec::new(),
            shown: Vec::new(),
            chosen: None,
            query,
            home: Some(irori_runtime::locations::home()).filter(|p| p != Path::new("/")),
            loading: true,
            starting: false,
            load_gen: 0,
            _subscriptions: subscriptions,
        };
        picker.reload(window, cx);
        picker
    }

    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.load_gen = self.load_gen.wrapping_add(1);
        let generation = self.load_gen;
        if self.prefixes.is_empty() {
            self.loading = true;
            cx.notify();
        }
        let b = backend(cx);
        let task = irori_ui::state::run_infallible(cx, async move {
            let recent = b.userdata.snapshot().recent.clone();
            let mut list = b.windows_file_prefixes().await;
            sort_prefixes(&mut list, &recent);
            list
        });
        cx.spawn_in(window, async move |this, cx| {
            let list = task.await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                if this.load_gen != generation {
                    return;
                }
                this.loading = false;
                this.prefixes = list;
                this.filter(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn filter(&mut self, cx: &mut Context<Self>) {
        let needle = self.query.read(cx).value().trim().to_lowercase();
        self.shown = filter_prefix_indices(&self.prefixes, &needle);
        // Keep the choice visible: a hidden prefix would open unseen.
        let visible = |path: &PathBuf| {
            self.shown
                .iter()
                .filter_map(|&ix| self.prefixes.get(ix))
                .any(|p| p.path == *path)
        };
        if !self.chosen.as_ref().is_some_and(visible) {
            self.chosen = self
                .shown
                .first()
                .and_then(|&ix| self.prefixes.get(ix))
                .map(|p| p.path.clone());
        }
    }

    fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.chosen.clone().filter(|_| !self.starting) else {
            return;
        };
        let label = self
            .prefixes
            .iter()
            .find(|p| p.path == path)
            .map(primary_label)
            .unwrap_or_else(|| path.display().to_string());
        self.starting = true;
        cx.notify();
        let b = backend(cx);
        let opened = self.opened.clone();
        let task = irori_ui::run(cx, async move {
            match &opened {
                Opened::File(file) => b.open_windows_file_in_prefix(&path, file).await,
                Opened::Uri(uri) => b.open_windows_uri_in_prefix(&path, uri).await,
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.starting = false;
                let name = this.opened.name();
                let is_uri = matches!(this.opened, Opened::Uri(_));
                match result {
                    Ok(()) => {
                        window.close_dialog(cx);
                        let message = if is_uri {
                            t_args(
                                "game.windows_file.uri_started",
                                &[("link", &name), ("prefix", &label)],
                            )
                        } else {
                            t_args(
                                "game.windows_file.started",
                                &[("file", &name), ("prefix", &label)],
                            )
                        };
                        notify_success(message, window, cx);
                    }
                    Err(e) => {
                        let heading = if is_uri {
                            t_args("game.windows_file.uri_failed", &[("link", &name)])
                        } else {
                            t_args("game.ops.run_failed", &[("path", &name)])
                        };
                        notify_error(heading, &e, window, cx)
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

/// Height of one prefix row in the picker, in rems (title + muted subtitle).
const PREFIX_ROW_REMS: f32 = 3.25;

impl Render for WindowsFilePicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = UiColors::of(cx);
        let starting = self.starting;
        let stores_ready = backend(cx).stores_ready();
        let waiting = (self.loading || !stores_ready) && self.prefixes.is_empty();
        let row_h = window.rem_size() * PREFIX_ROW_REMS;
        let count = self.shown.len();
        let sizes = std::rc::Rc::new(vec![gpui_kit::size(gpui_kit::px(0.), row_h); count]);
        let list = gpui_kit::component::v_virtual_list(
            cx.entity(),
            "windows-file-prefixes",
            sizes,
            move |this: &mut Self, range: std::ops::Range<usize>, _, cx| {
                range
                    .filter_map(|row| {
                        let ix = *this.shown.get(row)?;
                        let entry = this.prefixes.get(ix)?;
                        let path = entry.path.clone();
                        let checked = this.chosen.as_ref() == Some(&path);
                        let primary: SharedString = primary_label(entry).into();
                        let subtitle = subtitle_label(entry, this.home.as_deref());
                        Some(
                            div()
                                .h(rems(PREFIX_ROW_REMS))
                                .flex()
                                .items_center()
                                .min_w_0()
                                .child(
                                    Radio::new(("windows-file-prefix", ix))
                                        .w_full()
                                        .accessibility_label(primary.clone())
                                        .checked(checked)
                                        .disabled(starting)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.chosen = Some(path.clone());
                                            cx.notify();
                                        }))
                                        .child(
                                            v_flex()
                                                .w_full()
                                                .min_w_0()
                                                .child(
                                                    div()
                                                        .w_full()
                                                        .min_w_0()
                                                        .truncate()
                                                        .child(primary),
                                                )
                                                .when_some(subtitle, |col, sub| {
                                                    col.child(
                                                        div()
                                                            .w_full()
                                                            .min_w_0()
                                                            .truncate()
                                                            .text_xs()
                                                            .text_color(colors.muted)
                                                            .child(sub),
                                                    )
                                                }),
                                        ),
                                )
                                .into_any_element(),
                        )
                    })
                    .collect()
            },
        )
        .w_full()
        .h(rems(PREFIX_ROW_REMS * count.clamp(1, 6) as f32));
        let is_uri = matches!(self.opened, Opened::Uri(_));
        let loading_row = |small: bool| {
            h_flex()
                .gap_2()
                .items_center()
                .text_color(colors.muted)
                .when(small, |r| r.text_xs())
                .when(!small, |r| r.py_3().text_sm())
                .child(Spinner::new().small())
                .child(t("game.windows_file.loading"))
        };
        let body = if waiting {
            loading_row(false).into_any_element()
        } else if self.prefixes.is_empty() {
            inline_empty_state(
                IconName::Info,
                if is_uri {
                    t("game.windows_file.uri_no_games")
                } else {
                    t("game.windows_file.no_games")
                },
                None,
                cx,
            )
            .into_any_element()
        } else if self.shown.is_empty() {
            inline_empty_state(
                IconName::Search,
                t("game.windows_file.no_matches"),
                None,
                cx,
            )
            .into_any_element()
        } else {
            list.into_any_element()
        };
        v_flex()
            .gap_3()
            .child(
                div()
                    .min_w_0()
                    .text_sm()
                    .text_color(colors.muted)
                    .child(match &self.opened {
                        Opened::File(_) => {
                            t_args("game.windows_file.body", &[("file", &self.opened.name())])
                        }
                        Opened::Uri(_) => t_args(
                            "game.windows_file.uri_body",
                            &[("link", &self.opened.name())],
                        ),
                    }),
            )
            .when(!self.prefixes.is_empty(), |col| {
                col.child(Input::new(&self.query).prefix(Icon::new(IconName::Search).small()))
            })
            .child(body)
            .when(!stores_ready && !self.prefixes.is_empty(), |col| {
                col.child(loading_row(true))
            })
            .child(h_flex().justify_end().child(CapsuleBtn {
                icon: Some(IconName::Play),
                loading: starting,
                disabled: starting || self.chosen.is_none(),
                on_click: Some(Box::new(
                    cx.listener(|this, _, window, cx| this.open(window, cx)),
                )),
                ..CapsuleBtn::primary("windows-file-open", t("game.windows_file.open"))
            }))
    }
}

fn join_game_titles(entry: &PrefixEntry) -> String {
    entry
        .games
        .iter()
        .map(|(_, title)| title.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

/// Primary label for one prefix row: the installed game titles when games own
/// the prefix directly, else the prefix folder name (for launchers, the global
/// default, former-game prefixes, and standalone folders).
fn primary_label(entry: &PrefixEntry) -> String {
    if !entry.games.is_empty() && !entry.is_launcher && !entry.is_default {
        join_game_titles(entry)
    } else {
        entry.name()
    }
}

/// Secondary muted line for one prefix row.
fn subtitle_label(entry: &PrefixEntry, home: Option<&Path>) -> Option<SharedString> {
    if !entry.games.is_empty() && (entry.is_launcher || entry.is_default) {
        Some(join_game_titles(entry).into())
    } else if !entry.games.is_empty() {
        Some(irori_core::paths::shorten_home_with(&entry.path, home).into())
    } else if entry.is_launcher {
        Some(t("game.windows_file.launcher_prefix"))
    } else if entry.is_default {
        Some(t("game.windows_file.default_prefix"))
    } else if !entry.former.is_empty() {
        Some(t_args(
            "game.windows_file.former",
            &[("games", &entry.former.join(", "))],
        ))
    } else {
        Some(irori_core::paths::shorten_home_with(&entry.path, home).into())
    }
}

/// Sort prefixes with the default Wine prefix first, then recently played
/// games, then installed-game prefixes, then launcher/former prefixes, then
/// standalone folders.
fn sort_prefixes(list: &mut [PrefixEntry], recent: &[String]) {
    irori_core::util::sort_by_cached_key(list, |entry| {
        let not_default = !entry.is_default;
        let recent_rank = entry
            .games
            .iter()
            .filter_map(|(id, _)| {
                let key = id.key();
                recent.iter().position(|k| *k == key)
            })
            .min()
            .unwrap_or(usize::MAX);
        let category = if !entry.games.is_empty() {
            0u8
        } else if entry.is_launcher || entry.is_default || !entry.former.is_empty() {
            1
        } else {
            2
        };
        (
            not_default,
            recent_rank,
            category,
            primary_label(entry).to_lowercase(),
            entry.path.clone(),
        )
    });
}

fn filter_prefix_indices(prefixes: &[PrefixEntry], needle: &str) -> Vec<usize> {
    prefixes
        .iter()
        .enumerate()
        .filter(|(_, entry)| matches_query(entry, needle))
        .map(|(ix, _)| ix)
        .collect()
}

fn matches_query(entry: &PrefixEntry, needle: &str) -> bool {
    needle.is_empty()
        || entry.name().to_lowercase().contains(needle)
        || entry.path.to_string_lossy().to_lowercase().contains(needle)
        || (entry.is_default
            && t("game.windows_file.default_prefix")
                .to_lowercase()
                .contains(needle))
        || (entry.is_launcher
            && t("game.windows_file.launcher_prefix")
                .to_lowercase()
                .contains(needle))
        || entry
            .games
            .iter()
            .any(|(_, title)| title.to_lowercase().contains(needle))
        || entry
            .former
            .iter()
            .any(|title| title.to_lowercase().contains(needle))
}

#[cfg(test)]
#[path = "windows_file_tests.rs"]
mod tests;
