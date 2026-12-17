//! "Link to Steam": search Steam's store by name (or paste an app id or
//! store address) and pick the app whose tags, store details and ProtonDB
//! rating the game takes, say Steam doesn't sell it, or go back to finding
//! it on its own. The choice is the per-game setting `iroriSteamAppId`; the
//! game itself still starts as before.

use std::rc::Rc;

use gpui_kit::{App, SharedString, Window};
use irori_core::GameId;
use irori_services::{STEAM_NONE, SteamLink};
use irori_ui::components::match_dialog::{
    MatchCandidate, MatchDialogLabels, MatchDialogSpec, open_match_dialog,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models, run};

/// What the game's Steam link is, in a sentence.
pub(crate) fn describe(link: SteamLink) -> SharedString {
    let app = |id: u32| id.to_string();
    match link {
        SteamLink::Own(id) | SteamLink::Chosen(id) => {
            t_args("game.steam_link.chosen", &[("id", &app(id))])
        }
        SteamLink::Wiki(id) => t_args("game.steam_link.from_wiki", &[("id", &app(id))]),
        SteamLink::Title(id) => t_args("game.steam_link.from_title", &[("id", &app(id))]),
        SteamLink::NoneChosen => t("game.steam_link.none_chosen"),
        SteamLink::Unknown => t("game.steam_link.unknown"),
    }
}

/// Open "Link to Steam" for `id`, its search filled with the game's title.
/// The game page follows the change on its own.
pub fn open_steam_link_dialog(id: GameId, window: &mut Window, cx: &mut App) {
    crate::i18n::register();
    let Some(game) = models(cx).library.read(cx).snapshot.get(&id).cloned() else {
        return;
    };
    let title = game.title.clone();
    let link = backend(cx).steam_link(&game);
    let current = link.app_id();
    let heading = t_args("game.steam_link.title", &[("title", &title)]);

    let spec = MatchDialogSpec {
        id_prefix: "steam-link",
        initial_query: title,
        width_rems: 32.0,
        intro: Some((describe(link), t("game.steam_link.explain"))),
        labels: MatchDialogLabels {
            title: heading,
            search_placeholder: t("game.steam_link.search_placeholder"),
            search_button: t("game.steam_link.search"),
            searching: t("game.steam_link.searching"),
            no_results: t("game.steam_link.no_results"),
            search_failed_title: t("game.steam_link.search_failed"),
            save_failed_title: Some(t("game.steam_link.failed")),
            none_button: t("game.steam_link.none"),
            automatic_button: t("game.steam_link.automatic"),
        },
        none_value: STEAM_NONE.to_owned(),
        has_manual_override: link.is_chosen(),
        show_thumbnails: false,
        on_search: Rc::new(move |query, cx| {
            let b = backend(cx);
            run(cx, async move {
                let found = b.search_steam(&query).await?;
                Ok(found
                    .into_iter()
                    .take(12)
                    .map(|hit| MatchCandidate {
                        id: hit.id.to_string(),
                        label: format!("{} · {}", hit.name, hit.id).into(),
                        subtitle: None,
                        thumbnail_url: None,
                        selected: current == Some(hit.id),
                    })
                    .collect())
            })
        }),
        on_save: Rc::new(move |choice, cx| {
            let b = backend(cx);
            let id = id.clone();
            run(cx, async move {
                let saver = b.clone();
                b.spawn_blocking(move || saver.set_steam_link(&id, choice))
                    .await
                    .map_err(anyhow::Error::from)
            })
        }),
        on_saved: None,
    };
    open_match_dialog(spec, window, cx);
}
