//! "Library folders" panel of General → Folders (`iroriLibraryFolders`):
//! named folders games install into beside the default install folder (a
//! second drive, an SD card). Each row says how many installed games the
//! folder holds and moves them all into another folder; a named folder
//! leaves the list (its games stay where they are). The install sheet and
//! the library's selection bar offer the same folders.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, ElementId, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, PathPromptOptions, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, div, rems,
};
use irori_core::GameInfo;
use irori_core::settings::{LibraryFolder, folder_name, library_folder_of, same_folder};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, library_folders, models};

use crate::widgets::{CAPSULE_RADIUS, capsule_input_shell, plain_tooltip};

/// Shorten a leading `$HOME` directory prefix to `~` without filesystem I/O.
fn shorten_home(path: &str) -> String {
    static HOME: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    let home = HOME
        .get_or_init(|| {
            std::env::var("HOME")
                .or_else(|_| std::env::var("USERPROFILE"))
                .ok()
                .map(|s| s.trim_end_matches(['/', '\\']).to_string())
                .filter(|s| !s.is_empty())
        })
        .as_deref();
    shorten_home_with(path, home)
}

fn shorten_home_with(path: &str, home: Option<&str>) -> String {
    if let Some(h) = home
        && let Some(rest) = path.strip_prefix(h)
        && (rest.is_empty() || rest.starts_with('/') || rest.starts_with('\\'))
    {
        return format!("~{rest}");
    }
    path.to_string()
}

/// The installed games Irori moves, by the library folder holding them.
pub(crate) fn games_by_folder(
    folders: &[LibraryFolder],
    games: impl Iterator<Item = Arc<GameInfo>>,
) -> Vec<Vec<Arc<GameInfo>>> {
    let mut out = vec![Vec::new(); folders.len()];
    for game in games {
        if !game.is_installed || !game.id().runner.manages_installs() {
            continue;
        }
        if let Some(ix) = game
            .install_path()
            .and_then(|p| library_folder_of(folders, &p))
        {
            out[ix].push(game);
        }
    }
    out
}

/// The list with `folder` added, unless that folder is listed already (or
/// is the default one). An empty name becomes the folder's own name.
pub(crate) fn with_folder(
    default_path: &str,
    list: &[LibraryFolder],
    name: &str,
    path: &str,
) -> Option<Vec<LibraryFolder>> {
    if same_folder(default_path, path) || list.iter().any(|f| same_folder(&f.path, path)) {
        return None;
    }
    let name = match name.trim() {
        "" => folder_name(path),
        name => name.to_string(),
    };
    let mut list = list.to_vec();
    list.push(LibraryFolder {
        name,
        path: path.to_string(),
    });
    Some(list)
}

pub(crate) struct LibraryFoldersPanel {
    name: Entity<InputState>,
    folders: Vec<LibraryFolder>,
    /// Installed games of each folder, worked out when the library or the
    /// settings change, never per frame.
    games: Vec<Vec<Arc<GameInfo>>>,
    /// Free disk bytes for each folder, read off the UI thread and cached by
    /// configured folder path list.
    free_bytes: Vec<Option<u64>>,
    free_paths_key: Vec<String>,
    _subscriptions: Vec<Subscription>,
}

