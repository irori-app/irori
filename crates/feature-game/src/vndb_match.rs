//! "Change VNDB match": search VNDB by name and pick the visual novel whose
//! details fill the page (each result with its year, another of its names
//! and its cover when VNDB flags it safe), say it isn't on VNDB, or go
//! back to finding one by title. The choice is the per-game setting
//! `iroriVndbId`.

use std::rc::Rc;

use gpui_kit::{App, SharedString, Window};
use irori_core::GameId;
use irori_extras::vndb::{VNDB_NONE, VndbNovel};
use irori_ui::components::match_dialog::{
    MatchCandidate, MatchDialogLabels, MatchDialogSpec, open_match_dialog,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, run};

pub use crate::igdb_match::OnChosen;

/// Open "Change VNDB match" for `id`, its search filled with `title`.
pub fn open_vndb_match_dialog(
    id: GameId,
    title: String,
    on_chosen: OnChosen,
    window: &mut Window,
    cx: &mut App,
) {
    crate::i18n::register();
    let has_manual_override = !backend(cx).settings.game(&id).vndb_id.trim().is_empty();
    let heading = t_args("game.vndb.match_title", &[("title", &title)]);

    let spec = MatchDialogSpec {
        id_prefix: "vndb",
        initial_query: title,
        width_rems: 34.0,
        intro: None,
        labels: MatchDialogLabels {
            title: heading,
            search_placeholder: t("game.vndb.search_placeholder"),
            search_button: t("game.igdb.search"),
            searching: t("game.vndb.searching"),
            no_results: t("game.vndb.no_results"),
            search_failed_title: t("game.vndb.search_failed"),
            save_failed_title: None,
            none_button: t("game.vndb.no_match"),
            automatic_button: t("game.igdb.automatic"),
        },
        none_value: VNDB_NONE.to_owned(),
        has_manual_override,
        show_thumbnails: true,
        on_search: Rc::new(|query, cx| {
            let b = backend(cx);
            run(cx, async move {
                let found = b.search_vndb(&query).await?;
                Ok(found
                    .into_iter()
                    .map(|novel| {
                        let label = result_label(&novel);
                        let subtitle = novel
                            .other_titles
                            .into_iter()
                            .next()
                            .map(SharedString::from);
                        let thumbnail_url = novel.cover.map(|c| c.thumbnail);
                        MatchCandidate {
                            id: novel.id,
                            label,
                            subtitle,
                            thumbnail_url,
                            selected: false,
                        }
                    })
                    .collect())
            })
        }),
        on_save: Rc::new(move |choice, cx| {
            let b = backend(cx);
            let id = id.clone();
            run(cx, async move {
                let saver = b.clone();
                b.spawn_blocking(move || saver.set_vndb_match(&id, choice))
                    .await
                    .map_err(anyhow::Error::from)
            })
        }),
        on_saved: Some(on_chosen),
    };
    open_match_dialog(spec, window, cx);
}

/// How a search result reads: its title, with the release year when known.
fn result_label(novel: &VndbNovel) -> SharedString {
    match novel.release_year() {
        Some(year) => t_args(
            "game.igdb.result_year",
            &[("title", &novel.title), ("year", &year.to_string())],
        ),
        None => novel.title.clone().into(),
    }
}
