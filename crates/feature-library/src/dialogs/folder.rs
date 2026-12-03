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
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex, v_virtual_list,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ObjectFit, ParentElement as _, Pixels, Render, SharedString, Size,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, Subscription, Window, div, px,
    rems, size,
};
use irori_core::GameId;
use irori_emulation::RomEntry;
use irori_sideload::scan::{FoundGame, FoundKind};
use irori_sideload::{SideloadApp, SideloadPlatform};
use irori_ui::components::{art_img, physical_width};
use irori_ui::i18n::{t, t_args};

use super::steamgrid::{ArtKind, ArtPicker, ArtPickerEvent};
use super::{dialog_width, pick_path};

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
    /// Already in the library (same program or ROM).
    known: bool,
    /// Library id when already in the library, so cover art edits save right away.
    existing_id: Option<GameId>,
    /// Cover URL shown in the row thumbnail (auto-detected or user-picked).
    cover_url: Option<String>,
    /// Whether the user explicitly chose `cover_url` from the art picker.
    custom_cover: bool,
    picked: bool,
}

/// The list of games found in a folder.
pub struct AddFolderDialog {
    folder: PathBuf,
    rows: Vec<Row>,
    /// Programs and ROMs the library already has, mapped to `(GameId, cover_url)`.
    known: HashMap<PathBuf, (GameId, Option<String>)>,
    /// The row whose title is being edited, with its field.
    renaming: Option<(usize, Entity<InputState>)>,
    /// Inline art picker currently open for a row.
    picker: Option<Entity<ArtPicker>>,
    _picker_sub: Option<Subscription>,
    find_art: bool,
    /// Whether this folder can be added to `iroriRomFolders` to auto-watch for
    /// future console games.
    can_watch_roms: bool,
    watch_roms: bool,
    /// Game-like disc/ROM files whose console could not be inferred automatically.
    unrecognized_roms: usize,
    adding: bool,
    sizes: Rc<Vec<Size<Pixels>>>,
    sized_for: (usize, Pixels),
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
        for (rom, preview_cover) in found_roms {
            if seen.insert(rom.path.clone()) {
                let existing = known.get(&rom.path);
                let is_known = existing.is_some();
                let cover_url = existing.and_then(|(_, c)| c.clone()).or(preview_cover);
                has_roms = true;
                rows.push(Row {
                    item: ScannedItem::Rom(Box::new(rom)),
                    known: is_known,
                    existing_id: existing.map(|(id, _)| id.clone()),
                    cover_url,
                    custom_cover: false,
                    picked: !is_known,
                });
            }
        }
        for game in found_pc {
            if seen.insert(game.executable.clone()) {
                let existing = known.get(&game.executable);
                let is_known = existing.is_some();
                let cover_url = existing.and_then(|(_, c)| c.clone()).or_else(|| {
                    game.icon
                        .as_ref()
                        .filter(|p| super::is_picture(p))
                        .map(|p| p.display().to_string())
                });
                rows.push(Row {
                    item: ScannedItem::Pc(game),
                    known: is_known,
                    existing_id: existing.map(|(id, _)| id.clone()),
                    cover_url,
                    custom_cover: false,
                    picked: !is_known,
                });
            }
        }
        let art = irori_ui::art::art_store(cx);
        let _art_sub = cx.observe(&art, |_, _, cx| cx.notify());
        Self {
            folder,
            rows,
            known,
            renaming: None,
            picker: None,
            _picker_sub: None,
            find_art: true,
            can_watch_roms: has_roms && !already_watched,
            watch_roms: false,
            unrecognized_roms,
            adding: false,
            sizes: Rc::default(),
            sized_for: (0, px(0.)),
            _renaming: None,
            _art_sub,
        }
    }

    fn open_art_picker(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.adding {
            return;
        }
        let Some(row) = self.rows.get(ix) else {
            return;
        };
        let title = row.item.title().to_string();
        let existing_id = row.existing_id.clone();
        let picker = cx.new(|cx| match existing_id.as_ref() {
            Some(id) => ArtPicker::for_game(ArtKind::Cover, Some(id), &title, window, cx),
            None => ArtPicker::for_sideload(ArtKind::Cover, &title, window, cx),
        });
        picker.update(cx, |p, cx| p.focus(window, cx));
        self._picker_sub = Some(cx.subscribe_in(
            &picker,
            window,
            move |this, _, event: &ArtPickerEvent, _, cx| {
                if let ArtPickerEvent::Picked(url) = event {
                    let url = url.clone();
                    if let Some(row) = this.rows.get_mut(ix) {
                        row.cover_url = Some(url.clone());
                        row.custom_cover = true;
                        if let Some(id) = row.existing_id.clone() {
                            let b = irori_ui::backend(cx);
                            irori_ui::state::run_infallible(cx, async move {
                                let mut o = b
                                    .userdata
                                    .snapshot()
                                    .overrides
                                    .get(&id.key())
                                    .cloned()
                                    .unwrap_or_default();
                                o.art_cover = Some(url);
                                b.userdata.set_overrides(&id, o);
                            })
                            .detach();
                        }
                    }
                }
                this.picker = None;
                this._picker_sub = None;
                cx.notify();
            },
        ));
        self.picker = Some(picker);
        cx.notify();
    }

    /// Edit the title of row `ix` in place.
    fn start_rename(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(ix) else {
            return;
        };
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

    /// Keep the edited title and stop editing.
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

    /// Start row `ix`'s game with `program` (one of its folder's others).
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

    fn has_picked_pc(&self) -> bool {
        self.rows
            .iter()
            .any(|r| r.picked && !r.known && matches!(r.item, ScannedItem::Pc(_)))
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
        let sideload = crate::sideload_store(cx);
        let emulation = crate::emulation_store(cx);
        let watch_roms = self.can_watch_roms && self.watch_roms;
        if (items.is_empty() && !watch_roms) || self.adding {
            return;
        }
        self.adding = true;
        cx.notify();
        let find_art = self.find_art;
        let ui_language = irori_ui::i18n::language();
        let folder = self.folder.clone();
        let backend = irori_ui::backend(cx);
        let task = irori_ui::run(cx, async move {
            let mut added = 0usize;
            let mut failed = Vec::new();
            for (item, custom_cover) in items {
                match item {
                    ScannedItem::Pc(game) => {
                        let Some(store) = sideload.as_ref() else {
                            continue;
                        };
                        // Pictures only: themed icon names and SVGs are not cover art.
                        let picture = game.icon.as_ref().filter(|p| super::is_picture(p));
                        let (cover, background) = match custom_cover
                            .or_else(|| picture.map(|p| p.display().to_string()))
                        {
                            Some(c) => (Some(c), None),
                            None if find_art => {
                                match irori_extras::wiki::steam_art_for_title_in(
                                    &game.title,
                                    &ui_language,
                                )
                                .await
                                {
                                    Some((c, h)) => (Some(c), Some(h)),
                                    None => (None, None),
                                }
                            }
                            None => (None, None),
                        };
                        let app = SideloadApp {
                            title: game.title.clone(),
                            executable: Some(game.executable.clone()),
                            platform: game.platform,
                            install_folder: game.install_folder.clone(),
                            launcher_args: game.args.clone(),
                            cover_art: cover,
                            background_art: background,
                            ..Default::default()
                        };
                        match store.add_app(app).await {
                            Ok(_) => added += 1,
                            Err(e) => failed.push((game.title, format!("{e:#}"))),
                        }
                    }
                    ScannedItem::Rom(rom) => {
                        let Some(store) = emulation.as_ref() else {
                            continue;
                        };
                        match store
                            .add_game(&rom.path, Some(&rom.system), Some(rom.title.clone()))
                            .await
                        {
                            Ok(id) => {
                                if let Some(url) = custom_cover {
                                    let mut o = backend
                                        .userdata
                                        .snapshot()
                                        .overrides
                                        .get(&id.key())
                                        .cloned()
                                        .unwrap_or_default();
                                    o.art_cover = Some(url);
                                    backend.userdata.set_overrides(&id, o);
                                }
                                added += 1;
                            }
                            Err(e) => failed.push((rom.title, format!("{e:#}"))),
                        }
                    }
                }
            }
            if watch_roms && let Err(e) = backend.add_rom_folder(folder.clone()).await {
                failed.push((folder.display().to_string(), format!("{e:#}")));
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
                    Err(e) => crate::notify_error(t("library.folder.title"), &e, window, cx),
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
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let border = theme.border;
        let muted_bg = theme.muted;
        let primary = theme.primary;
        let radius = theme.radius;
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
                        .bg(muted_bg)
                        .border_1()
                        .border_color(border)
                        .cursor_pointer()
                        .hover(move |s| s.border_color(primary))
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
                                .child(Icon::new(IconName::Image).small().text_color(muted)),
                        });
                Some(
                    h_flex()
                        .h(rems(ROW_REMS))
                        .w_full()
                        .gap_3()
                        .px_1()
                        .items_center()
                        .border_b_1()
                        .border_color(border)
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
                                .child(div().text_xs().text_color(muted).truncate().child(detail)),
                        )
                        .when(editing.is_none() && !row.known, |d| {
                            d.child(
                                Button::new(SharedString::from(format!("folder-rename-{ix}")))
                                    .xsmall()
                                    .ghost()
                                    .icon(IconName::Pencil)
                                    .tooltip(t("library.folder.rename"))
                                    .disabled(self.adding)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.start_rename(ix, window, cx)
                                    })),
                            )
                        })
                        .when(!programs.is_empty() && !self.adding, |d| {
                            let view = cx.entity().downgrade();
                            let current = current_path.clone();
                            let folder = item_install_folder.clone();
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
                                .text_color(muted)
                                .child(platform),
                        )
                        .into_any_element(),
                )
            })
            .collect()
    }
}

