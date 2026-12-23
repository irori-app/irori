//! Unified game details and artwork editor for store games (kept by Irori,
//! never sent to the store). Embeds both the Playnite-style `MetadataFetcher`
//! (one-click bulk metadata + artwork) and the per-slot `ArtPicker`.
//! Sideloaded apps are edited in [`super::sideload`] instead.

use std::cell::Cell;
use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::InputState;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, Focusable as _, InteractiveElement as _,
    IntoElement, ObjectFit, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, Subscription, Window, div,
    rems,
};
use irori_core::{ArtSlotKind, GameId, GameInfo, GameMode, GameOverrides, MetadataEdit, Runner};
use irori_ui::components::{
    CapsuleBtnVariant, CapsuleTab, CapsuleTabs, Pill, PillTone, art_img, clamped_modal_width,
    close_modal_button, physical_width,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::theme::UiColors;
use irori_ui::toast::Toast;
use irori_ui::tooltip::info_tip;
use irori_ui::{backend, models};

use super::collection_look::capsule_input;
use super::media_picker::{
    MediaCardSpec, MediaKind, MediaOrigin, SlotProbe, render_ffmpeg_hint, render_media_card,
};
use super::metadata::{Shared, edit_from, shared};
use super::{
    CapsuleBtnExt as _, field_block, footer_bar, ghost_btn, icon_btn, labeled_input, pick_path,
    primary_btn, subscribe_enter, text,
};
use irori_ui::import_dialogs::{
    ART_SLOTS, ArtKind, ArtPickerRequest, ArtSource, ExistingMetadata, FetchedMetadata,
    FetcherMode, MetadataFetchOutcome, embed_art_picker, embed_metadata_fetcher,
    open_edit_app_dialog,
};

/// Initial tab when opening `Edit details`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EditTab {
    #[default]
    Artwork,
    Details,
}

/// What the user entered for each kind of art, in [`ART_SLOTS`] order.
pub type ArtValues<'a> = [&'a str; 6];

/// Overrides that turn `original` into what the user entered: unchanged or
/// empty fields are left out, so the store's value keeps applying. Any prior
/// `existing_game_modes` override is preserved intact.
pub fn overrides_for(
    original: &GameInfo,
    title: &str,
    art: ArtValues<'_>,
    existing_game_modes: Option<Vec<GameMode>>,
) -> GameOverrides {
    let title = title.trim();
    let keep = |s: &str, orig: &Option<String>| {
        let s = s.trim();
        (!s.is_empty() && Some(s) != orig.as_deref()).then(|| s.to_string())
    };
    let [cover, square, wide, background, logo, icon] = art;
    GameOverrides {
        title: (!title.is_empty() && title != original.title).then(|| title.to_string()),
        art_cover: keep(cover, &original.art_cover),
        art_square: keep(square, &original.art_square),
        art_wide: keep(wide, &original.art_wide),
        art_background: keep(background, &original.art_background),
        art_logo: keep(logo, &original.art_logo),
        art_icon: keep(icon, &original.art_icon),
        game_modes: existing_game_modes,
        ..Default::default()
    }
}

fn override_of(o: &GameOverrides, kind: ArtKind) -> Option<String> {
    match kind {
        ArtKind::Cover => o.art_cover.clone(),
        ArtKind::Square => o.art_square.clone(),
        ArtKind::Wide => o.art_wide.clone(),
        ArtKind::Background => o.art_background.clone(),
        ArtKind::Logo => o.art_logo.clone(),
        ArtKind::Icon => o.art_icon.clone(),
    }
}

fn original_of(g: &GameInfo, kind: ArtKind) -> Option<&str> {
    match kind {
        ArtKind::Cover => g.art_cover.as_deref(),
        ArtKind::Square => g.art_square.as_deref(),
        ArtKind::Wide => g.art_wide.as_deref(),
        ArtKind::Background => g.art_background.as_deref(),
        ArtKind::Logo => g.art_logo.as_deref(),
        ArtKind::Icon => g.art_icon.as_deref(),
    }
    .map(str::trim)
    .filter(|s| !s.is_empty())
}

