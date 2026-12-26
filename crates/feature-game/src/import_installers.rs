//! "Import installers": pick a folder of GOG offline installers and install
//! games from them instead of downloading. Each installer is matched to an
//! owned game (by the product id inside it, else by its file name); an
//! unrecognised one can be assigned by hand.

use std::path::{Path, PathBuf};

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Window, div, rems,
};
use irori_core::{GameId, InstallRequest, Runner};
use irori_ui::components::{
    CapsuleBtn, CapsuleBtnVariant, SectionCard, close_modal_button, inline_empty_state,
    modal_footer,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::gog::FoundInstaller;
use irori_ui::style::max_h_scroll;
use irori_ui::theme::UiColors;
use irori_ui::{backend, models};

use crate::hooks::gog_store;
use crate::i18n::platform_label;
use crate::ops::{muted_sm, muted_xs, notify_error, open_entity_modal, pick_path, title_of};

/// Ask for a folder, look for GOG installers in it and list them.
pub fn open_import_installers_dialog(window: &mut Window, cx: &mut App) {
    let Some(gog) = gog_store(cx) else {
        return;
    };
    let pick = pick_path(window, cx, true, t("game.import.pick_folder"));
    window
        .spawn(cx, async move |cx| {
            let Some(folder) = pick.await else { return };
            let scan_folder = folder.clone();
            let task = cx.update(|_, cx| {
                irori_ui::run(cx, async move { gog.scan_installers(&scan_folder).await })
            });
            let Ok(task) = task else { return };
            let result = task.await;
            let _ = cx.update(|window, cx| match result {
                Ok(found) => show(folder, found, window, cx),
                Err(e) => notify_error(t("game.import.scan_failed"), &e, window, cx),
            });
        })
        .detach();
}

fn show(folder: PathBuf, found: Vec<FoundInstaller>, window: &mut Window, cx: &mut App) {
    let view = cx.new(|_| ImportInstallers {
        folder,
        rows: found
            .into_iter()
            .map(|f| Row {
                choice: f.app_name.clone(),
                found: f,
            })
            .collect(),
    });
    open_entity_modal(t("game.import.title"), 44.0, view, window, cx);
}

struct Row {
    found: FoundInstaller,
    /// The game it installs: the match, or the user's choice.
    choice: Option<String>,
}

struct ImportInstallers {
    folder: PathBuf,
    rows: Vec<Row>,
}

/// Whether a game can be installed from an installer right now.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Readiness {
    Ready,
    NoGame,
    MissingTool(&'static str),
    Installed,
    Queued,
}

impl ImportInstallers {
    fn readiness(row: &Row, cx: &App) -> Readiness {
        if let Some(tool) = row.found.missing_tool {
            return Readiness::MissingTool(tool);
        }
        let Some(app) = &row.choice else {
            return Readiness::NoGame;
        };
        let id = GameId::new(Runner::Gog, app.as_str());
        if backend(cx).is_queued(&id) {
            Readiness::Queued
        } else if models(cx)
            .library
            .read(cx)
            .snapshot
            .get(&id)
            .is_some_and(|g| g.is_installed)
        {
            Readiness::Installed
        } else {
            Readiness::Ready
        }
    }

    /// Queue the install of row `ix`.
    fn install(&self, ix: usize, cx: &mut App) {
        let Some(row) = self.rows.get(ix) else { return };
        let Some(app) = row.choice.clone() else {
            return;
        };
        let id = GameId::new(Runner::Gog, app.as_str());
        let title = title_of(&id, cx);
        let base = PathBuf::from(models(cx).settings.read(cx).app.install_folder(&id.runner));
        let request = InstallRequest {
            path: base,
            platform: row.found.platform,
            installer: Some(row.found.path.clone()),
            ..Default::default()
        };
        backend(cx).enqueue_install(id, title, request, 0);
    }

    fn render_row(&self, ix: usize, row: &Row, cx: &mut Context<Self>) -> AnyElement {
        let colors = UiColors::of(cx);
        let file = file_name(&row.found.path);
        let readiness = Self::readiness(row, cx);
        let game: AnyElement = match &row.choice {
            Some(app) => div()
                .truncate()
                .child(title_of(&GameId::new(Runner::Gog, app.as_str()), cx))
                .into_any_element(),
            None => {
                let choices = uninstalled_games(cx);
                let view = cx.entity().downgrade();
                Button::new(("import-choose", ix))
                    .outline()
                    .xsmall()
                    .label(t("game.import.choose_game"))
                    .dropdown_menu(move |mut menu, _, _| {
                        for (app, title) in &choices {
                            let (view, app) = (view.clone(), app.clone());
                            menu = menu.item(PopupMenuItem::new(title.clone()).on_click(
                                move |_, _, cx| {
                                    let app = app.clone();
                                    let _ = view.update(cx, |this, cx| {
                                        if let Some(row) = this.rows.get_mut(ix) {
                                            row.choice = Some(app);
                                        }
                                        cx.notify();
                                    });
                                },
                            ));
                        }
                        menu
                    })
                    .into_any_element()
            }
        };
        let status: AnyElement = match readiness {
            Readiness::Ready => CapsuleBtn {
                icon: Some(IconName::Download),
                label: Some(t("game.import.install")),
                on_click: Some(Box::new(cx.listener(move |this, _, _, cx| {
                    this.install(ix, cx);
                    cx.notify();
                }))),
                ..CapsuleBtn::new(("import-install", ix).into(), CapsuleBtnVariant::Primary)
            }
            .into_any_element(),
            Readiness::Installed => note(t("game.import.installed"), colors.muted),
            Readiness::Queued => note(t("game.import.queued"), colors.muted),
            Readiness::NoGame => note(t("game.import.not_recognised"), colors.muted),
            Readiness::MissingTool(tool) => note(
                t_args("game.import.needs_tool", &[("tool", tool)]),
                colors.warn_fg,
            ),
        };
        h_flex()
            .id(ElementId::Name(format!("import-row-{ix}").into()))
            .w_full()
            .gap_3()
            .px_4()
            .py_2()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(div().font_medium().truncate().child(game))
                    .child(
                        muted_xs(
                            format!("{} · {file}", platform_label(row.found.platform)),
                            cx,
                        )
                        .truncate(),
                    ),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .justify_end()
                    .w(rems(14.))
                    .child(status),
            )
            .into_any_element()
    }
}

