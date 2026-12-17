//! "Change match" for IGDB: search IGDB by name and pick the game whose
//! details fill the page, say it isn't on IGDB, or go back to finding one
//! by title. The choice is the per-game setting `iroriIgdbId`.

use std::rc::Rc;

use gpui_kit::{App, SharedString, Window};
use irori_core::GameId;
use irori_extras::igdb::{IGDB_NONE, IgdbGame};
use irori_ui::components::match_dialog::{
    MatchCandidate, MatchDialogLabels, MatchDialogSpec, open_match_dialog,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, run};

/// Called once the user chose, so the page reads the game's details again.
pub type OnChosen = Rc<dyn Fn(&mut Window, &mut App)>;

/// Open "Change match" for `id`, its search filled with `title`.
pub fn open_igdb_match_dialog(
    id: GameId,
    title: String,
    on_chosen: OnChosen,
    window: &mut Window,
    cx: &mut App,
) {
    crate::i18n::register();
    let has_manual_override = !backend(cx).settings.game(&id).igdb_id.trim().is_empty();
    let heading = t_args("game.igdb.match_title", &[("title", &title)]);
    let save_id = id.clone();

    let spec = MatchDialogSpec {
        id_prefix: "igdb",
        initial_query: title,
        width_rems: 32.0,
        intro: None,
        labels: MatchDialogLabels {
            title: heading,
            search_placeholder: t("game.igdb.search_placeholder"),
            search_button: t("game.igdb.search"),
            searching: t("game.igdb.searching"),
            no_results: t("game.igdb.no_results"),
            search_failed_title: t("game.igdb.search_failed"),
            save_failed_title: None,
            none_button: t("game.igdb.no_match"),
            automatic_button: t("game.igdb.automatic"),
        },
        none_value: IGDB_NONE.to_owned(),
        has_manual_override,
        show_thumbnails: false,
        on_search: Rc::new(|query, cx| {
            let b = backend(cx);
            run(cx, async move {
                let found = b.search_igdb(&query).await?;
                Ok(found
                    .into_iter()
                    .map(|game| MatchCandidate {
                        id: game.id.to_string(),
                        label: result_label(&game),
                        subtitle: None,
                        thumbnail_url: None,
                        selected: false,
                    })
                    .collect())
            })
        }),
        on_save: Rc::new(move |choice, cx| {
            let b = backend(cx);
            let id = save_id.clone();
            run(cx, async move {
                let saver = b.clone();
                b.spawn_blocking(move || saver.set_igdb_match(&id, choice))
                    .await
                    .map_err(anyhow::Error::from)
            })
        }),
        on_saved: Some(on_chosen),
    };
    open_match_dialog(spec, window, cx);
}

/// How a search result reads: its name, with the release year when known.
pub(crate) fn result_label(game: &IgdbGame) -> SharedString {
    match game.release_year() {
        Some(year) => t_args(
            "game.igdb.result_year",
            &[("title", &game.name), ("year", &year.to_string())],
        ),
        None => game.name.clone().into(),
    }
}
