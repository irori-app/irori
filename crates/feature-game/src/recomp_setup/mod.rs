//! BYOD ROM/ISO setup, one-time first-run guidance for `self`-setup ports,
//! executable fallback picker, and Game Page status card for `Runner::Recomp`.

mod byod;
mod guides;

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, ElementId, Entity, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, Window, div,
};
use irori_core::{GameId, Runner};
use irori_services::LaunchParams;
use irori_ui::components::{CAPSULE_RADIUS, ModalShellSpec, Pill, PillTone, open_modal_shell};
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::recomp::{
    ByodState, FileMode, InstalledPcGame, RecompLaunchError, RecompPort, RecompStatus, RomCandidate,
};
use irori_ui::surface::{surface, surface_inset};
use irori_ui::theme::UiColors;
use irori_ui::{BackendTask, models};

use crate::hooks::{CompatibilityInfo, ReviewScore, SteamDeckStatus};
use crate::ops::{notify_error, notify_success, play_with_direct};

pub(crate) use byod::open_byod_dialog;
pub(crate) use guides::{open_exe_picker_dialog, open_first_run_dialog};

/// Give the game screens the [`RecompPort`] handle.
pub fn install_recomp_store(store: Arc<dyn RecompPort>, cx: &mut App) {
    irori_ui::store_ports::install_recomp_port(Some(store), cx);
}

pub(crate) fn recomp_store(cx: &App) -> Option<Arc<dyn RecompPort>> {
    irori_ui::store_ports::recomp_port(cx)
}

fn recomp_status(id: &GameId, cx: &App) -> Option<RecompStatus> {
    (id.runner == Runner::Recomp)
        .then(|| recomp_store(cx)?.recomp_status(&id.app_name))
        .flatten()
}

pub(super) fn open_recomp_modal<V: Render + 'static>(
    title: SharedString,
    view: Entity<V>,
    window: &mut Window,
    cx: &mut App,
) {
    open_modal_shell(
        ModalShellSpec::new(title, 44.0),
        Rc::new(move |_, _| view.clone().into_any_element()),
        None,
        window,
        cx,
    );
}

pub(super) fn suggest_copies_task(
    app: std::sync::Arc<str>,
    cx: &App,
) -> Option<BackendTask<anyhow::Result<Vec<RomCandidate>>>> {
    let store = recomp_store(cx)?;
    let pc = InstalledPcGame::collect_from_library(&models(cx).library.read(cx).snapshot.games);
    Some(irori_ui::run(cx, async move {
        Ok(store.suggest_copies(&app, pc).await)
    }))
}

pub(super) fn run_recomp_save<V: 'static, T: 'static>(
    task: BackendTask<anyhow::Result<T>>,
    id: GameId,
    launch_after: Option<LaunchParams>,
    (ok_msg, err_msg): (SharedString, SharedString),
    on_err: fn(&mut V),
    window: &mut Window,
    cx: &mut Context<V>,
) {
    cx.spawn_in(window, async move |this, cx| {
        let res = task.await;
        let _ = cx.update(|w, cx| match res {
            Ok(_) => finish_or_launch(&id, launch_after, Some(ok_msg), w, cx),
            Err(e) => {
                let _ = this.update(cx, |this, cx| {
                    on_err(this);
                    cx.notify();
                });
                notify_error(err_msg, &e, w, cx);
            }
        });
    })
    .detach();
}

pub(super) fn finish_or_launch(
    id: &GameId,
    launch_after: Option<LaunchParams>,
    ok_msg: Option<SharedString>,
    window: &mut Window,
    cx: &mut App,
) {
    window.close_dialog(cx);
    if let Some(params) = launch_after {
        play_with_direct(id, params, window, cx).detach();
    } else if let Some(msg) = ok_msg {
        notify_success(msg, window, cx);
    }
}

pub(super) fn muted_xs(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_xs()
        .text_color(UiColors::of(cx).muted)
        .child(text.into())
}

pub(super) fn scanning_row(label: SharedString, cx: &App) -> Div {
    h_flex()
        .gap_2()
        .items_center()
        .child(Spinner::new().small())
        .child(muted_xs(label, cx))
}

fn cap_btn(id: impl Into<ElementId>, label: SharedString) -> Button {
    Button::new(id).small().rounded(CAPSULE_RADIUS).label(label)
}

pub(super) fn btn_primary(id: impl Into<ElementId>, label: SharedString) -> Button {
    cap_btn(id, label).primary()
}

pub(super) fn btn_outline(id: impl Into<ElementId>, label: SharedString) -> Button {
    cap_btn(id, label).outline()
}