impl Render for ImportInstallers {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ready: Vec<usize> = (0..self.rows.len())
            .filter(|ix| Self::readiness(&self.rows[*ix], cx) == Readiness::Ready)
            .collect();
        let ready_count = ready.len();
        let rows: Vec<AnyElement> = (0..self.rows.len())
            .map(|ix| self.render_row(ix, &self.rows[ix], cx))
            .collect();
        v_flex()
            .gap_3()
            .child(muted_sm(
                t_args(
                    "game.import.found_in",
                    &[("folder", &self.folder.display().to_string())],
                ),
                cx,
            ))
            .map(|d| {
                if rows.is_empty() {
                    d.child(inline_empty_state(
                        IconName::Info,
                        t("game.import.none_found"),
                        None,
                        cx,
                    ))
                } else {
                    d.child(max_h_scroll(
                        "import-rows",
                        rems(26.),
                        div().w_full().child(SectionCard::new().rows(rows)),
                    ))
                }
            })
            .child(modal_footer(
                None,
                vec![
                    close_modal_button("import-close", t("game.import.close")),
                    CapsuleBtn {
                        disabled: ready_count < 2,
                        on_click: Some(Box::new(cx.listener(move |this, _, _, cx| {
                            for ix in &ready {
                                this.install(*ix, cx);
                            }
                            cx.notify();
                        }))),
                        ..CapsuleBtn::primary(
                            "import-all",
                            t_args(
                                "game.import.install_all",
                                &[("count", &ready_count.to_string())],
                            ),
                        )
                    }
                    .into_any_element(),
                ],
                cx,
            ))
    }
}

fn note(text: SharedString, color: gpui_kit::Hsla) -> AnyElement {
    div()
        .text_xs()
        .text_color(color)
        .text_right()
        .child(text)
        .into_any_element()
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Owned GOG games that are not installed, by title, for assigning an
/// unrecognised installer.
fn uninstalled_games(cx: &App) -> Vec<(String, String)> {
    uninstalled_gog_games(&models(cx).library.read(cx).snapshot)
}

/// Every GOG copy that isn't installed, a copy behind another store's entry
/// included: an entry shows its default copy, and the GOG one may not be it.
fn uninstalled_gog_games(library: &irori_services::LibrarySnapshot) -> Vec<(String, String)> {
    let mut games: Vec<(String, String)> = library
        .all_games()
        .filter(|g| g.runner() == Runner::Gog && !g.is_installed)
        .map(|g| (g.app_name.clone(), g.title.clone()))
        .collect();
    irori_core::util::sort_by_key(&mut games, |g| g.1.to_lowercase());
    games
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use irori_core::GameInfo;

    use super::*;

    fn game(runner: Runner, app: &str, title: &str) -> Arc<GameInfo> {
        let g = GameInfo {
            runner: Some(runner),
            app_name: app.into(),
            title: title.into(),
            ..Default::default()
        };
        Arc::new(g.finalize())
    }

    #[test]
    fn offers_the_gog_copy_behind_another_stores_entry() {
        let epic = game(Runner::Legendary, "e", "Hades");
        let gog = game(Runner::Gog, "g", "Hades");
        let grouped = irori_services::copies::group(
            vec![epic, gog],
            &irori_services::UserData::default(),
            true,
            &[],
        );
        let library = irori_services::LibrarySnapshot::new(1, grouped, Default::default());
        // Epic comes first in Irori's order, so the entry shows its copy.
        assert_eq!(library.games[0].runner(), Runner::Legendary);
        assert_eq!(
            uninstalled_gog_games(&library),
            [("g".to_string(), "Hades".to_string())]
        );
    }
}
