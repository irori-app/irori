//! What a Lutris, Bottles, Faugus Launcher or Playnite import did: counts, the store
//! games to log in for, games that use the default Wine build, and every
//! game that was not imported with its reason. Shown after the import from
//! onboarding and Settings.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, WindowExt as _, v_flex};
use gpui_kit::{
    AnyElement, App, IntoElement, ParentElement as _, SharedString, Styled as _, Window, div, rems,
};

use irori_ui::hooks::{LutrisSkip, LutrisSummary};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::max_h_scroll;

/// The translated reason a game was not imported.
pub fn skip_reason(skip: &LutrisSkip) -> SharedString {
    let detail = skip.detail.clone().unwrap_or_default();
    match skip.reason.as_str() {
        "notInstalled" => t("ui.lutris.reason.not_installed"),
        "noRunner" => t("ui.lutris.reason.no_runner"),
        "unknownRunner" => t_args("ui.lutris.reason.unknown_runner", &[("runner", &detail)]),
        "missingEntryPoint" => t("ui.lutris.reason.missing_entry_point"),
        "fileMissing" => t_args("ui.lutris.reason.file_missing", &[("path", &detail)]),
        "missingCore" => t("ui.lutris.reason.missing_core"),
        "unknownCore" => t_args("ui.lutris.reason.unknown_core", &[("core", &detail)]),
        "systemNotSupported" => t("ui.lutris.reason.system_not_supported"),
        "steamNotFound" => t("ui.lutris.reason.steam_not_found"),
        "storeNotSupported" => t_args(
            "ui.lutris.reason.store_not_supported",
            &[("store", &detail)],
        ),
        "playniteNotInstalled" => t("ui.playnite.reason.not_installed"),
        "playniteHidden" => t("ui.playnite.reason.hidden"),
        "noInstallFolder" => t("ui.playnite.reason.no_install_folder"),
        "folderMissing" => t_args("ui.playnite.reason.folder_missing", &[("path", &detail)]),
        "storeGameMissing" => t_args("ui.import.reason.store_game_missing", &[("store", &detail)]),
        "notPlayable" => t("ui.itch_app.reason.not_playable"),
        _ => t_args("ui.lutris.reason.failed", &[("error", &detail)]),
    }
}

/// The headline lines of a summary.
pub fn summary_lines(s: &LutrisSummary) -> Vec<SharedString> {
    let n = |v: usize| v.to_string();
    let mut lines = vec![match &s.launcher {
        Some(launcher) if s.matched > 0 => t_args(
            "ui.import.summary.games_matched",
            &[
                ("launcher", launcher),
                ("found", &n(s.found)),
                ("imported", &n(s.imported)),
                ("matched", &n(s.matched)),
            ],
        ),
        Some(launcher) => t_args(
            "ui.import.summary.games",
            &[
                ("launcher", launcher),
                ("found", &n(s.found)),
                ("imported", &n(s.imported)),
            ],
        ),
        None => t_args(
            "ui.lutris.summary.games",
            &[
                ("found", &n(s.found)),
                ("imported", &n(s.imported)),
                ("matched", &n(s.matched)),
            ],
        ),
    }];
    if s.favourites + s.categories + s.playtime_games > 0 {
        lines.push(t_args(
            "ui.lutris.summary.data",
            &[
                ("favourites", &n(s.favourites)),
                ("categories", &n(s.categories)),
                ("playtime", &n(s.playtime_games)),
            ],
        ));
    }
    lines
}

/// Show the summary of a finished import.
pub fn open_lutris_summary(summary: LutrisSummary, window: &mut Window, cx: &mut App) {
    let width = window.rem_size() * 36.;
    irori_ui::components::open_dialog(window, cx, move |dialog, _, cx| {
        let muted = cx.theme().muted_foreground;
        let section = |title: SharedString, rows: Vec<AnyElement>| {
            v_flex()
                .gap_1()
                .child(div().text_sm().font_semibold().child(title))
                .children(rows)
                .into_any_element()
        };
        let row = |title: &str, detail: SharedString| {
            v_flex()
                .child(div().text_sm().child(title.to_string()))
                .child(div().text_xs().text_color(muted).child(detail))
                .into_any_element()
        };
        let mut sections = Vec::new();
        if !summary.store_games.is_empty() {
            sections.push(section(
                t("ui.lutris.summary.store_games"),
                summary
                    .store_games
                    .iter()
                    .map(|(title, store)| {
                        row(
                            title,
                            t_args("ui.lutris.summary.log_in", &[("store", store)]),
                        )
                    })
                    .collect(),
            ));
        }
        if !summary.wine_missing.is_empty() {
            sections.push(section(
                t("ui.lutris.summary.wine_missing"),
                summary
                    .wine_missing
                    .iter()
                    .map(|(title, build)| {
                        let detail = match &summary.launcher {
                            Some(launcher) => t_args(
                                "ui.import.summary.wine_build",
                                &[("launcher", launcher), ("build", build)],
                            ),
                            None => t_args("ui.lutris.summary.wine_build", &[("build", build)]),
                        };
                        row(title, detail)
                    })
                    .collect(),
            ));
        }
        if !summary.skipped.is_empty() {
            sections.push(section(
                t("ui.lutris.summary.skipped"),
                summary
                    .skipped
                    .iter()
                    .map(|s| row(&s.title, skip_reason(s)))
                    .collect(),
            ));
        }
        if !summary.warnings.is_empty() {
            sections.push(section(
                match &summary.launcher {
                    Some(launcher) => {
                        t_args("ui.import.summary.warnings", &[("launcher", launcher)])
                    }
                    None => t("ui.lutris.summary.warnings"),
                },
                summary
                    .warnings
                    .iter()
                    .map(|w| {
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(w.clone())
                            .into_any_element()
                    })
                    .collect(),
            ));
        }
        dialog
            .title(match &summary.launcher {
                Some(launcher) => t_args("ui.import.summary.title", &[("launcher", launcher)]),
                None => t("ui.lutris.summary.title"),
            })
            .w(width)
            .child(max_h_scroll(
                "lutris-summary",
                rems(28.),
                v_flex()
                    .w_full()
                    .gap_4()
                    .children(
                        summary_lines(&summary)
                            .into_iter()
                            .map(|l| div().text_sm().child(l).into_any_element()),
                    )
                    .children(sections),
            ))
            .footer(
                DialogFooter::new().child(
                    Button::new("lutris-summary-close")
                        .primary()
                        .label(t("ui.lutris.summary.close"))
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                ),
            )
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_reason_has_text() {
        irori_ui::i18n::register(irori_ui::i18n::CATALOGS);
        for reason in [
            "notInstalled",
            "noRunner",
            "unknownRunner",
            "missingEntryPoint",
            "fileMissing",
            "missingCore",
            "unknownCore",
            "systemNotSupported",
            "steamNotFound",
            "storeNotSupported",
            "playniteNotInstalled",
            "playniteHidden",
            "noInstallFolder",
            "folderMissing",
            "storeGameMissing",
            "notPlayable",
            "failed",
        ] {
            let text = skip_reason(&LutrisSkip {
                title: "Game".into(),
                reason: reason.into(),
                detail: Some("x".into()),
            });
            assert!(!text.starts_with("ui."), "{reason} has no text");
        }
    }
}