/// Give `game` the title `title`; an empty one keeps the title it had.
fn rename(game: &mut FoundGame, title: &str) {
    let title = title.trim();
    if !title.is_empty() {
        game.title = title.to_string();
    }
}

/// Every program `game` can start with: the chosen one first, then its
/// folder's others. Empty when there is nothing to choose between.
fn programs_of(game: &FoundGame) -> Vec<PathBuf> {
    if game.others.is_empty() {
        return Vec::new();
    }
    std::iter::once(game.executable.clone())
        .chain(game.others.iter().map(|(p, _)| p.clone()))
        .collect()
}

/// Start `game` with `program`, one of [`programs_of`]; the program it had
/// joins the others. False when `program` isn't one of them.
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

/// `path` shown from inside `folder`.
fn relative(path: &Path, folder: &Path) -> String {
    path.strip_prefix(folder)
        .unwrap_or(path)
        .display()
        .to_string()
}

impl Render for AddFolderDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(picker) = &self.picker {
            return v_flex().id("folder-art-picker").child(picker.clone());
        }
        let muted = cx.theme().muted_foreground;
        let count = self.rows.len();
        let row_h = window.rem_size() * ROW_REMS;
        if self.sized_for != (count, row_h) {
            self.sizes = Rc::new(vec![size(px(0.), row_h); count]);
            self.sized_for = (count, row_h);
        }
        let picked = self.picked().len();
        let addable = self.rows.iter().filter(|r| !r.known).count();
        let folder = self.folder.display().to_string();
        let summary = match count {
            0 => t_args("library.folder.none_found", &[("folder", &folder)]),
            1 => t_args("library.folder.found_one", &[("folder", &folder)]),
            n => t_args(
                "library.folder.found_other",
                &[("count", &n.to_string()), ("folder", &folder)],
            ),
        };
        let list = v_virtual_list(
            cx.entity(),
            "folder-games",
            self.sizes.clone(),
            |this, range, window, cx| this.render_rows(range, window, cx),
        )
        .h(rems((count.min(7) as f32) * ROW_REMS))
        .w_full();
        let hairline = irori_ui::surface::hairline_color(cx);
        let hint_bg = cx.theme().secondary.opacity(0.4);
        let unrecognized_roms = self.unrecognized_roms;
        v_flex()
            .id("folder-dialog-body")
            .gap_3()
            .child(div().text_sm().text_color(muted).child(summary))
            .when(count == 0 && unrecognized_roms > 0, |d| {
                d.child(
                    h_flex()
                        .items_start()
                        .gap_2()
                        .px_3()
                        .py_2p5()
                        .rounded(rems(0.75))
                        .bg(hint_bg)
                        .border_1()
                        .border_color(hairline)
                        .text_xs()
                        .text_color(muted)
                        .child(Icon::new(IconName::Info).xsmall().mt_0p5().flex_shrink_0())
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(t("library.folder.unrecognized_roms_hint")),
                        ),
                )
            })
            .when(count > 0, |d| {
                d.child(
                    h_flex()
                        .gap_2()
                        .child(
                            Button::new("folder-all")
                                .small()
                                .ghost()
                                .label(t("library.folder.select_all"))
                                .disabled(addable == 0 || self.adding)
                                .on_click(cx.listener(|this, _, _, cx| this.set_all(true, cx))),
                        )
                        .child(
                            Button::new("folder-none")
                                .small()
                                .ghost()
                                .label(t("library.folder.select_none"))
                                .disabled(picked == 0 || self.adding)
                                .on_click(cx.listener(|this, _, _, cx| this.set_all(false, cx))),
                        ),
                )
                .child(list)
                .when(self.has_picked_pc(), |d| {
                    d.child(
                        Checkbox::new("folder-find-art")
                            .label(t("library.folder.find_art"))
                            .checked(self.find_art)
                            .disabled(self.adding)
                            .on_change(cx.listener(|this, on: &bool, _, cx| {
                                this.find_art = *on;
                                cx.notify();
                            })),
                    )
                })
                .when(self.can_watch_roms, |d| {
                    d.child(
                        Checkbox::new("folder-watch-roms")
                            .label(t("library.folder.watch_roms"))
                            .checked(self.watch_roms)
                            .disabled(self.adding)
                            .on_change(cx.listener(|this, on: &bool, _, cx| {
                                this.watch_roms = *on;
                                cx.notify();
                            })),
                    )
                })
                .child(
                    h_flex()
                        .gap_2()
                        .text_xs()
                        .text_color(muted)
                        .child(Icon::new(IconName::Info).xsmall())
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(t("library.folder.skipped_hint")),
                        ),
                )
            })
            .child(
                DialogFooter::new()
                    .child(
                        Button::new("folder-cancel")
                            .ghost()
                            .rounded_full()
                            .label(t("library.common.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .when(count == 0, |footer| {
                        footer.child(
                            Button::new("folder-add-single")
                                .primary()
                                .rounded_full()
                                .icon(IconName::Plus)
                                .label(t("library.folder.add_single"))
                                .on_click(|_, window, cx| {
                                    window.close_dialog(cx);
                                    super::sideload::open_add_game_dialog(window, cx);
                                }),
                        )
                    })
                    .when(count > 0, |footer| {
                        footer.child(
                            Button::new("folder-add")
                                .primary()
                                .rounded_full()
                                .icon(IconName::Plus)
                                .label(match picked {
                                    1 => t("library.folder.add_one"),
                                    n => t_args(
                                        "library.folder.add_other",
                                        &[("count", &n.to_string())],
                                    ),
                                })
                                .loading(self.adding)
                                .disabled(picked == 0 || self.adding)
                                .on_click(cx.listener(|this, _, window, cx| this.add(window, cx))),
                        )
                    }),
            )
    }
}

