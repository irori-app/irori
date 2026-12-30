//! "Add a folder": pick a folder, see the games in it (each with the program
//! that starts it), tick the ones to add, rename one, or start one with
//! another program of its folder. Games already in the library are marked
//! and left alone. Cover art comes from a desktop entry's own picture, or,
//! when the user leaves "Find cover art online" ticked, from Steam through
//! PCGamingWiki.

use irori_services::screenscraper::RomMedia as _;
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

use super::{CapsuleBtnExt as _, ghost_btn, icon_btn, muted_sm, primary_btn};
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
    renamed: bool,
    picked: bool,
}

/// The list of games found in a folder (or across dropped files).
pub struct AddFolderDialog {
    folder: PathBuf,
    dropped_files: Option<Vec<PathBuf>>,
    found_pc: Vec<FoundGame>,
    already_watched: bool,
    forced_system: Option<String>,
    rescanning: bool,
    system_select: Option<Entity<system_picker::FolderSystemSelect>>,
    rows: Vec<Row>,
    known: HashMap<PathBuf, (GameId, Option<String>)>,
    renaming: Option<(usize, Entity<InputState>)>,
    picker: Option<gpui_kit::AnyView>,
    find_art: bool,
    has_roms: bool,
    can_watch_roms: bool,
    watch_roms: bool,
    plan: Vec<plan::SystemPlan>,
    expanded: bool,
    system: Option<String>,
    install: bool,
    videos: bool,
    scrape: bool,
    offer_launchbox: bool,
    download_launchbox: bool,
    unrecognized_roms: usize,
    adding: bool,
    sizes: Rc<Vec<gpui_kit::Size<Pixels>>>,
    sized_for: (usize, Pixels),
    images: Entity<irori_ui::art::LruImageCache>,
    _system_sub: Option<Subscription>,
    _renaming: Option<Subscription>,
    _art_sub: Subscription,
}

fn build_rows(
    found_pc: &[FoundGame],
    found_roms: Vec<(RomEntry, Option<String>)>,
    known: &HashMap<PathBuf, (GameId, Option<String>)>,
) -> (Vec<Row>, bool) {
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
            renamed: false,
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
    for game in found_pc.iter().cloned() {
        let cover = game
            .icon
            .as_ref()
            .filter(|p| super::is_picture(p))
            .map(|p| p.display().to_string());
        push_item(game.executable.clone(), ScannedItem::Pc(game), cover);
    }
    (rows, has_roms)
}

