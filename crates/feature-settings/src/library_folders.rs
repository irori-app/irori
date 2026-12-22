//! "Library folders" panel of General → Folders (`iroriLibraryFolders`):
//! named folders games install into beside the default install folder.

use std::path::PathBuf;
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
    AnyElement, App, ClickEvent, Context, ElementId, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, PathPromptOptions, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, div, rems,
};
use irori_core::GameInfo;
use irori_core::settings::{LibraryFolder, folder_name, library_folder_of, same_folder};
use irori_ui::components::divided_stack;
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;
use irori_ui::{backend, library_folders, models};

use crate::user_actions::make_input;
use crate::widgets::{CAPSULE_RADIUS, capsule_input_shell};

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

fn folder_btn(
    id: SharedString,
    outline: bool,
    icon: IconName,
    label: Option<SharedString>,
    tip: Option<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Button {
    let sel = id.clone();
    Button::new(ElementId::Name(id))
        .debug_selector(move || sel.to_string())
        .small()
        .rounded(CAPSULE_RADIUS)
        .icon(icon)
        .when(outline, |b| b.outline())
        .when(!outline, |b| b.ghost())
        .when_some(label, Button::label)
        .when_some(tip, |b, t| b.tooltip(t.clone()).accessibility_label(t))
        .on_click(on_click)
}

pub(crate) struct LibraryFoldersPanel {
    name: Entity<InputState>,
    folders: Vec<LibraryFolder>,
    games: Vec<Vec<Arc<GameInfo>>>,
    free_bytes: Vec<Option<u64>>,
    free_paths_key: Vec<String>,
    _subscriptions: Vec<Subscription>,
}

impl LibraryFoldersPanel {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = make_input(
            String::new(),
            t("settings.library_folders.name_placeholder"),
            window,
            cx,
        );
        let (settings, library) = {
            let m = models(cx);
            (m.settings.clone(), m.library.clone())
        };
        let mut this = Self {
            _subscriptions: vec![
                cx.observe(&settings, |this, _, cx| this.refresh(cx)),
                cx.observe(&library, |this, _, cx| this.refresh(cx)),
                cx.subscribe_in(&name, window, |this, _, ev: &InputEvent, w, cx| {
                    if matches!(ev, InputEvent::PressEnter { .. }) {
                        this.pick_folder(w, cx);
                    }
                }),
            ],
            name,
            folders: Vec::new(),
            games: Vec::new(),
            free_bytes: Vec::new(),
            free_paths_key: Vec::new(),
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
                        let t = p.trim();
                        (!t.is_empty()).then(|| {
                            irori_services::scripts::free_space(&irori_core::paths::expand_home(t))
                        })?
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

    fn pick_directory(
        &mut self,
        prompt: SharedString,
        on_pick: impl FnOnce(&mut Self, PathBuf, &mut Window, &mut Context<Self>) + 'static,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(prompt),
        });
        cx.spawn_in(w, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = this.update_in(cx, |this, w, cx| on_pick(this, path, w, cx));
            }
        })
        .detach();
    }

    fn pick_folder(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.pick_directory(
            t("settings.library_folders.add"),
            |this, path, w, cx| this.add(&path.to_string_lossy(), w, cx),
            w,
            cx,
        );
    }

    fn add(&mut self, path: &str, w: &mut Window, cx: &mut Context<Self>) {
        let (name, b) = (self.name.read(cx).value().to_string(), backend(cx));
        let app = b.settings.app();
        let Some(list) = with_folder(&app.default_install_path, &app.library_folders, &name, path)
        else {
            w.push_notification(
                Notification::warning(t("settings.library_folders.already")),
                cx,
            );
            return;
        };
        b.settings.update_app(|a| a.library_folders = list);
        self.name.update(cx, |s, cx| s.set_value("", w, cx));
    }

    fn render_row(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let folder = self.folders[ix].clone();
        let games = self.games.get(ix).cloned().unwrap_or_default();
        let (count, c) = (games.len(), UiColors::of(cx));
        let count_key = if count == 1 {
            "settings.library_folders.games_one"
        } else {
            "settings.library_folders.games_other"
        };
        let counted = t_args(count_key, &[("count", &count.to_string())]);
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
                                move |_, w, cx| {
                                    let ids = library_folders::movable(&games, &target, cx);
                                    library_folders::confirm_move(ids, target.clone(), w, cx);
                                },
                            ),
                        );
                    }
                    menu
                })
        });
        let has_path = !folder.path.trim().is_empty();
        let open_path = folder.path.clone();
        let open_folder = folder_btn(
            format!("library-folder-open-{ix}").into(),
            false,
            IconName::ExternalLink,
            None,
            Some(t("settings.action.open_folder")),
            move |_, w, cx| crate::form::open_existing_directory(&open_path, w, cx),
        )
        .disabled(!has_path);
        let (change_default, remove_btn) = (
            folder.is_default().then(|| {
                folder_btn(
                    "library-folder-change-default".into(),
                    true,
                    IconName::FolderOpen,
                    Some(t("settings.library_folders.change")),
                    None,
                    cx.listener(|this, _, w, cx| {
                        this.pick_directory(
                            t("settings.picker.select_folder"),
                            |_, path, _, cx| {
                                let next = path.to_string_lossy().to_string();
                                backend(cx)
                                    .settings
                                    .update_app(|a| a.default_install_path = next);
                            },
                            w,
                            cx,
                        );
                    }),
                )
            }),
            (!folder.is_default()).then(|| {
                let path = folder.path.clone();
                folder_btn(
                    format!("library-folder-remove-{ix}").into(),
                    false,
                    IconName::Trash,
                    None,
                    Some(t("settings.library_folders.remove")),
                    cx.listener(move |_, _, _, cx| {
                        let path = path.clone();
                        backend(cx).settings.update_app(|a| {
                            a.library_folders.retain(|f| !same_folder(&f.path, &path))
                        });
                    }),
                )
            }),
        );
        let (mono, display_path, full_path) = (
            cx.theme().mono_font_family.clone(),
            shorten_home(&folder.path),
            SharedString::from(folder.path.clone()),
        );
        h_flex()
            .w_full()
            .min_w_0()
            .flex_wrap()
            .py_2()
            .gap_x_3()
            .gap_y_2()
            .items_center()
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
                            .font_family(mono)
                            .text_color(c.muted)
                            .truncate()
                            .when(has_path, |d| {
                                d.tooltip(move |w, cx| {
                                    irori_ui::tooltip::plain(full_path.clone(), w, cx)
                                })
                            })
                            .child(display_path),
                    )
                    .child(div().text_xs().text_color(c.muted).child(meta)),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .flex_wrap()
                    .items_center()
                    .gap_1p5()
                    .child(open_folder)
                    .children(change_default)
                    .children(move_to)
                    .children(remove_btn),
            )
            .into_any_element()
    }
}

impl Render for LibraryFoldersPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = (0..self.folders.len())
            .map(|ix| self.render_row(ix, cx))
            .collect();
        let c = UiColors::of(cx);
        v_flex()
            .w_full()
            .min_w_0()
            .child(divided_stack(rows, cx))
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .pt_2p5()
                    .mt_1()
                    .gap_2()
                    .items_center()
                    .border_t_1()
                    .border_color(c.hairline)
                    .child(
                        capsule_input_shell(cx)
                            .flex_1()
                            .min_w(rems(9.))
                            .child(Input::new(&self.name).appearance(false)),
                    )
                    .child(folder_btn(
                        "library-folder-add".into(),
                        true,
                        IconName::FolderPlus,
                        Some(t("settings.library_folders.add")),
                        None,
                        cx.listener(|this, _, w, cx| this.pick_folder(w, cx)),
                    )),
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