fn slot_text(kind: ArtKind) -> (SharedString, SharedString) {
    match kind {
        ArtKind::Cover => (t("library.edit.slot.cover"), t("library.edit.cover_hint")),
        ArtKind::Square => (t("library.edit.slot.square"), t("library.edit.square_hint")),
        ArtKind::Wide => (t("library.edit.slot.wide"), t("library.edit.wide_hint")),
        ArtKind::Background => (
            t("library.edit.slot.background"),
            t("library.edit.background_hint"),
        ),
        ArtKind::Logo => (t("library.edit.slot.logo"), t("library.edit.logo_hint")),
        ArtKind::Icon => (t("library.edit.slot.icon"), t("library.edit.icon_hint")),
    }
}

fn kind_name(kind: ArtKind) -> &'static str {
    match kind {
        ArtKind::Cover => "cover",
        ArtKind::Square => "square",
        ArtKind::Wide => "wide",
        ArtKind::Background => "background",
        ArtKind::Logo => "logo",
        ArtKind::Icon => "icon",
    }
}

pub struct EditGameDialog {
    id: GameId,
    original: Arc<GameInfo>,
    tab: EditTab,
    has_overrides: bool,
    title: Entity<InputState>,
    art: [Option<String>; 6],
    preview_video: Option<String>,
    preview_audio: Option<String>,
    video_probe: SlotProbe,
    audio_probe: SlotProbe,
    ffmpeg_status: Option<irori_services::media::FfmpegStatus>,
    installing_ffmpeg: bool,
    existing_game_modes: Option<Vec<GameMode>>,
    existing_cleared_art: BTreeSet<ArtSlotKind>,
    before_meta: Shared,
    developer: Entity<InputState>,
    publisher: Entity<InputState>,
    genres: Entity<InputState>,
    linked_steam_app: Option<u32>,
    pending_steam_link: Option<u32>,
    pending_igdb_id: Option<u64>,
    pending_fetched_extra: irori_services::FetchedApply,
    picker: Option<(SharedString, gpui_kit::AnyView)>,
    fetcher: Option<gpui_kit::AnyView>,
    images: Entity<irori_ui::art::LruImageCache>,
    _subscriptions: Vec<Subscription>,
}