impl LibraryFoldersPanel {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t("settings.library_folders.name_placeholder"))
        });
        let (settings, library) = {
            let m = models(cx);
            (m.settings.clone(), m.library.clone())
        };
        let subscriptions = vec![
            cx.observe(&settings, |this, _, cx| this.refresh(cx)),
            cx.observe(&library, |this, _, cx| this.refresh(cx)),
            cx.subscribe_in(&name, window, |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.pick_folder(window, cx);
                }
            }),
        ];
        let mut this = Self {
            name,
            folders: Vec::new(),
            games: Vec::new(),
            free_bytes: Vec::new(),
            free_paths_key: Vec::new(),
            _subscriptions: subscriptions,
        };
        this.refresh(cx);
        this
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let folders = models(cx).settings.read(cx).app.library_folders();
        let snapshot = models(cx).library.read(cx).snapshot.clone();
        self.games = games_by_folder(&folders, snapshot.all_games().cloned());
        self.folders = folders;
        self.sync_free_space(cx);
        cx.notify();
    }

    fn sync_free_space(&mut self, cx: &mut Context<Self>) {
        let paths: Vec<String> = self.folders.iter().map(|f| f.path.clone()).collect();
        if paths == self.free_paths_key {
            return;
        }
        self.free_paths_key = paths.clone();
        self.free_bytes = vec![None; paths.len()];
        let query_paths = paths.clone();
        let task = irori_ui::run(cx, async move {
            Ok(irori_core::task::spawn_blocking(move || {
                query_paths
                    .into_iter()
                    .map(|p| {
                        let trimmed = p.trim();
                        if trimmed.is_empty() {
                            None
                        } else {
                            let expanded = irori_core::paths::expand_home(trimmed);
                            irori_services::scripts::free_space(&expanded)
                        }
                    })
                    .collect::<Vec<_>>()
            })
            .await?)
        });
        cx.spawn(async move |this, cx| {
            if let Ok(spaces) = task.await {
                let _ = this.update(cx, |this, cx| {
                    if this.free_paths_key == paths {
                        this.free_bytes = spaces;
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    fn pick_default_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t("settings.picker.select_folder")),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update(cx, |_, cx| {
                let next = path.to_string_lossy().to_string();
                backend(cx)
                    .settings
                    .update_app(|a| a.default_install_path = next);
            });
        })
        .detach();
    }

    fn pick_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t("settings.library_folders.add")),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.add(&path.to_string_lossy(), window, cx)
            });
        })
        .detach();
    }

    fn add(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.name.read(cx).value().to_string();
        let b = backend(cx);
        let app = b.settings.app();
        let Some(list) = with_folder(&app.default_install_path, &app.library_folders, &name, path)
        else {
            window.push_notification(
                Notification::warning(t("settings.library_folders.already")),
                cx,
            );
            return;
        };
        b.settings.update_app(|a| a.library_folders = list);
        self.name.update(cx, |s, cx| s.set_value("", window, cx));
    }

    fn remove(&mut self, folder: &LibraryFolder, cx: &mut Context<Self>) {
        let path = folder.path.clone();
        backend(cx)
            .settings
            .update_app(|a| a.library_folders.retain(|f| !same_folder(&f.path, &path)));
    }

    fn render_row(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let folder = self.folders[ix].clone();
        let games = self.games.get(ix).cloned().unwrap_or_default();
        let count = games.len();
        let counted = t_args(
            if count == 1 {
                "settings.library_folders.games_one"
            } else {
                "settings.library_folders.games_other"
            },
            &[("count", &count.to_string())],
        );
        let meta = match self.free_bytes.get(ix).copied().flatten() {
            Some(bytes) => {
                let free = t_args(
                    "settings.library_folders.free_space",
                    &[("size", &irori_core::util::format_bytes(bytes))],
                );
                format!("{counted} · {free}").into()
            }
            None => counted,
        };
        let targets: Vec<LibraryFolder> = self
            .folders
            .iter()
            .enumerate()
            .filter(|(i, f)| *i != ix && !f.path.trim().is_empty())
            .map(|(_, f)| f.clone())
            .collect();
        let move_to = (!targets.is_empty()).then(|| {
            Button::new(ElementId::Name(format!("library-folder-move-{ix}").into()))
                .debug_selector(move || format!("library-folder-move-{ix}"))
                .small()
                .outline()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::FolderInput)
                .label(t("settings.library_folders.move_to"))
                .disabled(count == 0)
                .dropdown_menu(move |mut menu, _, _| {
                    for target in &targets {
                        let (games, target) = (games.clone(), target.clone());
                        menu = menu.item(
                            PopupMenuItem::new(library_folders::label(&target)).on_click(
                                move |_, window, cx| {
                                    let ids = library_folders::movable(&games, &target, cx);
                                    library_folders::confirm_move(ids, target.clone(), window, cx);
                                },
                            ),
                        );
                    }
                    menu
                })
        });
        let open_folder = Button::new(ElementId::Name(format!("library-folder-open-{ix}").into()))
            .debug_selector(move || format!("library-folder-open-{ix}"))
            .small()
            .ghost()
            .rounded(CAPSULE_RADIUS)
            .icon(IconName::ExternalLink)
            .tooltip(t("settings.action.open_folder"))
            .accessibility_label(t("settings.action.open_folder"))
            .disabled(folder.path.trim().is_empty())
            .on_click({
                let path = folder.path.clone();
                move |_, window, cx| crate::form::open_existing_directory(&path, window, cx)
            });
        let change_default = folder.is_default().then(|| {
            Button::new("library-folder-change-default")
                .debug_selector(|| "library-folder-change-default".into())
                .small()
                .outline()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::FolderOpen)
                .label(t("settings.library_folders.change"))
                .on_click(cx.listener(|this, _, window, cx| this.pick_default_folder(window, cx)))
        });
        let theme = cx.theme();
        let hairline = irori_ui::surface::hairline_color(cx);
        let display_path = shorten_home(&folder.path);
        let full_path: SharedString = folder.path.clone().into();
        let has_path = !folder.path.trim().is_empty();
        let actions = h_flex()
            .flex_shrink_0()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .child(open_folder)
            .children(change_default)
            .children(move_to)
            .when(!folder.is_default(), |row| {
                let folder = folder.clone();
                row.child(
                    Button::new(ElementId::Name(
                        format!("library-folder-remove-{ix}").into(),
                    ))
                    .ghost()
                    .small()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::Trash)
                    .tooltip(t("settings.library_folders.remove"))
                    .on_click(cx.listener(move |this, _, _, cx| this.remove(&folder, cx))),
                )
            });
        h_flex()
            .w_full()
            .min_w_0()
            .flex_wrap()
            .py_2()
            .gap_x_3()
            .gap_y_2()
            .items_center()
            .when(ix > 0, |row| row.border_t_1().border_color(hairline))
            .child(
                v_flex()
                    .flex_1()
                    .min_w(rems(10.))
                    .gap_0p5()
                    .child(
                        div()
                            .text_sm()
                            .font_medium()
                            .truncate()
                            .child(library_folders::label(&folder)),
                    )
                    .child(
                        div()
                            .id(ElementId::Name(format!("library-folder-path-{ix}").into()))
                            .min_w_0()
                            .text_xs()
                            .font_family(theme.mono_font_family.clone())
                            .text_color(theme.muted_foreground)
                            .truncate()
                            .when(has_path, |d| {
                                d.tooltip(move |window, cx| {
                                    plain_tooltip(full_path.clone(), window, cx)
                                })
                            })
                            .child(display_path),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(meta),
                    ),
            )
            .child(actions)
            .into_any_element()
    }
}

