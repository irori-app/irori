//! "Change match" for HowLongToBeat: search HLTB by name and pick the game
//! whose times the page shows, say it isn't on HLTB, or go back to finding
//! one on its own. The choice is the per-game setting `iroriHltbId`.

use std::rc::Rc;

use gpui_kit::{App, Window};
use irori_core::GameId;
use irori_extras::wiki::HLTB_NONE;
use irori_ui::components::match_dialog::{
    MatchCandidate, MatchDialogLabels, MatchDialogSpec, open_match_dialog,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, run};

/// Called once the user chose, so the page reads the game's times again.
pub type OnChosen = Rc<dyn Fn(&mut Window, &mut App)>;

/// Open "Change match" for `id`, its search filled with `title`.
pub fn open_hltb_match_dialog(
    id: GameId,
    title: String,
    on_chosen: OnChosen,
    window: &mut Window,
    cx: &mut App,
) {
    crate::i18n::register();
    let has_manual_override = !backend(cx).settings.game(&id).hltb_id.trim().is_empty();
    let heading = t_args("game.hltb.match_title", &[("title", &title)]);

    let spec = MatchDialogSpec {
        id_prefix: "hltb",
        initial_query: title,
        width_rems: 32.0,
        intro: None,
        labels: MatchDialogLabels {
            title: heading,
            search_placeholder: t("game.hltb.search_placeholder"),
            search_button: t("game.hltb.search"),
            searching: t("game.hltb.searching"),
            no_results: t("game.hltb.no_results"),
            search_failed_title: t("game.hltb.search_failed"),
            save_failed_title: None,
            none_button: t("game.hltb.no_match"),
            automatic_button: t("game.hltb.automatic"),
        },
        none_value: HLTB_NONE.to_owned(),
        has_manual_override,
        show_thumbnails: false,
        on_search: Rc::new(|query, cx| {
            let b = backend(cx);
            run(cx, async move {
                let found = b.search_hltb(&query).await?;
                Ok(found
                    .into_iter()
                    .filter_map(|item| {
                        let game_id = item.game_id?.to_string();
                        let name = item.game_name.unwrap_or_else(|| game_id.clone());
                        let label = match (item.release_year, item.main_story) {
                            (Some(year), hours) if hours > 0 => t_args(
                                "game.hltb.result_year_hours",
                                &[
                                    ("title", &name),
                                    ("year", &year.to_string()),
                                    ("hours", &hours.to_string()),
                                ],
                            ),
                            (Some(year), _) => t_args(
                                "game.hltb.result_year",
                                &[("title", &name), ("year", &year.to_string())],
                            ),
                            (None, _) => name.into(),
                        };
                        Some(MatchCandidate {
                            id: game_id,
                            label,
                            subtitle: None,
                            thumbnail_url: None,
                            selected: false,
                        })
                    })
                    .collect())
            })
        }),
        on_save: Rc::new(move |choice, cx| {
            let b = backend(cx);
            let id = id.clone();
            run(cx, async move {
                let saver = b.clone();
                b.spawn_blocking(move || saver.set_hltb_match(&id, choice))
                    .await
                    .map_err(anyhow::Error::from)
            })
        }),
        on_saved: Some(on_chosen),
    };
    open_match_dialog(spec, window, cx);
}