impl EditGameDialog {
    fn new(
        id: GameId,
        original: Arc<GameInfo>,
        display: Arc<GameInfo>,
        tab: EditTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let current = models(cx)
            .library
            .read(cx)
            .user
            .overrides
            .get(&id.key())
            .cloned()
            .unwrap_or_default();
        let has_overrides = !current.is_empty();
        let existing_game_modes = current.game_modes.clone();
        let existing_cleared_art = current.cleared_art.clone();
        let preview_video = current
            .preview_video
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let preview_audio = current
            .preview_audio
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let art = ART_SLOTS.map(|kind| {
            override_of(&current, kind)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        });
        let title_value = current.title.unwrap_or_else(|| original.title.clone());
        let title = labeled_input(original.title.clone().into(), Some(title_value), window, cx);
        let before_meta = shared(std::slice::from_ref(&display));
        let developer = labeled_input(
            t("library.metadata.none"),
            before_meta.developer.clone(),
            window,
            cx,
        );
        let publisher = labeled_input(
            t("library.metadata.none"),
            before_meta.publisher.clone(),
            window,
            cx,
        );
        let genres = labeled_input(
            t("library.metadata.none"),
            before_meta.genres.clone(),
            window,
            cx,
        );
        let linked_steam_app = backend(cx).steam_link(&display).app_id();
        let store = irori_ui::art::art_store(cx);
        let ambient = irori_ui::ambient_media::controller(cx);
        let mut subscriptions = vec![
            cx.observe(&store, |_, _, cx| cx.notify()),
            cx.observe(&ambient, |_, _, cx| cx.notify()),
        ];
        cx.on_release(|_, cx| irori_ui::ambient_media::stop_audition(cx))
            .detach();
        for input in [&title, &developer, &publisher, &genres] {
            subscriptions.push(subscribe_enter(input, window, cx, Self::save));
        }
        let mut this = Self {
            id,
            original,
            tab,
            has_overrides,
            title,
            art,
            preview_video,
            preview_audio,
            video_probe: SlotProbe::default(),
            audio_probe: SlotProbe::default(),
            ffmpeg_status: None,
            installing_ffmpeg: false,
            existing_game_modes,
            existing_cleared_art,
            before_meta,
            developer,
            publisher,
            genres,
            linked_steam_app,
            pending_steam_link: None,
            pending_igdb_id: None,
            pending_fetched_extra: Default::default(),
            picker: None,
            fetcher: None,
            images: irori_ui::art::LruImageCache::new(24, cx),
            _subscriptions: subscriptions,
        };
        this.refresh_media_probes(cx);
        let b = backend(cx);
        let ff_task =
            irori_ui::state::run_infallible(cx, async move { b.ffmpeg_status(false).await });
        cx.spawn(async move |this, cx| {
            if let Some(st) = ff_task.await {
                this.update(cx, |this, cx| {
                    this.ffmpeg_status = Some(st);
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
        this
    }

    fn slot_index(kind: ArtKind) -> usize {
        ART_SLOTS.iter().position(|k| *k == kind).unwrap_or(0)
    }

    fn effective_art(&self, kind: ArtKind) -> Option<&str> {
        self.art[Self::slot_index(kind)]
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| original_of(&self.original, kind))
    }

    fn entered_overrides(&self, cx: &App) -> GameOverrides {
        let vals: [&str; 6] = std::array::from_fn(|i| self.art[i].as_deref().unwrap_or(""));
        let mut o = overrides_for(
            &self.original,
            &text(&self.title, cx),
            vals,
            self.existing_game_modes.clone(),
        );
        o.cleared_art = preserve_cleared_art(&self.existing_cleared_art, vals);
        o.preview_video = self
            .preview_video
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        o.preview_audio = self
            .preview_audio
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        o
    }

    fn entered_metadata(&self, cx: &App) -> MetadataEdit {
        edit_from(
            &self.before_meta,
            &text(&self.developer, cx),
            &text(&self.publisher, cx),
            &text(&self.genres, cx),
        )
    }

    fn is_changed(&self, cx: &App) -> bool {
        !self.entered_overrides(cx).is_empty()
            || !self.entered_metadata(cx).is_empty()
            || self.pending_steam_link.is_some()
            || self.pending_igdb_id.is_some()
            || self.pending_fetched_extra != irori_services::FetchedApply::default()
    }

    fn dialog_title(&self, _cx: &App) -> SharedString {
        if let Some((title, _)) = &self.picker {
            return title.clone();
        }
        if self.fetcher.is_some() {
            return t("library.meta_fetch.title");
        }
        t("library.edit.title")
    }

    fn open_fetcher(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = Some(text(&self.title, cx))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| self.original.title.clone());
        let (has_series, has_themes) = backend(cx).learned_series_and_themes(&self.id);
        let existing = ExistingMetadata {
            game_id: Some(self.id.clone()),
            linked_steam_app: self.pending_steam_link.or(self.linked_steam_app),
            exe_path: irori_extras::shortcuts::icon::windows_program(&self.original),
            emulated: self.id.runner == Runner::Emulation,
            rom_system: self.original.system.clone(),
            has_title: !text(&self.title, cx).is_empty(),
            has_developer: !text(&self.developer, cx).is_empty(),
            has_publisher: !text(&self.publisher, cx).is_empty(),
            has_genres: !text(&self.genres, cx).is_empty(),
            has_release_date: self.original.release_date.is_some(),
            has_description: self.original.description.is_some(),
            has_series,
            has_themes,
            has_art: ART_SLOTS.map(|kind| self.effective_art(kind).is_some()),
        };
        let weak = cx.entity().downgrade();
        let on_done = Rc::new(
            move |outcome: MetadataFetchOutcome, window: &mut Window, cx: &mut App| {
                if let Err(e) = weak.update(cx, |this, cx| {
                    this.fetcher = None;
                    match outcome {
                        MetadataFetchOutcome::Applied(data) => {
                            this.apply_fetched(*data, window, cx);
                        }
                        MetadataFetchOutcome::SearchWeb(query) => {
                            this.find_art_with_source(
                                ArtKind::Cover,
                                Some(&query),
                                Some(ArtSource::Web),
                                window,
                                cx,
                            );
                            return;
                        }
                        MetadataFetchOutcome::Cancelled => {}
                    }
                    cx.notify();
                }) {
                    tracing::debug!(
                        "edit game dialog closed before metadata fetch finished: {e:#}"
                    );
                }
            },
        );
        self.fetcher =
            embed_metadata_fetcher(FetcherMode::EditGame, query, existing, on_done, window, cx);
        cx.notify();
    }

    fn apply_fetched(
        &mut self,
        data: FetchedMetadata,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let set = |input: &Entity<InputState>,
                   val: Option<String>,
                   w: &mut Window,
                   cx: &mut Context<Self>| {
            if let Some(v) = val {
                input.update(cx, |s, cx| s.set_value(v, w, cx));
            }
        };
        set(&self.title, data.title, window, cx);
        set(&self.developer, data.developer, window, cx);
        set(&self.publisher, data.publisher, window, cx);
        set(&self.genres, data.genres.map(|g| g.join(", ")), window, cx);
        let has_structured_pin = data.steam_app_id.is_some()
            || data.igdb_id.is_some()
            || data.gamedb_id.is_some()
            || data.launchbox_id.is_some()
            || data.lutris_slug.is_some();
        if has_structured_pin {
            self.pending_steam_link = data.steam_app_id;
            self.pending_igdb_id = data.igdb_id;
            self.pending_fetched_extra.gamedb_id = data.gamedb_id;
            self.pending_fetched_extra.launchbox_id = data.launchbox_id;
            self.pending_fetched_extra.lutris_slug = data.lutris_slug;
        }
        if data.release_date.is_some() {
            self.pending_fetched_extra.release_date = data.release_date;
        }
        if data.description.is_some() {
            self.pending_fetched_extra.description = data.description;
        }
        if data.series.is_some() {
            self.pending_fetched_extra.series = data.series;
        }
        if data.themes.is_some() {
            self.pending_fetched_extra.themes = data.themes;
        }
        if data.screenshots.is_some() {
            self.pending_fetched_extra.screenshots = data.screenshots;
        }
        for (ix, url) in data.art.into_iter().enumerate() {
            if let Some(u) = url {
                self.art[ix] = Some(u);
            }
        }
        if !data.matched_name.is_empty() {
            let msg = t_args(
                "library.meta_fetch.applied_toast",
                &[("name", &data.matched_name)],
            );
            window.push_notification(Toast::success(msg).build(cx), cx);
        }
    }

    fn find_art(&mut self, kind: ArtKind, window: &mut Window, cx: &mut Context<Self>) {
        self.find_art_with_source(kind, None, None, window, cx);
    }

    fn find_art_with_source(
        &mut self,
        kind: ArtKind,
        custom_query: Option<&str>,
        initial_source: Option<ArtSource>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = custom_query
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| Some(text(&self.title, cx)).filter(|t| !t.is_empty()))
            .unwrap_or_else(|| self.original.title.clone());
        let id = self.id.clone();
        let weak = cx.entity().downgrade();
        let on_done = Rc::new(
            move |picked: Option<String>, window: &mut Window, cx: &mut App| {
                if let Err(e) = weak.update(cx, |this, cx| {
                    if let Some(url) = picked {
                        this.art[Self::slot_index(kind)] = Some(url);
                    }
                    this.picker = None;
                    this.title.focus_handle(cx).focus(window, cx);
                    cx.notify();
                }) {
                    tracing::debug!("edit game dialog closed before art picker finished: {e:#}");
                }
            },
        );
        let req = ArtPickerRequest {
            kind,
            game_id: Some(id),
            query: title,
            initial_source,
        };
        self.picker = embed_art_picker(req, on_done, window, cx);
        cx.notify();
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (overrides, meta, steam_link, igdb_id, extra, b, id) = (
            self.entered_overrides(cx),
            self.entered_metadata(cx),
            self.pending_steam_link,
            self.pending_igdb_id,
            self.pending_fetched_extra.clone(),
            backend(cx),
            self.id.clone(),
        );
        irori_ui::state::run_infallible(cx, async move {
            b.set_game_overrides(&id, overrides).await;
            if !meta.is_empty() {
                let (ids, writer) = (vec![id.clone()], b.clone());
                let _ = b
                    .spawn_blocking(move || writer.userdata.set_metadata(&ids, &meta))
                    .await;
            }
            if let Some(app_id) = steam_link
                && id.runner != Runner::Steam
            {
                b.set_steam_link(&id, Some(app_id.to_string()));
            }
            if let Some(igdb) = igdb_id {
                b.set_igdb_match(&id, Some(igdb.to_string()));
            }
            if extra != irori_services::FetchedApply::default() {
                b.apply_fetched_metadata(&id, extra).await;
            }
        })
        .detach();
        window.close_dialog(cx);
    }

    fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let updates = [
            (&self.title, self.original.title.clone()),
            (
                &self.developer,
                self.original.developer.clone().unwrap_or_default(),
            ),
            (
                &self.publisher,
                self.original.publisher.clone().unwrap_or_default(),
            ),
            (&self.genres, self.original.genres.join(", ")),
        ];
        for (input, val) in updates {
            input.update(cx, |s, cx| s.set_value(val, window, cx));
        }
        self.art = Default::default();
        self.preview_video = None;
        self.preview_audio = None;
        self.video_probe = SlotProbe::default();
        self.audio_probe = SlotProbe::default();
        self.existing_game_modes = None;
        self.existing_cleared_art.clear();
        self.pending_steam_link = None;
        self.pending_igdb_id = None;
        self.pending_fetched_extra = irori_services::FetchedApply::default();
        cx.notify();
    }

    fn browse(&mut self, kind: ArtKind, window: &mut Window, cx: &mut Context<Self>) {
        let picked = pick_path(false, t("library.edit.select_image"), cx);
        cx.spawn_in(window, async move |this, cx| {
            let Some(path) = picked.await else { return };
            let value = if kind == ArtKind::Icon
                && path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
            {
                let Ok(task) = cx.update(|_, cx| {
                    irori_ui::run(cx, async move {
                        irori_extras::shortcuts::icon::extract_custom_exe_icon(&path).await
                    })
                }) else {
                    return;
                };
                match task.await {
                    Ok(png) => png.to_string_lossy().into_owned(),
                    Err(e) => {
                        this.update_in(cx, |_, window, cx| {
                            irori_ui::toast::notify_error(
                                t("library.edit.select_image"),
                                &e,
                                window,
                                cx,
                            );
                        })
                        .ok();
                        return;
                    }
                }
            } else {
                path.to_string_lossy().into_owned()
            };
            this.update_in(cx, |this, _, cx| {
                this.art[Self::slot_index(kind)] = Some(value);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

fn preserve_cleared_art(
    existing: &BTreeSet<ArtSlotKind>,
    vals: [&str; 6],
) -> BTreeSet<ArtSlotKind> {
    const SLOT_KINDS: [ArtSlotKind; 6] = [
        ArtSlotKind::Cover,
        ArtSlotKind::Square,
        ArtSlotKind::Wide,
        ArtSlotKind::Background,
        ArtSlotKind::Logo,
        ArtSlotKind::Icon,
    ];
    existing
        .iter()
        .copied()
        .filter(|k| {
            let ix = SLOT_KINDS.iter().position(|s| s == k).unwrap_or(0);
            vals[ix].trim().is_empty()
        })
        .collect()
}

#[path = "edit_game_media.rs"]
mod media;
#[path = "edit_game_ui.rs"]
mod ui;

/// Open the unified artwork and details editor of a game. Sideloaded apps open
/// their own edit dialog.
pub fn open_edit_game_dialog(id: &GameId, window: &mut Window, cx: &mut App) {
    open_edit_game_dialog_tab(id, EditTab::Artwork, window, cx);
}

/// Open `Edit details` directly on `tab` (`Artwork` or `Details`).
pub fn open_edit_game_dialog_tab(id: &GameId, tab: EditTab, window: &mut Window, cx: &mut App) {
    if id.runner == Runner::Sideload {
        open_edit_app_dialog(id.app_name.to_string(), window, cx);
        return;
    }
    let b = backend(cx);
    let Some(original) = b
        .store(id.runner)
        .and_then(|s| s.game(&id.app_name))
        .or_else(|| b.game(id))
    else {
        return;
    };
    let display = models(cx)
        .library
        .read(cx)
        .snapshot
        .get(id)
        .cloned()
        .unwrap_or_else(|| original.clone());
    let view = cx.new(|cx| EditGameDialog::new(id.clone(), original, display, tab, window, cx));
    show(view, window, cx);
}

fn show(view: Entity<EditGameDialog>, window: &mut Window, cx: &mut App) {
    let width = clamped_modal_width(46.0, window);
    let focus = Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        if focus.replace(false) {
            view.read(cx).title.focus_handle(cx).focus(window, cx);
        }
        let title = view.read(cx).dialog_title(cx);
        dialog.title(title).w(width).child(view.clone())
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overrides_skip_unchanged_fields() {
        let original = GameInfo {
            title: "Hades".into(),
            art_cover: Some("https://cdn/cover.jpg".into()),
            ..Default::default()
        };
        let o = overrides_for(
            &original,
            " Hades ",
            ["https://cdn/cover.jpg", "", "", "", "", ""],
            None,
        );
        assert!(o.is_empty());
        let o = overrides_for(
            &original,
            "Hades II",
            [" /home/me/cover.png ", "", "", "", "", ""],
            None,
        );
        assert_eq!(o.title.as_deref(), Some("Hades II"));
        assert_eq!(o.art_cover.as_deref(), Some("/home/me/cover.png"));
        assert_eq!(
            overrides_for(&original, "  ", ["", "", "", "", "", ""], None).title,
            None
        );
    }

    #[test]
    fn overrides_cover_background_logo_and_preserve_modes() {
        let original = GameInfo {
            title: "Hades".into(),
            art_logo: Some("https://cdn/logo.png".into()),
            ..Default::default()
        };
        let art = [
            "",
            "",
            "/home/me/wide.jpg",
            "/home/me/hero.jpg",
            "https://cdn/logo.png",
            "https://cdn2.steamgriddb.com/icon/hades.png",
        ];
        let o = overrides_for(
            &original,
            "Hades",
            art,
            Some(vec![GameMode::Single, GameMode::Coop]),
        );
        assert_eq!(o.art_wide.as_deref(), Some("/home/me/wide.jpg"));
        assert_eq!(o.art_background.as_deref(), Some("/home/me/hero.jpg"));
        assert_eq!(o.art_logo, None);
        assert_eq!(
            o.art_icon.as_deref(),
            Some("https://cdn2.steamgriddb.com/icon/hades.png")
        );
        assert_eq!(o.game_modes, Some(vec![GameMode::Single, GameMode::Coop]));
    }

    #[test]
    fn cleared_art_tombstones_survive_unrelated_edits_and_clear_on_fill() {
        let mut existing = BTreeSet::new();
        existing.insert(ArtSlotKind::Logo);
        existing.insert(ArtSlotKind::Icon);
        // Logo stays empty (tombstone preserved); Icon gets filled (tombstone removed).
        let kept = preserve_cleared_art(&existing, ["", "", "", "", "", "https://cdn/icon.png"]);
        assert!(kept.contains(&ArtSlotKind::Logo));
        assert!(!kept.contains(&ArtSlotKind::Icon));
    }
}
