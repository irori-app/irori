//! "Add a folder": pick a folder, see the games in it (each with the program
//! that starts it), tick the ones to add, rename one, or start one with
//! another program of its folder. Games already in the library are marked
//! and left alone. Cover art comes from a desktop entry's own picture, or,
//! when the user leaves "Find cover art online" ticked, from Steam through
//! PCGamingWiki.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, Size, StyledExt as _, WindowExt as _,
    h_flex, v_flex, v_virtual_list,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ObjectFit, ParentElement as _, Pixels, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, StyledImage as _, Subscription, Window, div, px, rems, size,
};
use irori_core::GameId;
use irori_ui::components::{art_img, close_modal_button, modal_footer, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::emulation::RomEntry;
use irori_ui::store_ports::sideload::{FoundGame, FoundKind, SideloadApp, SideloadPlatform};
use irori_ui::theme::UiColors;

use super::{
    CapsuleBtnExt as _, ghost_btn, icon_btn, muted_sm, open_modal, pick_path, primary_btn,
};
use irori_ui::import_dialogs::{ArtKind, ArtPickerRequest, embed_art_picker};

const ROW_REMS: f32 = 3.85;

/// Either a PC program or an emulated console game discovered in a folder.
#[derive(Clone)]
enum ScannedItem {
    Pc(FoundGame),
    Rom(Box<RomEntry>),
}

impl ScannedItem {
    fn title(&self) -> &str {
        match self {
            Self::Pc(g) => &g.title,
            Self::Rom(r) => &r.title,
        }
    }

    fn path(&self) -> &Path {
        match self {
            Self::Pc(g) => &g.executable,
            Self::Rom(r) => &r.path,
        }
    }

    fn rename(&mut self, title: &str) {
        match self {
            Self::Pc(g) => rename(g, title),
            Self::Rom(r) => {
                let title = title.trim();
                if !title.is_empty() {
                    r.title = title.to_string();
                }
            }
        }
    }
}

/// One found game and whether it will be added.
struct Row {
    item: ScannedItem,
    known: bool,
    existing_id: Option<GameId>,
    cover_url: Option<String>,
    custom_cover: bool,
    picked: bool,
}

/// The list of games found in a folder.
pub struct AddFolderDialog {
    folder: PathBuf,
    rows: Vec<Row>,
    known: HashMap<PathBuf, (GameId, Option<String>)>,
    renaming: Option<(usize, Entity<InputState>)>,
    picker: Option<gpui_kit::AnyView>,
    find_art: bool,
    can_watch_roms: bool,
    watch_roms: bool,
    offer_launchbox: bool,
    download_launchbox: bool,
    unrecognized_roms: usize,
    adding: bool,
    sizes: Rc<Vec<gpui_kit::Size<Pixels>>>,
    sized_for: (usize, Pixels),
    images: Entity<irori_ui::art::LruImageCache>,
    _renaming: Option<Subscription>,
    _art_sub: Subscription,
}

impl AddFolderDialog {
    fn new(
        folder: PathBuf,
        found_pc: Vec<FoundGame>,
        found_roms: Vec<(RomEntry, Option<String>)>,
        unrecognized_roms: usize,
        known: HashMap<PathBuf, (GameId, Option<String>)>,
        already_watched: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut seen = HashSet::new();
        let mut rows = Vec::with_capacity(found_pc.len() + found_roms.len());
        let mut has_roms = false;
        let mut push_item = |path: PathBuf, item: ScannedItem, fallback_cover: Option<String>| {
            if !seen.insert(path.clone()) {
                return false;
            }
            let existing = known.get(&path);
            let is_known = existing.is_some();
            rows.push(Row {
                item,
                known: is_known,
                existing_id: existing.map(|(id, _)| id.clone()),
                cover_url: existing.and_then(|(_, c)| c.clone()).or(fallback_cover),
                custom_cover: false,
                picked: !is_known,
            });
            true
        };
        for (rom, preview_cover) in found_roms {
            if push_item(
                rom.path.clone(),
                ScannedItem::Rom(Box::new(rom)),
                preview_cover,
            ) {
                has_roms = true;
            }
        }
        for game in found_pc {
            let cover = game
                .icon
                .as_ref()
                .filter(|p| super::is_picture(p))
                .map(|p| p.display().to_string());
            push_item(game.executable.clone(), ScannedItem::Pc(game), cover);
        }
        let offer_launchbox = has_roms
            && crate::emulation_store(cx).is_some_and(|s| {
                s.launchbox_status() == irori_ui::store_ports::emulation::LaunchBoxStatus::Missing
            });
        let art = irori_ui::art::art_store(cx);
        Self {
            folder,
            rows,
            known,
            renaming: None,
            picker: None,
            find_art: irori_ui::models(cx).settings.read(cx).app.auto_fill_artwork,
            can_watch_roms: has_roms && !already_watched,
            watch_roms: false,
            offer_launchbox,
            download_launchbox: false,
            unrecognized_roms,
            adding: false,
            sizes: Rc::default(),
            sized_for: (0, px(0.)),
            images: irori_ui::art::LruImageCache::new(24, cx),
            _renaming: None,
            _art_sub: cx.observe(&art, |_, _, cx| cx.notify()),
        }
    }

    fn open_art_picker(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.adding {
            return;
        }
        let Some(row) = self.rows.get(ix) else { return };
        let (title, existing_id) = (row.item.title().to_string(), row.existing_id.clone());
        let weak = cx.entity().downgrade();
        let on_done = std::rc::Rc::new(
            move |picked: Option<String>, _window: &mut Window, cx: &mut App| {
                if let Err(e) = weak.update(cx, |this, cx| {
                    if let Some(url) = picked
                        && let Some(row) = this.rows.get_mut(ix)
                    {
                        row.cover_url = Some(url.clone());
                        row.custom_cover = true;
                        if let Some(id) = row.existing_id.clone() {
                            let b = irori_ui::backend(cx);
                            irori_ui::state::run_infallible(cx, async move {
                                set_cover_override(&b, &id, url);
                            })
                            .detach();
                        }
                    }
                    this.picker = None;
                    cx.notify();
                }) {
                    tracing::debug!("add-folder dialog closed before art picker finished: {e:#}");
                }
            },
        );
        let req = ArtPickerRequest {
            kind: ArtKind::Cover,
            game_id: existing_id,
            query: title,
            initial_source: None,
        };
        self.picker = embed_art_picker(req, on_done, window, cx).map(|(_, view)| view);
        cx.notify();
    }

    fn start_rename(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(ix) else { return };
        let title = row.item.title().to_string();
        let input = cx.new(|cx| InputState::new(window, cx).default_value(title));
        input.update(cx, |s, cx| s.focus(window, cx));
        self._renaming =
            Some(
                cx.subscribe_in(&input, window, |this, _, event, _, cx| match event {
                    InputEvent::PressEnter { .. } | InputEvent::Blur => this.finish_rename(cx),
                    _ => {}
                }),
            );
        self.renaming = Some((ix, input));
        cx.notify();
    }

    fn finish_rename(&mut self, cx: &mut Context<Self>) {
        let Some((ix, input)) = self.renaming.take() else {
            return;
        };
        self._renaming = None;
        let title = super::text(&input, cx);
        if let Some(row) = self.rows.get_mut(ix) {
            row.item.rename(&title);
        }
        cx.notify();
    }

    fn choose_program(&mut self, ix: usize, program: PathBuf, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get_mut(ix) else {
            return;
        };
        let ScannedItem::Pc(game) = &mut row.item else {
            return;
        };
        if choose_program(game, &program) {
            let was_known = row.known;
            let existing = self.known.get(&game.executable);
            row.known = existing.is_some();
            row.existing_id = existing.map(|(id, _)| id.clone());
            if row.known {
                row.picked = false;
            } else if was_known {
                row.picked = true;
            }
        }
        cx.notify();
    }

    fn picked(&self) -> Vec<(ScannedItem, Option<String>)> {
        self.rows
            .iter()
            .filter(|r| r.picked && !r.known)
            .map(|r| {
                (
                    r.item.clone(),
                    r.custom_cover.then(|| r.cover_url.clone()).flatten(),
                )
            })
            .collect()
    }

    fn set_all(&mut self, on: bool, cx: &mut Context<Self>) {
        for row in self.rows.iter_mut().filter(|r| !r.known) {
            row.picked = on;
        }
        cx.notify();
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_rename(cx);
        let items = self.picked();
        let (sideload, emulation) = (crate::sideload_store(cx), crate::emulation_store(cx));
        let watch_roms = self.can_watch_roms && self.watch_roms;
        let download_launchbox = self.offer_launchbox && self.download_launchbox;
        if (items.is_empty() && !watch_roms) || self.adding {
            return;
        }
        self.adding = true;
        cx.notify();
        let (find_art, folder, backend) =
            (self.find_art, self.folder.clone(), irori_ui::backend(cx));
        let task = irori_ui::run(cx, async move {
            let (mut added, mut failed) = (0usize, Vec::new());
            let mut added_ids: Vec<GameId> = Vec::new();
            let mut rom_batch: Vec<RomEntry> = Vec::new();
            let mut rom_covers: Vec<(GameId, String)> = Vec::new();
            for (item, custom_cover) in items {
                match item {
                    ScannedItem::Pc(game) => {
                        let Some(store) = sideload.as_ref() else {
                            continue;
                        };
                        let picture = game.icon.as_ref().filter(|p| super::is_picture(p));
                        let cover =
                            custom_cover.or_else(|| picture.map(|p| p.display().to_string()));
                        let app = SideloadApp {
                            title: game.title.clone(),
                            executable: Some(game.executable.clone()),
                            platform: game.platform,
                            install_folder: game.install_folder.clone(),
                            launcher_args: game.args.clone(),
                            cover_art: cover,
                            ..Default::default()
                        };
                        match store.add_app(app).await {
                            Ok(id) => {
                                added_ids.push(id);
                                added += 1;
                            }
                            Err(e) => failed.push((game.title, format!("{e:#}"))),
                        }
                    }
                    ScannedItem::Rom(rom) => {
                        let id = GameId::new(irori_core::Runner::Emulation, rom.app_name.as_str());
                        if let Some(url) = custom_cover {
                            rom_covers.push((id, url));
                        }
                        rom_batch.push(*rom);
                    }
                }
            }
            if !rom_batch.is_empty()
                && let Some(store) = emulation.as_ref()
            {
                match store.add_games_batch(rom_batch).await {
                    Ok(ids) => {
                        added += ids.len();
                        added_ids.extend(ids);
                    }
                    Err(e) => failed.push((folder.display().to_string(), format!("{e:#}"))),
                }
            }
            for (id, url) in rom_covers {
                set_cover_override(&backend, &id, url);
            }
            if watch_roms && let Err(e) = backend.add_rom_folder(folder.clone()).await {
                failed.push((folder.display().to_string(), format!("{e:#}")));
            }
            if find_art && !added_ids.is_empty() {
                backend.start_artwork_fill(
                    added_ids,
                    irori_services::ArtworkFillKind::AutoNewGames,
                    false,
                );
            }
            Ok((added, failed))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.adding = false;
                match result {
                    Ok((added, failed)) => {
                        window.close_dialog(cx);
                        if added > 0 {
                            let message = if added == 1 {
                                t("library.folder.added_one")
                            } else {
                                t_args(
                                    "library.folder.added_other",
                                    &[("count", &added.to_string())],
                                )
                            };
                            window.push_notification(Notification::success(message), cx);
                        }
                        if download_launchbox && (added > 0 || watch_roms) {
                            crate::launchbox::start_download(window, cx);
                        }
                        for (title, error) in failed {
                            window.push_notification(
                                Notification::error(error).title(t_args(
                                    "library.folder.add_failed",
                                    &[("title", &title)],
                                )),
                                cx,
                            );
                        }
                    }
                    Err(e) => {
                        irori_ui::toast::notify_error(t("library.folder.title"), &e, window, cx)
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn render_rows(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let c = UiColors::of(cx);
        let radius = cx.theme().radius;
        let thumb_px = physical_width(rems(2.5), window);
        range
            .filter_map(|ix| {
                let row = self.rows.get(ix)?;
                let item = &row.item;
                let cover_el = row
                    .cover_url
                    .as_deref()
                    .and_then(|u| art_img(u, thumb_px, false, cx));
                let editing = self
                    .renaming
                    .as_ref()
                    .filter(|(at, _)| *at == ix)
                    .map(|(_, input)| input.clone());
                let programs: Rc<Vec<PathBuf>> = Rc::new(match item {
                    ScannedItem::Pc(game) => programs_of(game),
                    ScannedItem::Rom(_) => Vec::new(),
                });
                let detail: SharedString = if row.known {
                    t("library.folder.already_added")
                } else {
                    let program = relative(item.path(), &self.folder);
                    match item {
                        ScannedItem::Pc(game) => match game.kind {
                            FoundKind::DesktopEntry => t_args(
                                "library.folder.from_desktop_entry",
                                &[("program", &program)],
                            ),
                            FoundKind::Shortcut => {
                                t_args("library.folder.from_shortcut", &[("program", &program)])
                            }
                            FoundKind::Program | FoundKind::AppBundle => program.into(),
                        },
                        ScannedItem::Rom(_) => program.into(),
                    }
                };
                let platform: SharedString = match item {
                    ScannedItem::Pc(game) => match game.platform {
                        SideloadPlatform::Windows => "Windows".into(),
                        SideloadPlatform::Linux => "Linux".into(),
                        SideloadPlatform::Mac => "macOS".into(),
                        SideloadPlatform::Browser => "".into(),
                    },
                    ScannedItem::Rom(rom) => irori_engines::systems::get(&rom.system)
                        .map_or_else(|| rom.system.clone(), |s| s.name.clone())
                        .into(),
                };
                let current_path = item.path().to_path_buf();
                let item_install_folder = match item {
                    ScannedItem::Pc(game) => game
                        .install_folder
                        .clone()
                        .unwrap_or_else(|| self.folder.clone()),
                    ScannedItem::Rom(_) => self.folder.clone(),
                };
                let art_tip = t("library.folder.change_art");
                let thumb =
                    div()
                        .id(SharedString::from(format!("folder-art-{ix}")))
                        .w(rems(2.25))
                        .h(rems(3.0))
                        .flex_shrink_0()
                        .rounded(radius)
                        .overflow_hidden()
                        .bg(c.muted_bg)
                        .border_1()
                        .border_color(c.border)
                        .cursor_pointer()
                        .hover(move |s| s.border_color(c.primary))
                        .tooltip(move |w, cx| Tooltip::new(art_tip.clone()).build(w, cx))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_art_picker(ix, window, cx)
                        }))
                        .map(|el| match cover_el {
                            Some(img) => el.child(img.size_full().object_fit(ObjectFit::Contain)),
                            None => el
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(Icon::new(IconName::Image).small().text_color(c.muted)),
                        });
                Some(
                    h_flex()
                        .h(rems(ROW_REMS))
                        .w_full()
                        .gap_3()
                        .px_1()
                        .items_center()
                        .border_b_1()
                        .border_color(c.border)
                        .child(
                            Checkbox::new(SharedString::from(format!("folder-game-{ix}")))
                                .checked(row.picked && !row.known)
                                .disabled(row.known || self.adding)
                                .on_change(cx.listener(move |this, on: &bool, _, cx| {
                                    if let Some(row) = this.rows.get_mut(ix) {
                                        row.picked = *on;
                                    }
                                    cx.notify();
                                })),
                        )
                        .child(thumb)
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(match &editing {
                                    Some(input) => Input::new(input).xsmall().into_any_element(),
                                    None => div()
                                        .text_sm()
                                        .font_medium()
                                        .truncate()
                                        .child(item.title().to_string())
                                        .into_any_element(),
                                })
                                .child(
                                    div().text_xs().text_color(c.muted).truncate().child(detail),
                                ),
                        )
                        .when(editing.is_none() && !row.known, |d| {
                            d.child(
                                icon_btn(
                                    SharedString::from(format!("folder-rename-{ix}")),
                                    IconName::Pencil,
                                    t("library.folder.rename"),
                                    cx.listener(move |this, _, w, cx| this.start_rename(ix, w, cx)),
                                )
                                .with_disabled(self.adding)
                                .with_size(Size::XSmall),
                            )
                        })
                        .when(!programs.is_empty() && !self.adding, |d| {
                            let (view, current, folder) = (
                                cx.entity().downgrade(),
                                current_path.clone(),
                                item_install_folder.clone(),
                            );
                            d.child(
                                Button::new(SharedString::from(format!("folder-program-{ix}")))
                                    .xsmall()
                                    .ghost()
                                    .icon(IconName::ChevronDown)
                                    .tooltip(t("library.folder.choose_program"))
                                    .dropdown_menu(move |mut menu, _, _| {
                                        for program in programs.iter() {
                                            let (view, program) = (view.clone(), program.clone());
                                            let label = relative(&program, &folder);
                                            let checked = program == current;
                                            menu = menu.item(
                                                PopupMenuItem::new(label)
                                                    .checked(checked)
                                                    .on_click(move |_, _, cx| {
                                                        let program = program.clone();
                                                        let _ = view.update(cx, |this, cx| {
                                                            this.choose_program(ix, program, cx)
                                                        });
                                                    }),
                                            );
                                        }
                                        menu
                                    }),
                            )
                        })
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_xs()
                                .text_color(c.muted)
                                .child(platform),
                        )
                        .into_any_element(),
                )
            })
            .collect()
    }
}

fn set_cover_override(backend: &irori_services::Backend, id: &GameId, url: String) {
    let mut o = backend
        .userdata
        .snapshot()
        .overrides
        .get(&id.key())
        .cloned()
        .unwrap_or_default();
    o.art_cover = Some(url);
    backend.userdata.set_overrides(id, o);
}

fn rename(game: &mut FoundGame, title: &str) {
    let title = title.trim();
    if !title.is_empty() {
        game.title = title.to_string();
    }
}

fn programs_of(game: &FoundGame) -> Vec<PathBuf> {
    if game.others.is_empty() {
        return Vec::new();
    }
    std::iter::once(game.executable.clone())
        .chain(game.others.iter().map(|(p, _)| p.clone()))
        .collect()
}

fn choose_program(game: &mut FoundGame, program: &Path) -> bool {
    if game.executable == program {
        return true;
    }
    let Some(at) = game.others.iter().position(|(p, _)| p == program) else {
        return false;
    };
    let (path, platform) = game.others.remove(at);
    let previous = (
        std::mem::replace(&mut game.executable, path),
        std::mem::replace(&mut game.platform, platform),
    );
    game.others.insert(0, previous);
    true
}

fn relative(path: &Path, folder: &Path) -> String {
    path.strip_prefix(folder)
        .unwrap_or(path)
        .display()
        .to_string()
}

fn ensure_sideload_available(window: &mut Window, cx: &mut App) -> bool {
    if crate::sideload_store(cx).is_some() {
        return true;
    }
    irori_ui::toast::notify_error(
        t("library.folder.title"),
        &anyhow::anyhow!(t("library.sideload.error.unavailable").to_string()),
        window,
        cx,
    );
    false
}

/// Pick a folder, look for games in it and offer them.
pub fn open_add_folder_dialog(window: &mut Window, cx: &mut App) {
    if !ensure_sideload_available(window, cx) {
        return;
    }
    let pick = pick_path(true, t("library.folder.pick"), cx);
    window
        .spawn(cx, async move |cx| {
            let Some(folder) = pick.await else { return };
            let _ = cx.update(|window, cx| offer_folder(folder, window, cx));
        })
        .detach();
}

/// Look for games in a folder dropped on the library and offer them.
pub fn open_add_dropped_folder_dialog(folder: PathBuf, window: &mut Window, cx: &mut App) {
    if ensure_sideload_available(window, cx) {
        offer_folder(folder, window, cx);
    }
}

fn offer_folder(folder: PathBuf, window: &mut Window, cx: &mut App) {
    window
        .spawn(cx, async move |cx| {
            let scan = cx.update(|_, cx| {
                let (folder, sideload, emulation) = (
                    folder.clone(),
                    crate::sideload_store(cx),
                    crate::emulation_store(cx),
                );
                let scan = irori_ui::backend(cx).spawn_blocking(move || {
                    let pc = sideload
                        .as_ref()
                        .map(|s| s.scan_folder(&folder))
                        .unwrap_or_default();
                    let (roms, unrecognized) = emulation
                        .as_ref()
                        .map(|e| e.scan_folder_preview_report(&folder))
                        .unwrap_or_default();
                    (pc, roms, unrecognized)
                });
                irori_ui::run(cx, async move { Ok(scan.await?) })
            });
            let Ok(scan) = scan else { return };
            let found = scan.await;
            let _ = cx.update(|window, cx| {
                let (found_pc, found_roms, unrecognized_roms) = match found {
                    Ok(found) => found,
                    Err(e) => {
                        irori_ui::toast::notify_error(t("library.folder.title"), &e, window, cx);
                        return;
                    }
                };
                let mut known: HashMap<PathBuf, (GameId, Option<String>)> = HashMap::new();
                let library = irori_ui::models(cx).library.read(cx);
                let overrides = &library.user.overrides;
                for g in library.snapshot.all_games() {
                    if let Some(install) = g.install.as_ref()
                        && !install.executable.is_empty()
                    {
                        let id = g.id();
                        let cover = overrides
                            .get(&id.key())
                            .and_then(|o| o.art_cover.clone())
                            .or_else(|| g.cover_art().map(str::to_string));
                        known.insert(PathBuf::from(&install.executable), (id, cover));
                    }
                }
                let already_watched = irori_ui::models(cx)
                    .settings
                    .read(cx)
                    .app
                    .rom_folders
                    .iter()
                    .any(|f| Path::new(f) == folder.as_path());
                let view = cx.new(|cx| {
                    AddFolderDialog::new(
                        folder.clone(),
                        found_pc,
                        found_roms,
                        unrecognized_roms,
                        known,
                        already_watched,
                        cx,
                    )
                });
                open_modal(t("library.folder.title"), 38.0, view, window, cx);
            });
        })
        .detach();
}

mod render;
#[cfg(test)]
mod tests;