/// Pick a folder, look for games in it and offer them.
pub fn open_add_folder_dialog(window: &mut Window, cx: &mut App) {
    if crate::sideload_store(cx).is_none() {
        crate::notify_error(
            t("library.folder.title"),
            &anyhow::anyhow!(t("library.sideload.error.unavailable").to_string()),
            window,
            cx,
        );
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
pub(crate) fn open_add_dropped_folder_dialog(folder: PathBuf, window: &mut Window, cx: &mut App) {
    if crate::sideload_store(cx).is_none() {
        crate::notify_error(
            t("library.folder.title"),
            &anyhow::anyhow!(t("library.sideload.error.unavailable").to_string()),
            window,
            cx,
        );
        return;
    }
    offer_folder(folder, window, cx);
}

/// Scan `folder` off the UI thread for both PC games and console ROMs, then
/// offer everything found in it.
fn offer_folder(folder: PathBuf, window: &mut Window, cx: &mut App) {
    window
        .spawn(cx, async move |cx| {
            let scan = cx.update(|_, cx| {
                let folder = folder.clone();
                let emulation = crate::emulation_store(cx);
                let scan = irori_ui::backend(cx).spawn_blocking(move || {
                    let pc = irori_sideload::scan::scan_folder(&folder);
                    let (roms, unrecognized) = emulation
                        .as_ref()
                        .map(|e| {
                            let (entries, unrecognized) = e.scan_folder_preview_report(&folder);
                            let preview = entries
                                .into_iter()
                                .map(|entry| {
                                    let cover = e.preview_cover(&entry);
                                    (entry, cover)
                                })
                                .collect::<Vec<_>>();
                            (preview, unrecognized)
                        })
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
                        crate::notify_error(t("library.folder.title"), &e, window, cx);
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
                let width = dialog_width(window, 38.);
                window.open_dialog(cx, move |dialog, _, _| {
                    dialog
                        .title(t("library.folder.title"))
                        .w(width)
                        .child(view.clone())
                });
            });
        })
        .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game() -> FoundGame {
        FoundGame {
            title: "Celeste".into(),
            executable: "/games/Celeste/Celeste.exe".into(),
            platform: SideloadPlatform::Windows,
            args: String::new(),
            install_folder: Some("/games/Celeste".into()),
            icon: None,
            kind: FoundKind::Program,
            others: vec![
                (
                    "/games/Celeste/Launcher.exe".into(),
                    SideloadPlatform::Windows,
                ),
                ("/games/Celeste/celeste.sh".into(), SideloadPlatform::Linux),
            ],
        }
    }

    #[test]
    fn a_rename_keeps_the_old_title_when_left_empty() {
        let mut g = game();
        rename(&mut g, "  Celeste Classic ");
        assert_eq!(g.title, "Celeste Classic");
        rename(&mut g, "   ");
        assert_eq!(g.title, "Celeste Classic");
    }

    #[test]
    fn choosing_another_program_swaps_it_with_the_chosen_one() {
        let mut g = game();
        assert_eq!(programs_of(&g).len(), 3);
        assert!(choose_program(
            &mut g,
            Path::new("/games/Celeste/celeste.sh")
        ));
        assert_eq!(g.executable, PathBuf::from("/games/Celeste/celeste.sh"));
        assert_eq!(g.platform, SideloadPlatform::Linux);
        assert_eq!(
            programs_of(&g),
            [
                PathBuf::from("/games/Celeste/celeste.sh"),
                PathBuf::from("/games/Celeste/Celeste.exe"),
                PathBuf::from("/games/Celeste/Launcher.exe"),
            ]
        );
        // The program it has, or one from elsewhere, changes nothing.
        assert!(choose_program(
            &mut g,
            Path::new("/games/Celeste/celeste.sh")
        ));
        assert!(!choose_program(&mut g, Path::new("/bin/sh")));
        assert_eq!(g.others.len(), 2);
        // Nothing to choose between: no menu.
        g.others.clear();
        assert!(programs_of(&g).is_empty());
    }
}