pub(super) struct FolderDialogInput {
    pub(super) folder: PathBuf,
    pub(super) dropped_files: Option<Vec<PathBuf>>,
    pub(super) found_pc: Vec<FoundGame>,
    pub(super) found_roms: Vec<(RomEntry, Option<String>)>,
    pub(super) unrecognized_roms: usize,
    pub(super) known: HashMap<PathBuf, (GameId, Option<String>)>,
    pub(super) already_watched: bool,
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
        Self::with_source(
            FolderDialogInput {
                folder,
                dropped_files: None,
                found_pc,
                found_roms,
                unrecognized_roms,
                known,
                already_watched,
            },
            cx,
        )
    }

    pub(super) fn with_source(input: FolderDialogInput, cx: &mut Context<Self>) -> Self {
        let FolderDialogInput {
            folder,
            dropped_files,
            found_pc,
            found_roms,
            unrecognized_roms,
            known,
            already_watched,
        } = input;
        let (rows, has_roms) = build_rows(&found_pc, found_roms, &known);
        let offer_launchbox = has_roms
            && crate::emulation_store(cx).is_some_and(|s| {
                s.launchbox_status() == irori_ui::store_ports::emulation::LaunchBoxStatus::Missing
            });
        let can_watch = dropped_files.is_none() && has_roms && !already_watched;
        let art = irori_ui::art::art_store(cx);
        Self {
            folder,
            dropped_files,
            found_pc,
            already_watched,
            forced_system: None,
            rescanning: false,
            system_select: None,
            rows,
            known,
            renaming: None,
            picker: None,
            find_art: {
                let app = &irori_ui::models(cx).settings.read(cx).app;
                app.auto_fill_artwork
                    || (has_roms
                        && app.screenscraper.enabled
                        && app.screenscraper.auto_scrape_new_roms)
            },
            has_roms,
            can_watch_roms: can_watch,
            watch_roms: can_watch,
            plan: Vec::new(),
            expanded: true,
            system: None,
            install: false,
            scrape: false,
            videos: irori_ui::models(cx)
                .settings
                .read(cx)
                .app
                .screenscraper
                .download_videos,
            offer_launchbox,
            download_launchbox: false,
            unrecognized_roms,
            adding: false,
            sizes: Rc::default(),
            sized_for: (0, px(0.)),
            images: irori_ui::art::LruImageCache::new(24, cx),
            _system_sub: None,
            _renaming: None,
            _art_sub: cx.observe(&art, |_, _, cx| cx.notify()),
        }
    }

    fn apply_rescanned_roms(
        &mut self,
        found_roms: Vec<(RomEntry, Option<String>)>,
        unrecognized_roms: usize,
        plan: Vec<plan::SystemPlan>,
        cx: &mut Context<Self>,
    ) {
        let (rows, has_roms) = build_rows(&self.found_pc, found_roms, &self.known);
        self.rows = rows;
        self.has_roms = has_roms;
        self.plan = plan;
        self.unrecognized_roms = unrecognized_roms;
        self.can_watch_roms = self.dropped_files.is_none() && has_roms && !self.already_watched;
        self.watch_roms = self.can_watch_roms;
        self.offer_launchbox = has_roms
            && crate::emulation_store(cx).is_some_and(|s| {
                s.launchbox_status() == irori_ui::store_ports::emulation::LaunchBoxStatus::Missing
            });
        self.sized_for = (0, px(0.));
    }

    fn has_unchecked_rom(&self) -> bool {
        self.rows
            .iter()
            .any(|r| !r.known && !r.picked && matches!(r.item, ScannedItem::Rom(_)))
    }

    fn set_watch_roms(&mut self, on: bool, cx: &mut Context<Self>) {
        self.watch_roms = on;
        if on {
            for row in &mut self.rows {
                if !row.known && matches!(row.item, ScannedItem::Rom(_)) {
                    row.picked = true;
                }
            }
        }
        cx.notify();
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
            let trimmed = title.trim();
            if !trimmed.is_empty() && trimmed != row.item.title() {
                row.item.rename(trimmed);
                row.renamed = true;
            }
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

    fn picked(&self) -> Vec<(ScannedItem, Option<String>, bool)> {
        self.rows
            .iter()
            .filter(|r| r.picked && !r.known)
            .map(|r| {
                (
                    r.item.clone(),
                    r.custom_cover.then(|| r.cover_url.clone()).flatten(),
                    r.renamed,
                )
            })
            .collect()
    }

    fn set_all(&mut self, on: bool, cx: &mut Context<Self>) {
        for row in self.rows.iter_mut().filter(|r| !r.known) {
            row.picked = on;
        }
        if !on {
            self.watch_roms = false;
        }
        cx.notify();
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_rename(cx);
        let items = self.picked();
        let (sideload, emulation) = (crate::sideload_store(cx), crate::emulation_store(cx));
        let watch_roms = self.can_watch_roms && self.watch_roms && !self.has_unchecked_rom();
        let forced_system = self.forced_system.clone();
        let system = forced_system.clone().or_else(|| self.system.clone());
        let downloads = self.downloads();
        let videos = self.scrape.then_some(self.videos);
        let download_launchbox = self.offer_launchbox && self.download_launchbox && self.find_art;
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
            let mut rom_titles: Vec<(GameId, String)> = Vec::new();
            for (item, custom_cover, renamed) in items {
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
                            rom_covers.push((id.clone(), url));
                        }
                        if renamed {
                            rom_titles.push((id, rom.title.clone()));
                        }
                        rom_batch.push(*rom);
                    }
                }
            }
            let expected_rom_ids: Vec<GameId> = rom_batch
                .iter()
                .map(|rom| GameId::new(irori_core::Runner::Emulation, rom.app_name.as_str()))
                .collect();
            if watch_roms {
                if let Some(sys) = forced_system {
                    let key = folder.display().to_string();
                    let expanded = irori_core::paths::expand_home(&key);
                    backend.settings.update_app(|s| {
                        s.rom_folder_systems.retain(|k, _| {
                            k != &key && irori_core::paths::expand_home(k) != expanded
                        });
                        s.rom_folder_systems.insert(key, sys);
                    });
                }
                let import = backend.metadata.begin_rom_import(
                    expected_rom_ids
                        .iter()
                        .filter(|id| backend.game(id).is_none())
                        .cloned()
                        .collect(),
                );
                match backend.watch_import_folder(folder.clone(), system).await {
                    Ok(()) => {
                        import.finish(&expected_rom_ids, find_art, videos);
                        added += rom_batch.len();
                        added_ids.extend(expected_rom_ids);
                    }
                    Err(e) => failed.push((folder.display().to_string(), format!("{e:#}"))),
                }
                for (id, title) in rom_titles {
                    set_title_override(&backend, &id, title);
                }
            } else if !rom_batch.is_empty()
                && let Some(store) = emulation.as_ref()
            {
                let import = backend.metadata.begin_rom_import(
                    expected_rom_ids
                        .iter()
                        .filter(|id| backend.game(id).is_none())
                        .cloned()
                        .collect(),
                );
                match store.add_games_batch(rom_batch).await {
                    Ok(ids) => {
                        import.finish(&ids, find_art, videos);
                        added += ids.len();
                        added_ids.extend(ids);
                    }
                    Err(e) => failed.push((folder.display().to_string(), format!("{e:#}"))),
                }
            }
            for (id, url) in rom_covers {
                set_cover_override(&backend, &id, url);
            }
            let roms: Vec<_> = added_ids
                .iter()
                .filter(|id| id.runner == irori_core::Runner::Emulation)
                .cloned()
                .collect();
            if find_art && !added_ids.is_empty() {
                backend.metadata.start_artwork_fill(
                    added_ids,
                    irori_services::ArtworkFillKind::AutoNewGames,
                    false,
                );
            }
            Ok((added, failed, roms))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            if let Err(err) = this.update_in(cx, |this, window, cx| {
                this.adding = false;
                match result {
                    Ok((added, failed, roms)) => {
                        window.close_dialog(cx);
                        if !roms.is_empty()
                            && let Some(install) = cx
                                .try_global::<irori_ui::hooks::Hooks>()
                                .and_then(|h| h.install_for_import.clone())
                        {
                            for (choice, installed) in downloads {
                                install(choice, installed, cx);
                            }
                        }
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
                            if added == roms.len() && !roms.is_empty() && failed.is_empty() {
                                irori_ui::hooks::open_emulated_library(None, cx);
                            }
                        }
                        if download_launchbox && (added > 0 || watch_roms) {
                            start_launchbox_download(window, cx);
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
            }) {
                tracing::debug!("add-folder dialog closed before add finished: {err:#}");
            }
        })
        .detach();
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