pub(super) fn btn_ghost(id: impl Into<ElementId>, label: SharedString) -> Button {
    cap_btn(id, label).ghost()
}

pub(super) fn open_folder_btn(id: &'static str, path: PathBuf, outline: bool) -> Button {
    let base = if outline {
        btn_outline(id, t("game.recomp.page.open_folder"))
    } else {
        btn_ghost(id, t("game.recomp.page.open_folder")).xsmall()
    };
    base.icon(IconName::FolderOpen).on_click(move |_, _, _| {
        let _ = open::that_detached(&path);
    })
}

pub(super) fn candidate_row(
    title: SharedString,
    subtitle: Option<SharedString>,
    action: Button,
    cx: &App,
) -> Div {
    let text = match subtitle {
        Some(sub) => v_flex()
            .flex_1()
            .min_w_0()
            .gap_0p5()
            .child(div().text_xs().font_medium().truncate().child(title))
            .child(muted_xs(sub, cx).truncate())
            .into_any_element(),
        None => div()
            .flex_1()
            .min_w_0()
            .text_xs()
            .truncate()
            .child(title)
            .into_any_element(),
    };
    surface_inset(cx)
        .flex()
        .items_center()
        .px_3()
        .py_2()
        .gap_2()
        .child(text)
        .child(action.flex_shrink_0())
}

/// Intercepts a Recomp launch before spawning if the port is `self`-managed
/// and its one-time first-run instructions have not been shown yet.
pub fn intercept_before_launch(
    id: &GameId,
    params: &LaunchParams,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let Some(status) = recomp_status(id, cx) else {
        return false;
    };
    if status.file_mode == FileMode::SelfManaged && !status.first_run_shown {
        open_first_run_dialog(id.clone(), status, Some(params.clone()), window, cx);
        return true;
    }
    false
}

/// Handles typed Recomp launch errors (missing BYOD ROM/ISO or missing
/// executable) by opening the corresponding guided 1-click setup modal.
pub fn resolve_launch_error(
    id: &GameId,
    params: LaunchParams,
    error: &anyhow::Error,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let Some(store) = recomp_store(cx) else {
        return false;
    };
    let Some(status) = recomp_status(id, cx) else {
        return false;
    };
    match store.classify_launch_error(error) {
        Some(RecompLaunchError::FilesMissing) => {
            open_byod_dialog(id.clone(), status, Some(params), window, cx);
            true
        }
        Some(RecompLaunchError::ExecutableMissing) => {
            open_exe_picker_dialog(id.clone(), status, Some(params), window, cx);
            true
        }
        None => false,
    }
}

/// Enrich `info` with IGDB score/link and Steam Deck handheld reports cached
/// in the Recomp catalog (zero extra network calls). Returns whether anything
/// was added.
pub(crate) fn merge_compat(id: &GameId, info: &mut CompatibilityInfo, cx: &App) -> bool {
    let Some(status) = recomp_status(id, cx) else {
        return false;
    };
    let mut changed = false;
    if let Some((score, url)) = status.igdb_score
        && !info.scores.iter().any(|s| s.source == "IGDB")
    {
        info.scores.push(ReviewScore::new("IGDB", score, url));
        changed = true;
    }
    if status.steam_deck_supported
        && matches!(info.steam_deck, None | Some(SteamDeckStatus::Unknown))
    {
        info.steam_deck = Some(SteamDeckStatus::Playable);
        changed = true;
    }
    changed
}

fn format_compact_count(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}k", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

fn render_port_meta_tags(status: &RecompStatus) -> Option<AnyElement> {
    let mut pills = Vec::new();
    if let Some(author) = &status.port_author {
        pills.push(t_args("game.recomp.page.port_by", &[("author", author)]));
    }
    if let Some(license) = &status.license {
        pills.push(SharedString::from(license.clone()));
    }
    if let Some(stars) = status.stars {
        pills.push(format!("{} ★", format_compact_count(stars)).into());
    }
    if let Some(downloads) = status.downloads {
        let count = format_compact_count(downloads);
        pills.push(t_args("game.recomp.page.downloads", &[("count", &count)]));
    }
    (!pills.is_empty()).then(|| {
        h_flex()
            .flex_wrap()
            .gap_1p5()
            .children(pills.into_iter().map(Pill::neutral))
            .into_any_element()
    })
}

fn render_player_note(status: &RecompStatus, cx: &App) -> Option<AnyElement> {
    let note = status
        .player_note
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    let text = t_args("game.recomp.page.first_run_note", &[("note", note)]);
    Some(
        h_flex()
            .items_start()
            .gap_2()
            .pt_1()
            .child(
                div().pt_0p5().flex_shrink_0().child(
                    Icon::new(IconName::Info)
                        .xsmall()
                        .text_color(UiColors::of(cx).muted),
                ),
            )
            .child(muted_xs(text, cx).flex_1().min_w_0())
            .into_any_element(),
    )
}

