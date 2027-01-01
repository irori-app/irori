//! Check just the selected game. Keep the original launch continuation (including
//! log, vanilla and launch-option choices) until the user decides.
use super::steam_launch_bar::{SaveStatus, compose_for_ui_with_extras, save_to_steam_with_compat};
use futures::channel::oneshot;
use gpui_kit::component::WindowExt as _;
use gpui_kit::{App, IntoElement, ParentElement, Task, Window, div};
use irori_core::{GameId, Runner};
use irori_services::steam_launch_compose::{SteamLaunchScope, SteamProposal, propose_steam_line};
use irori_settings_schema::steam_sync::SteamEdit;
use irori_ui::{
    backend,
    components::{
        CapsuleBtn, CapsuleBtnExt as _, ModalShellSpec, close_modal_button, modal_footer,
        open_modal_shell,
    },
    i18n::t,
    models,
};
use std::{collections::HashMap, rc::Rc, sync::Arc};

/// Uncommitted Proton choices, scoped to this application session.
#[derive(Default)]
pub struct Drafts(pub HashMap<GameId, Option<String>>);
impl gpui_kit::Global for Drafts {}

#[derive(Default)]
struct Skipped(Option<(GameId, SteamEdit)>);
impl gpui_kit::Global for Skipped {}

pub fn check(id: &GameId, window: &mut Window, cx: &mut App) -> Option<Task<bool>> {
    if id.runner != Runner::Steam {
        return None;
    }
    let app = &models(cx).settings.read(cx).app;
    if app.steam_use_aurelia && app.steam_aurelia_launch {
        return None;
    }
    let steam = irori_ui::store_ports::steam_port(cx)?;
    let b = backend(cx);
    let lookup = id.clone();
    let load = irori_ui::run(cx, async move {
        let state = steam.launch_options(&lookup.app_name).await?;
        Ok((state, b.load_steam_launch_extras(&lookup).await))
    });
    let id = id.clone();
    Some(window.spawn(cx, async move |cx| {
        // Never block an otherwise playable game on unavailable Steam files.
        let Ok((expected, extras)) = load.await else {
            return true;
        };
        let decision = cx.update(|w, cx| {
            let comp =
                compose_for_ui_with_extras(&SteamLaunchScope::PerGame(id.clone()), &extras, cx);
            let compat = cx.default_global::<Drafts>().0.get(&id).cloned();
            let proposal = propose_steam_line(&expected, &comp, &extras);
            let review = matches!(proposal, SteamProposal::Review(_));
            let launch = match proposal {
                SteamProposal::Current if compat.is_none() => return None,
                SteamProposal::Current => None,
                SteamProposal::Review(line) | SteamProposal::Apply(line) => Some(line),
            };
            let edit = SteamEdit {
                expected,
                launch,
                managed: true,
                compat,
            };
            if cx
                .default_global::<Skipped>()
                .0
                .as_ref()
                .is_some_and(|(game, last)| game == &id && last == &edit)
            {
                return None;
            }
            let (send, recv) = oneshot::channel();
            let send = Arc::new(parking_lot::Mutex::new(Some(send)));
            let title = backend(cx)
                .game(&id)
                .map(|g| g.title.clone())
                .unwrap_or_else(|| id.app_name.to_string());
            let spec = ModalShellSpec::new(title.into(), 34.);
            let body = Rc::new(move |_: &mut Window, _: &mut App| {
                div()
                    .child(if review {
                        t("settings.steam_launch.review")
                    } else {
                        t("settings.steam_launch.before_play")
                    })
                    .into_any_element()
            });
            let footer = Rc::new(move |_: &mut Window, cx: &mut App| {
                let (skip_id, skip_edit, skip_tx) = (id.clone(), edit.clone(), send.clone());
                let skip = CapsuleBtn::outline("steam-play-anyway", t("game.prepare.play_anyway"))
                    .md()
                    .on_press(move |_, w, cx| {
                        cx.default_global::<Skipped>().0 =
                            Some((skip_id.clone(), skip_edit.clone()));
                        w.close_dialog(cx);
                        if let Some(tx) = skip_tx.lock().take() {
                            if tx.send(true).is_err() {
                                tracing::debug!("launch request dismissed");
                            }
                        }
                    });
                let (id, edit, comp, send) = (id.clone(), edit.clone(), comp.clone(), send.clone());
                let apply = CapsuleBtn::primary(
                    "steam-play-apply",
                    if review {
                        t("settings.setup.review")
                    } else {
                        t("settings.steam_bar.save_to_steam")
                    },
                )
                .md()
                .on_press(move |_, w, cx| {
                    w.close_dialog(cx);
                    if review {
                        irori_ui::navigate(
                            irori_ui::Route::GameSettings(id.clone(), "launch".into()),
                            cx,
                        );
                        return;
                    }
                    let (tx, game) = (send.clone(), id.clone());
                    let on_saved = Arc::new(move |status, _, _: &mut Window, cx: &mut App| {
                        if status == SaveStatus::SourceChanged {
                            return;
                        }
                        cx.default_global::<Drafts>().0.remove(&game);
                        cx.default_global::<Skipped>().0 = None;
                        if let Some(tx) = tx.lock().take() {
                            if tx.send(true).is_err() {
                                tracing::debug!("launch request dismissed");
                            }
                        }
                    });
                    save_to_steam_with_compat(
                        id.clone(),
                        edit.clone(),
                        edit.launch.is_some().then(|| comp.clone()),
                        Some(on_saved),
                        w,
                        cx,
                    );
                });
                modal_footer(
                    None,
                    vec![
                        close_modal_button("steam-play-cancel", t("settings.common.cancel")),
                        skip.into_any_element(),
                        apply.into_any_element(),
                    ],
                    cx,
                )
            });
            open_modal_shell(spec, body, Some(footer), w, cx);
            Some(recv)
        });
        match decision {
            Ok(Some(recv)) => recv.await.unwrap_or(false),
            Ok(None) => true,
            Err(_) => false,
        }
    }))
}

/// Common desktop launch path. A cancelled prompt is not a launch failure.
pub fn launch(
    id: &GameId,
    params: irori_services::LaunchParams,
    window: &mut Window,
    cx: &mut App,
) -> Task<anyhow::Result<bool>> {
    let gate = check(id, window, cx);
    let id = id.clone();
    window.spawn(cx, async move |cx| {
        if let Some(gate) = gate
            && !gate.await
        {
            return Ok(false);
        }
        let task = cx.update(|_, cx| {
            irori_ui::ambient_media::hold_for_launch(id.clone(), cx);
            let b = backend(cx);
            irori_ui::run(cx, async move { b.launch_with(&id, params).await })
        })?;
        task.await.map(|()| true)
    })
}

/// Include both games the backend watches and sessions reported to the UI.
pub fn running(cx: &App, matches: impl Fn(&GameId) -> bool) -> Option<GameId> {
    let status = models(cx).statuses.read(cx);
    backend(cx)
        .running_games()
        .into_iter()
        .chain(status.playing().cloned())
        .find(matches)
}