fn set_title_override(backend: &irori_services::Backend, id: &GameId, title: String) {
    let mut o = backend
        .userdata
        .snapshot()
        .overrides
        .get(&id.key())
        .cloned()
        .unwrap_or_default();
    o.title = Some(title);
    backend.userdata.set_overrides(id, o);
}

fn start_launchbox_download(window: &mut Window, cx: &mut App) {
    let Some(task) = irori_ui::import_dialogs::turn_on_and_download_launchbox(cx) else {
        return;
    };
    window.push_notification(
        Notification::info(t("library.art.launchbox.downloading")),
        cx,
    );
    window
        .spawn(cx, async move |cx| {
            let result = task.await;
            if let Err(err) = cx.update(|window, cx| {
                let notice = match result {
                    Ok(()) => Notification::success(t("library.launchbox.done")),
                    Err(e) => {
                        Notification::error(format!("{e:#}")).title(t("library.launchbox.failed"))
                    }
                };
                window.push_notification(notice, cx);
            }) {
                tracing::debug!("window closed before LaunchBox download finished: {err:#}");
            }
        })
        .detach();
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

mod openers;
mod plan;
mod render;
mod system_picker;
pub use openers::{
    open_add_dropped_files_dialog, open_add_dropped_folder_dialog, open_add_folder_dialog,
    open_platform_folder, open_rom_folder_dialog,
};
#[cfg(test)]
mod tests;