fn title_row(title: SharedString, pill: Option<Pill>) -> AnyElement {
    h_flex()
        .items_center()
        .gap_2()
        .child(div().text_sm().font_semibold().child(title))
        .when_some(pill, |r, p| r.child(p))
        .into_any_element()
}

/// Compact status / first-run guide card rendered at the top of the About tab
/// for installed `Runner::Recomp` games.
pub(crate) fn render_game_page_card(id: &GameId, cx: &App) -> Option<AnyElement> {
    let status = recomp_status(id, cx)?;

    if !status.has_executable {
        let (id_p, st_p) = (id.clone(), status.clone());
        let pick_btn = btn_primary("recomp-page-pick-exe", t("game.recomp.page.choose_exe"))
            .icon(IconName::AppWindow)
            .on_click(move |_, w, cx| {
                open_exe_picker_dialog(id_p.clone(), st_p.clone(), None, w, cx);
            });
        return Some(
            v_flex()
                .gap_2p5()
                .child(
                    Alert::warning("recomp-page-no-exe", t("game.recomp.page.no_exe_body"))
                        .title(t("game.recomp.page.no_exe_title")),
                )
                .child(h_flex().child(pick_btn))
                .into_any_element(),
        );
    }

    let meta_tags = render_port_meta_tags(&status);
    let note = render_player_note(&status, cx);
    let (id_c, st_c) = (id.clone(), status.clone());

    let (header, body, show_note, actions) = match &status.byod {
        ByodState::Pending => {
            let req = status
                .requirement
                .clone()
                .unwrap_or_else(|| t("game.recomp.byod.default_requirement").to_string());
            let btn = btn_primary("recomp-page-setup-byod", t("game.recomp.page.setup_files"))
                .icon(IconName::FolderOpen)
                .on_click(move |_, w, cx| {
                    open_byod_dialog(id_c.clone(), st_c.clone(), None, w, cx)
                });
            (
                title_row(
                    t("game.recomp.page.pending_title"),
                    Some(Pill::tonal(
                        t("game.recomp.page.setup_needed"),
                        PillTone::Warning,
                    )),
                ),
                Some(muted_xs(req, cx).into_any_element()),
                true,
                Some(h_flex().pt_0p5().child(btn).into_any_element()),
            )
        }
        ByodState::Linked { source, .. } => {
            let folder = Path::new(source)
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| PathBuf::from(source));
            let change = btn_outline("recomp-page-change-byod", t("game.recomp.page.change_file"))
                .xsmall()
                .icon(IconName::FolderInput)
                .on_click(move |_, w, cx| {
                    open_byod_dialog(id_c.clone(), st_c.clone(), None, w, cx)
                });
            let open_dir = open_folder_btn("recomp-page-open-rom-dir", folder, false);
            (
                title_row(
                    t("game.recomp.page.linked_title"),
                    Some(Pill::tonal(t("game.recomp.page.ready"), PillTone::Success)),
                ),
                Some(muted_xs(source.clone(), cx).truncate().into_any_element()),
                true,
                Some(
                    h_flex()
                        .gap_2()
                        .child(change)
                        .child(open_dir)
                        .into_any_element(),
                ),
            )
        }
        ByodState::NotNeeded if status.file_mode == FileMode::SelfManaged => {
            let summary = status
                .requirement
                .clone()
                .or_else(|| status.player_note.clone())
                .unwrap_or_else(|| t("game.recomp.first_run.default_body").to_string());
            let guide_btn = btn_outline("recomp-page-open-guide", t("game.recomp.page.view_guide"))
                .xsmall()
                .on_click(move |_, w, cx| {
                    open_first_run_dialog(id_c.clone(), st_c.clone(), None, w, cx);
                });
            let header = h_flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .child(t("game.recomp.page.guide_title")),
                )
                .child(guide_btn)
                .into_any_element();
            (
                header,
                Some(muted_xs(summary, cx).into_any_element()),
                false,
                None,
            )
        }
        ByodState::NotNeeded => {
            if meta_tags.is_none() && note.is_none() {
                return None;
            }
            (
                title_row(t("game.recomp.page.port_title"), None),
                None,
                true,
                None,
            )
        }
    };

    Some(
        surface(cx)
            .gap_2p5()
            .child(header)
            .children(meta_tags)
            .children(body)
            .when(show_note, |c| c.children(note))
            .children(actions)
            .into_any_element(),
    )
}
