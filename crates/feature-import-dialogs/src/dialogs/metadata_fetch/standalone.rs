//! Standalone `MetadataFetcher` modal (`open_metadata_fetch_dialog`): applies
//! chosen fields and silently pins matched source IDs directly via
//! [`Backend::apply_fetched_metadata`] with zero detour through `Edit details`.

use std::cell::Cell;

use gpui_kit::component::WindowExt as _;
use gpui_kit::{App, AppContext as _, ParentElement as _, Window};
use irori_core::{GameId, Runner};
use irori_services::FetchedApply;
use irori_ui::backend;
use irori_ui::components::clamped_modal_width;
use irori_ui::i18n::t;
use irori_ui::toast::Toast;

use super::super::steamgrid::{ArtKind, ArtKindExt as _, ArtPicker, ArtPickerEvent, ArtSource};
use super::{ExistingMetadata, FetchedMetadata, FetcherMode, MetadataFetchEvent, MetadataFetcher};

/// Convert a [`FetchedMetadata`] selection into a single atomic backend apply payload.
pub(crate) fn into_fetched_apply(data: FetchedMetadata) -> FetchedApply {
    let [cover, square, wide, bg, logo, icon] = data.art;
    FetchedApply {
        title: data.title,
        developer: data.developer,
        publisher: data.publisher,
        genres: data.genres,
        release_date: data.release_date,
        description: data.description,
        series: data.series,
        themes: data.themes,
        screenshots: data.screenshots,
        art_cover: cover,
        art_square: square,
        art_wide: wide,
        art_background: bg,
        art_logo: logo,
        art_icon: icon,
        steam_app_id: data.steam_app_id,
        igdb_id: data.igdb_id,
        gamedb_id: data.gamedb_id,
        launchbox_id: data.launchbox_id,
        lutris_slug: data.lutris_slug,
        vndb_id: data.vndb_id,
        wiki_url: data.wiki_url,
    }
}

/// Open the standalone "Download metadata" modal for `id`, saving directly on
/// `Apply` without opening `Edit details` or requiring a second `Save` click.
pub fn open_metadata_fetch_dialog(id: &GameId, window: &mut Window, cx: &mut App) {
    let b = backend(cx);
    let Some(game) = b.game(id) else {
        return;
    };
    let linked_steam_app = b.metadata.steam_link(&game).app_id();
    let (has_series, has_themes) = b.metadata.learned_series_and_themes(id);
    let existing = ExistingMetadata {
        game_id: Some(id.clone()),
        linked_steam_app,
        exe_path: irori_extras::shortcuts::icon::windows_program(&game),
        emulated: id.runner == Runner::Emulation,
        rom_system: game.system.clone(),
        has_title: !game.title.trim().is_empty(),
        has_developer: game
            .developer
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty()),
        has_publisher: game
            .publisher
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty()),
        has_genres: !game.genres.is_empty(),
        has_release_date: game
            .release_date
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty()),
        has_description: game
            .description
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty()),
        has_series,
        has_themes,
        has_art: [
            game.art_cover.is_some(),
            game.art_square.is_some(),
            game.art_wide.is_some(),
            game.art_background.is_some(),
            game.art_logo.is_some(),
            game.art_icon.is_some(),
        ],
    };

    let query = game.title.clone();
    let fetcher =
        cx.new(|cx| MetadataFetcher::new(FetcherMode::EditGame, &query, existing, window, cx));
    let target_id = id.clone();
    window
        .subscribe(
            &fetcher,
            cx,
            move |_, ev: &MetadataFetchEvent, window, cx| match ev {
                MetadataFetchEvent::Applied(data) => {
                    let b = backend(cx);
                    let id = target_id.clone();
                    let payload = into_fetched_apply((**data).clone());
                    irori_ui::state::run_infallible(cx, async move {
                        b.metadata.apply_fetched_metadata(&id, payload).await;
                    })
                    .detach();
                    window.close_dialog(cx);
                    window.push_notification(
                        Toast::success(t("library.meta_fetch.applied")).build(cx),
                        cx,
                    );
                }
                MetadataFetchEvent::SearchWeb(q) => {
                    let q = q.clone();
                    let id = target_id.clone();
                    window.close_dialog(cx);
                    open_standalone_web_cover(id, q, window, cx);
                }
                MetadataFetchEvent::Cancelled => {
                    window.close_dialog(cx);
                }
            },
        )
        .detach();

    let width = clamped_modal_width(44., window);
    let focus = Cell::new(true);
    irori_ui::components::open_dialog(window, cx, move |dialog, window, cx| {
        if focus.replace(false) {
            fetcher.update(cx, |f, cx| f.focus(window, cx));
        }
        dialog
            .title(t("library.meta_fetch.title"))
            .w(width)
            .on_ok(|_, _, _| false)
            .child(fetcher.clone())
    });
}

fn open_standalone_web_cover(id: GameId, query: String, window: &mut Window, cx: &mut App) {
    let picker = cx.new(|cx| {
        let mut p = ArtPicker::for_sideload(ArtKind::Cover, &query, window, cx);
        p.set_source(ArtSource::Web, cx);
        p
    });
    window
        .subscribe(&picker, cx, move |_, ev: &ArtPickerEvent, window, cx| {
            if let ArtPickerEvent::Picked(url) = ev {
                let b = backend(cx);
                let id = id.clone();
                let payload = FetchedApply {
                    art_cover: Some(url.clone()),
                    ..Default::default()
                };
                irori_ui::state::run_infallible(cx, async move {
                    b.metadata.apply_fetched_metadata(&id, payload).await;
                })
                .detach();
                window.push_notification(
                    Toast::success(t("library.meta_fetch.applied")).build(cx),
                    cx,
                );
            }
            window.close_dialog(cx);
        })
        .detach();
    let width = clamped_modal_width(40., window);
    let focus = Cell::new(true);
    irori_ui::components::open_dialog(window, cx, move |dialog, window, cx| {
        if focus.replace(false) {
            picker.update(cx, |p, cx| p.focus(window, cx));
        }
        dialog
            .title(ArtKind::Cover.title())
            .w(width)
            .on_ok(|_, _, _| false)
            .child(picker.clone())
    });
}