impl Render for LibraryFoldersPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows: Vec<AnyElement> = (0..self.folders.len())
            .map(|ix| self.render_row(ix, cx))
            .collect();
        let hairline = irori_ui::surface::hairline_color(cx);
        v_flex().w_full().min_w_0().children(rows).child(
            h_flex()
                .w_full()
                .min_w_0()
                .flex_wrap()
                .pt_2p5()
                .mt_1()
                .gap_2()
                .items_center()
                .border_t_1()
                .border_color(hairline)
                .child(
                    capsule_input_shell(cx)
                        .flex_1()
                        .min_w(rems(9.))
                        .child(Input::new(&self.name).appearance(false)),
                )
                .child(
                    Button::new("library-folder-add")
                        .outline()
                        .small()
                        .rounded(CAPSULE_RADIUS)
                        .icon(IconName::FolderPlus)
                        .label(t("settings.library_folders.add"))
                        .on_click(cx.listener(|this, _, window, cx| this.pick_folder(window, cx))),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use irori_core::{InstalledInfo, Runner};

    use super::*;

    fn installed(runner: Runner, app: &str, path: &str) -> Arc<GameInfo> {
        Arc::new(GameInfo {
            runner: Some(runner),
            app_name: app.into(),
            is_installed: true,
            install: Some(InstalledInfo {
                install_path: path.into(),
                ..Default::default()
            }),
            ..Default::default()
        })
    }

    #[test]
    fn adds_each_folder_once_and_names_unnamed_ones() {
        let list = with_folder("/games", &[], "", "/run/media/me/SD card/").unwrap();
        assert_eq!(list[0].name, "SD card");
        assert!(with_folder("/games", &list, "Again", "/run/media/me/SD card").is_none());
        assert!(with_folder("/games", &list, "Default", "/games/").is_none());
        let list = with_folder("/games", &list, " Big ", "/mnt/big").unwrap();
        assert_eq!(list[1].name, "Big");
    }

    #[test]
    fn counts_only_installed_games_irori_moves() {
        let folders = vec![
            LibraryFolder {
                name: String::new(),
                path: "/games".into(),
            },
            LibraryFolder {
                name: "SD".into(),
                path: "/sd".into(),
            },
        ];
        let mut not_installed = (*installed(Runner::Gog, "c", "/sd/C")).clone();
        not_installed.is_installed = false;
        let games = vec![
            installed(Runner::Gog, "a", "/games/GOG/A"),
            installed(Runner::Legendary, "b", "/sd/B"),
            Arc::new(not_installed),
            // Steam keeps its own folders.
            installed(Runner::Steam, "d", "/sd/D"),
            installed(Runner::Gog, "e", "/elsewhere/E"),
        ];
        let by = games_by_folder(&folders, games.into_iter());
        assert_eq!(by[0].len(), 1);
        assert_eq!(by[1].len(), 1);
        assert_eq!(&*by[1][0].app_name, "b");
    }

    #[test]
    fn shortens_home_prefix_without_touching_sibling_paths() {
        assert_eq!(
            shorten_home_with("/home/edward/Games/Irori", Some("/home/edward")),
            "~/Games/Irori"
        );
        assert_eq!(shorten_home_with("/home/edward", Some("/home/edward")), "~");
        assert_eq!(
            shorten_home_with("/home/edward2/Games", Some("/home/edward")),
            "/home/edward2/Games"
        );
        assert_eq!(
            shorten_home_with("/run/media/deck/SD", Some("/home/edward")),
            "/run/media/deck/SD"
        );
    }
}
