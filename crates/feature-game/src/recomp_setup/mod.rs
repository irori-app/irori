//! BYOD ROM/ISO setup, one-time first-run guidance for `self`-setup ports,
//! executable fallback picker, and Game Page status card for `Runner::Recomp`.

mod byod;
mod guides;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Global, IntoElement, ParentElement as _, SharedString, Styled as _, Window,
    div,
};
use irori_core::{GameId, Runner};
use irori_recomp::{
    ByodState, RecompExecutableMissing, RecompFilesMissing, RecompStatus, RecompStore,
};
use irori_recomp_api::FileMode;
use irori_services::LaunchParams;
use irori_ui::i18n::{t, t_args};

use crate::hooks::{CompatibilityInfo, ReviewScore, SteamDeckStatus};

pub(crate) use byod::open_byod_dialog;
pub(crate) use guides::{open_exe_picker_dialog, open_first_run_dialog};
struct RecompHandle(Arc<RecompStore>);
impl Global for RecompHandle {}

/// Give the game screens the concrete [`RecompStore`] handle.
pub fn install_recomp_store(store: Arc<RecompStore>, cx: &mut App) {
    cx.set_global(RecompHandle(store));
}

pub(crate) fn recomp_store(cx: &App) -> Option<Arc<RecompStore>> {
    cx.try_global::<RecompHandle>().map(|h| h.0.clone())
}

/// Intercepts a Recomp launch before spawning if the port is `self`-managed
/// and its one-time first-run instructions have not been shown yet.
pub fn intercept_before_launch(
    id: &GameId,
    params: &LaunchParams,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    if id.runner != Runner::Recomp {
        return false;
    }
    let Some(store) = recomp_store(cx) else {
        return false;
    };
    let Some(status) = store.recomp_status(&id.app_name) else {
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
    if id.runner != Runner::Recomp {
        return false;
    }
    let Some(store) = recomp_store(cx) else {
        return false;
    };
    if RecompFilesMissing::of(error).is_some()
        && let Some(status) = store.recomp_status(&id.app_name)
    {
        open_byod_dialog(id.clone(), status, Some(params), window, cx);
        return true;
    }
    if RecompExecutableMissing::of(error).is_some()
        && let Some(status) = store.recomp_status(&id.app_name)
    {
        open_exe_picker_dialog(id.clone(), status, Some(params), window, cx);
        return true;
    }
    false
}

/// Enrich `info` with IGDB score/link and Steam Deck handheld reports cached
/// in the Recomp catalog (zero extra network calls). Returns whether anything
/// was added.
pub(crate) fn merge_compat(id: &GameId, info: &mut CompatibilityInfo, cx: &App) -> bool {
    if id.runner != Runner::Recomp {
        return false;
    }
    let Some(store) = recomp_store(cx) else {
        return false;
    };
    let Some(status) = store.recomp_status(&id.app_name) else {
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
    let mut pills: Vec<SharedString> = Vec::new();
    if let Some(author) = &status.port_author {
        pills.push(t_args("game.recomp.page.port_by", &[("author", author)]));
    }
    if let Some(license) = &status.license {
        pills.push(SharedString::from(license.clone()));
    }
    if let Some(stars) = status.stars {
        pills.push(SharedString::from(format!(
            "{} ★",
            format_compact_count(stars)
        )));
    }
    if let Some(downloads) = status.downloads {
        let count = format_compact_count(downloads);
        pills.push(t_args("game.recomp.page.downloads", &[("count", &count)]));
    }
    (!pills.is_empty()).then(|| {
        h_flex()
            .flex_wrap()
            .gap_1p5()
            .children(
                pills
                    .into_iter()
                    .map(|p| Tag::secondary().xsmall().child(p)),
            )
            .into_any_element()
    })
}

fn render_player_note(status: &RecompStatus, muted: gpui_kit::Hsla) -> Option<AnyElement> {
    let note = status
        .player_note
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    Some(
        h_flex()
            .items_start()
            .gap_2()
            .pt_1()
            .child(
                div()
                    .pt_0p5()
                    .flex_shrink_0()
                    .child(Icon::new(IconName::Info).xsmall().text_color(muted)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_xs()
                    .text_color(muted)
                    .child(t_args("game.recomp.page.first_run_note", &[("note", note)])),
            )
            .into_any_element(),
    )
}

/// Compact status / first-run guide card rendered at the top of the About tab
/// for installed `Runner::Recomp` games.
pub(crate) fn render_game_page_card(id: &GameId, cx: &App) -> Option<AnyElement> {
    if id.runner != Runner::Recomp {
        return None;
    }
    let store = recomp_store(cx)?;
    let status = store.recomp_status(&id.app_name)?;

    if !status.has_executable {
        let id_pick = id.clone();
        let status_pick = status.clone();
        return Some(
            v_flex()
                .gap_2p5()
                .child(
                    Alert::warning("recomp-page-no-exe", t("game.recomp.page.no_exe_body"))
                        .title(t("game.recomp.page.no_exe_title")),
                )
                .child(
                    h_flex().child(
                        Button::new("recomp-page-pick-exe")
                            .primary()
                            .small()
                            .icon(IconName::AppWindow)
                            .label(t("game.recomp.page.choose_exe"))
                            .on_click(move |_, window, cx| {
                                open_exe_picker_dialog(
                                    id_pick.clone(),
                                    status_pick.clone(),
                                    None,
                                    window,
                                    cx,
                                );
                            }),
                    ),
                )
                .into_any_element(),
        );
    }

    let (border, bg, muted, radius) = {
        let theme = cx.theme();
        (
            theme.border,
            theme.group_box,
            theme.muted_foreground,
            theme.radius_lg,
        )
    };
    let meta_tags = render_port_meta_tags(&status);

    match &status.byod {
        ByodState::Pending => {
            let id_setup = id.clone();
            let status_setup = status.clone();
            let req = status
                .requirement
                .clone()
                .unwrap_or_else(|| t("game.recomp.byod.default_requirement").to_string());
            let note = render_player_note(&status, muted);
            Some(
                v_flex()
                    .p_4()
                    .gap_2p5()
                    .rounded(radius)
                    .border_1()
                    .border_color(border)
                    .bg(bg)
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .child(t("game.recomp.page.pending_title")),
                            )
                            .child(
                                Tag::warning()
                                    .xsmall()
                                    .child(t("game.recomp.page.setup_needed")),
                            ),
                    )
                    .children(meta_tags)
                    .child(div().text_xs().text_color(muted).child(req))
                    .children(note)
                    .child(
                        h_flex().pt_0p5().child(
                            Button::new("recomp-page-setup-byod")
                                .primary()
                                .small()
                                .icon(IconName::FolderOpen)
                                .label(t("game.recomp.page.setup_files"))
                                .on_click(move |_, window, cx| {
                                    open_byod_dialog(
                                        id_setup.clone(),
                                        status_setup.clone(),
                                        None,
                                        window,
                                        cx,
                                    );
                                }),
                        ),
                    )
                    .into_any_element(),
            )
        }
        ByodState::Linked { source, .. } => {
            let id_change = id.clone();
            let status_change = status.clone();
            let folder_to_open = Path::new(source)
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| PathBuf::from(source));
            let note = render_player_note(&status, muted);
            Some(
                v_flex()
                    .p_4()
                    .gap_2p5()
                    .rounded(radius)
                    .border_1()
                    .border_color(border)
                    .bg(bg)
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .child(t("game.recomp.page.linked_title")),
                            )
                            .child(Tag::success().xsmall().child(t("game.recomp.page.ready"))),
                    )
                    .children(meta_tags)
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .truncate()
                            .child(SharedString::from(source.clone())),
                    )
                    .children(note)
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                Button::new("recomp-page-change-byod")
                                    .outline()
                                    .xsmall()
                                    .icon(IconName::FolderInput)
                                    .label(t("game.recomp.page.change_file"))
                                    .on_click(move |_, window, cx| {
                                        open_byod_dialog(
                                            id_change.clone(),
                                            status_change.clone(),
                                            None,
                                            window,
                                            cx,
                                        );
                                    }),
                            )
                            .child(
                                Button::new("recomp-page-open-rom-dir")
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::FolderOpen)
                                    .label(t("game.recomp.page.open_folder"))
                                    .on_click(move |_, _, _| {
                                        let _ = open::that_detached(&folder_to_open);
                                    }),
                            ),
                    )
                    .into_any_element(),
            )
        }
        ByodState::NotNeeded if status.file_mode == FileMode::SelfManaged => {
            let id_guide = id.clone();
            let status_guide = status.clone();
            let summary = status
                .requirement
                .clone()
                .or_else(|| status.player_note.clone())
                .unwrap_or_else(|| t("game.recomp.first_run.default_body").to_string());
            Some(
                v_flex()
                    .p_4()
                    .gap_2p5()
                    .rounded(radius)
                    .border_1()
                    .border_color(border)
                    .bg(bg)
                    .child(
                        h_flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .child(t("game.recomp.page.guide_title")),
                            )
                            .child(
                                Button::new("recomp-page-open-guide")
                                    .outline()
                                    .xsmall()
                                    .label(t("game.recomp.page.view_guide"))
                                    .on_click(move |_, window, cx| {
                                        open_first_run_dialog(
                                            id_guide.clone(),
                                            status_guide.clone(),
                                            None,
                                            window,
                                            cx,
                                        );
                                    }),
                            ),
                    )
                    .children(meta_tags)
                    .child(div().text_xs().text_color(muted).child(summary))
                    .into_any_element(),
            )
        }
        ByodState::NotNeeded => {
            let note = render_player_note(&status, muted);
            if meta_tags.is_none() && note.is_none() {
                return None;
            }
            Some(
                v_flex()
                    .p_4()
                    .gap_2p5()
                    .rounded(radius)
                    .border_1()
                    .border_color(border)
                    .bg(bg)
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .child(t("game.recomp.page.port_title")),
                    )
                    .children(meta_tags)
                    .when_some(note, |v, el| v.child(el))
                    .into_any_element(),
            )
        }
    }
}
