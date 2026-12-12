//! Import, uninstall and move dialogs.

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::radio::RadioGroup;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, IntoElement, ParentElement, Render,
    SharedString, Styled, Window, div,
};
use irori_core::{GameId, GameInfo, InstallPlatform, RemoveArgs, Runner};
use irori_ui::i18n::{t, t_args};
use irori_ui::wine_choice::WineChoice;
use irori_ui::{Route, backend, models, navigate};

use crate::i18n::{platform_label, status_label};
use crate::install::installable_platforms;
use crate::ops::{notify_error, notify_success, pick_path, run_reporting};

/// Form of the import dialog: an existing install folder and its platform.
pub struct ImportForm {
    game: Arc<GameInfo>,
    path: Entity<InputState>,
    platforms: Vec<InstallPlatform>,
    platform: InstallPlatform,
    /// The Wine or Proton build and prefix, for a Windows install played
    /// through Wine.
    wine: Option<Entity<WineChoice>>,
    submitting: bool,
}

/// Register an existing installation of a game (files already on disk).
pub fn open_import_dialog(id: GameId, window: &mut Window, cx: &mut App) {
    let Some(game) = backend(cx).game(&id) else {
        return;
    };
    let title = t_args("game.import.title", &[("title", &game.title)]);
    let form = cx.new(|cx| ImportForm::new(game, window, cx));
    window.open_dialog(cx, move |dialog, _, _| {
        dialog.title(title.clone()).child(form.clone())
    });
}

impl ImportForm {
    fn new(game: Arc<GameInfo>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let platforms = installable_platforms(&game);
        let path =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("game.import.path_placeholder")));
        let wine = platforms.iter().any(|p| p.needs_wine()).then(|| {
            let id = game.id();
            let game = game.clone();
            cx.new(|cx| WineChoice::for_game(&id, &game, window, cx))
        });
        Self {
            platform: platforms.first().copied().unwrap_or_default(),
            platforms,
            game,
            path,
            wine,
            submitting: false,
        }
    }

    fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pick = pick_path(window, cx, true, t("game.common.select"));
        cx.spawn_in(window, async move |this, cx| {
            if let Some(path) = pick.await {
                let _ = this.update_in(cx, |this, window, cx| {
                    let value = path.to_string_lossy().into_owned();
                    this.path.update(cx, |s, cx| s.set_value(value, window, cx));
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let raw = self.path.read(cx).value();
        let path = irori_core::paths::expand_home(raw.trim());
        if raw.trim().is_empty() {
            return;
        }
        let b = backend(cx);
        let id = self.game.id();
        let platform = self.platform;
        let title = self.game.title.clone();
        let game = self.game.clone();
        let setup = self
            .wine
            .as_ref()
            .filter(|_| platform.needs_wine())
            .map(|w| w.read(cx).setup(cx));
        self.submitting = true;
        cx.notify();
        let task = run_reporting(
            window,
            cx,
            t_args("game.import.failed", &[("title", &title)]),
            async move {
                if !tokio::fs::metadata(&path).await.is_ok_and(|m| m.is_dir()) {
                    anyhow::bail!(t_args(
                        "game.import.not_a_folder",
                        &[("path", &path.display().to_string())]
                    ));
                }
                b.import(&id, &path, platform).await?;
                if let Some(setup) = setup {
                    setup.apply(&b, &id, &game);
                }
                Ok(())
            },
            move |_, window, cx| {
                window.close_dialog(cx);
                notify_success(window, cx, t_args("game.import.done", &[("title", &title)]));
            },
        );
        cx.spawn(async move |this, cx| {
            task.await;
            let _ = this.update(cx, |this, cx| {
                this.submitting = false;
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for ImportForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let empty = self.path.read(cx).value().trim().is_empty();
        let platforms = self.platforms.clone();
        v_flex()
            .gap_4()
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(t("game.import.description")),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(Input::new(&self.path)))
                    .child(
                        Button::new("import-browse")
                            .outline()
                            .icon(IconName::FolderOpen)
                            .label(t("game.common.browse"))
                            .on_click(cx.listener(|this, _, window, cx| this.browse(window, cx))),
                    ),
            )
            .when(self.platforms.len() > 1, |col| {
                col.child(
                    RadioGroup::horizontal("import-platform")
                        .children(platforms.iter().map(|p| platform_label(*p)))
                        .selected_index(platforms.iter().position(|p| *p == self.platform))
                        .on_change(cx.listener(move |this, ix: &usize, _, cx| {
                            if let Some(p) = platforms.get(*ix) {
                                this.platform = *p;
                                cx.notify();
                            }
                        })),
                )
            })
            .when_some(
                self.wine.clone().filter(|_| self.platform.needs_wine()),
                |col, wine| col.child(wine),
            )
            .child(
                DialogFooter::new()
                    .child(
                        Button::new("import-cancel")
                            .outline()
                            .label(t("game.common.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("import-submit")
                            .primary()
                            .label(t("game.import.submit"))
                            .loading(self.submitting)
                            .disabled(empty || self.submitting)
                            .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
                    ),
            )
    }
}

/// Choices of an uninstall, owned by the open dialog.
pub struct UninstallOptions {
    id: GameId,
    title: String,
    sideload: bool,
    is_dlc: bool,
    is_recomp: bool,
    is_romm: bool,
    uses_wine: bool,
    install_path: Option<String>,
    install_size: Option<String>,
    prefix: Option<PathBuf>,
    prefix_is_shared: bool,
    /// Other installed games playing in the prefix, found after the dialog
    /// opened; deleting the prefix would take theirs.
    sharing: Vec<String>,
    remove_prefix: bool,
    delete_files: bool,
    remove_settings: bool,
    remove_user_data: bool,
}

impl UninstallOptions {
    /// Arguments for `Backend::uninstall`.
    pub fn args(&self) -> RemoveArgs {
        RemoveArgs {
            remove_prefix: self.remove_prefix && self.uses_wine && !self.keeps_prefix(),
            delete_files: if self.is_romm {
                true
            } else {
                self.delete_files
            },
            remove_settings: self.remove_settings && !self.is_dlc,
            remove_user_data: self.remove_user_data && self.is_recomp && !self.is_dlc,
        }
    }

    /// Whether the prefix stays whatever is ticked: it is the shared
    /// default, or other games play in it.
    fn keeps_prefix(&self) -> bool {
        self.prefix_is_shared || !self.sharing.is_empty()
    }

    fn confirm(&self, window: &mut Window, cx: &mut Context<Self>) {
        let args = self.args();
        let b = backend(cx);
        let id = self.id.clone();
        let title = self.title.clone();
        let sideload = self.sideload;
        window.close_dialog(cx);
        run_reporting(
            window,
            cx,
            t_args("game.uninstall.failed", &[("title", &title)]),
            async move { b.uninstall(&id, args).await },
            move |_, _, cx| {
                if sideload {
                    navigate(Route::Library, cx);
                }
            },
        )
        .detach();
    }
}

impl Render for UninstallOptions {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (muted, border, card_bg, radius, radius_lg) = {
            let theme = cx.theme();
            (
                theme.muted_foreground,
                theme.border,
                theme.group_box,
                theme.radius,
                theme.radius_lg,
            )
        };
        let option = |check: Checkbox, help: SharedString| -> AnyElement {
            v_flex()
                .gap_1()
                .child(check)
                .child(div().pl_6().text_xs().text_color(muted).child(help))
                .into_any_element()
        };

        let mut rows: Vec<AnyElement> = Vec::new();
        if !self.is_romm || self.is_dlc {
            let (delete_label, delete_help) = if self.is_recomp && !self.is_dlc {
                (
                    t("game.uninstall.delete_port_files"),
                    t("game.uninstall.delete_port_files_help"),
                )
            } else {
                (
                    t("game.uninstall.delete_files"),
                    t("game.uninstall.delete_files_help"),
                )
            };
            rows.push(option(
                Checkbox::new("uninstall-delete-files")
                    .label(delete_label)
                    .checked(self.delete_files)
                    .on_change(cx.listener(|this, v: &bool, _, cx| {
                        this.delete_files = *v;
                        cx.notify();
                    })),
                delete_help,
            ));
        }
        if self.uses_wine && !self.is_dlc {
            let path = self
                .prefix
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_default();
            let help = if self.prefix_is_shared {
                t_args("game.uninstall.prefix_shared_help", &[("path", &path)])
            } else if !self.sharing.is_empty() {
                t_args(
                    "game.uninstall.prefix_used_help",
                    &[("path", &path), ("games", &self.sharing.join(", "))],
                )
            } else {
                t_args("game.uninstall.prefix_help", &[("path", &path)])
            };
            rows.push(option(
                Checkbox::new("uninstall-remove-prefix")
                    .label(t("game.uninstall.delete_prefix"))
                    .checked(self.remove_prefix && !self.keeps_prefix())
                    .disabled(self.keeps_prefix())
                    .on_change(cx.listener(|this, v: &bool, _, cx| {
                        this.remove_prefix = *v;
                        cx.notify();
                    })),
                help,
            ));
        }
        if self.is_recomp && !self.is_dlc {
            rows.push(option(
                Checkbox::new("uninstall-remove-user-data")
                    .label(t("game.uninstall.remove_user_data"))
                    .checked(self.remove_user_data)
                    .on_change(cx.listener(|this, v: &bool, _, cx| {
                        this.remove_user_data = *v;
                        cx.notify();
                    })),
                t("game.uninstall.remove_user_data_help"),
            ));
        }
        if !self.is_dlc {
            rows.push(option(
                Checkbox::new("uninstall-remove-settings")
                    .label(t("game.uninstall.remove_settings"))
                    .checked(self.remove_settings)
                    .on_change(cx.listener(|this, v: &bool, _, cx| {
                        this.remove_settings = *v;
                        cx.notify();
                    })),
                t("game.uninstall.remove_settings_help"),
            ));
        }

        let location_bar = self.install_path.as_ref().map(|path| {
            h_flex()
                .w_full()
                .px_3p5()
                .py_2p5()
                .gap_2p5()
                .items_center()
                .rounded(radius)
                .border_1()
                .border_color(border)
                .bg(card_bg)
                .child(
                    Icon::new(IconName::HardDrive)
                        .small()
                        .flex_shrink_0()
                        .text_color(muted),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .text_color(muted)
                        .truncate()
                        .child(SharedString::from(path.clone())),
                )
                .when_some(self.install_size.clone(), |row, size| {
                    row.child(
                        div()
                            .flex_shrink_0()
                            .text_xs()
                            .font_medium()
                            .text_color(muted)
                            .child(SharedString::from(size)),
                    )
                })
        });

        v_flex()
            .gap_4()
            .when(self.is_recomp && !self.is_dlc, |col| {
                col.child(
                    Alert::info(
                        "uninstall-recomp-safe",
                        t("game.uninstall.recomp_safe_body"),
                    )
                    .title(t("game.uninstall.recomp_safe_title")),
                )
            })
            .when(self.is_romm && !self.is_dlc, |col| {
                col.child(
                    Alert::info("uninstall-romm-safe", t("game.uninstall.romm_safe_body"))
                        .title(t("game.uninstall.romm_safe_title")),
                )
            })
            .children(location_bar)
            .when(!rows.is_empty(), |col| {
                col.child(
                    v_flex()
                        .w_full()
                        .rounded(radius_lg)
                        .border_1()
                        .border_color(border)
                        .bg(card_bg)
                        .children(rows.into_iter().enumerate().map(|(ix, row)| {
                            div()
                                .px_4()
                                .py_3()
                                .when(ix > 0, |d| d.border_t_1().border_color(border))
                                .child(row)
                        })),
                )
            })
            .child(
                DialogFooter::new()
                    .child(
                        Button::new("uninstall-cancel")
                            .outline()
                            .label(t("game.common.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("uninstall-confirm")
                            .danger()
                            .icon(IconName::Trash)
                            .label(t("game.uninstall.confirm"))
                            .on_click(cx.listener(|this, _, window, cx| this.confirm(window, cx))),
                    ),
            )
    }
}

/// Confirm and uninstall a game (or DLC). Refuses while the game runs or
/// another operation is in progress.
pub fn open_uninstall_dialog(id: GameId, window: &mut Window, cx: &mut App) {
    let b = backend(cx);
    let Some(game) = b.game(&id) else { return };
    let title = game.title.clone();
    let status = models(cx).statuses.read(cx).kind(&id);
    if let Some(kind) = status.filter(|k| k.is_busy()) {
        let text = if kind == irori_core::StatusKind::Playing {
            t_args("game.uninstall.running", &[("title", &title)])
        } else {
            t_args(
                "game.uninstall.busy",
                &[("title", &title), ("status", &status_label(kind))],
            )
        };
        window.open_alert_dialog(cx, move |alert, _, _| {
            alert
                .title(t("game.uninstall.blocked_title"))
                .description(text.clone())
        });
        return;
    }
    let app = b.settings.app();
    let settings = b.settings.game(&id);
    let is_romm = crate::is_romm_game(&id);
    let uses_wine = id.runner != Runner::Emulation
        && game
            .installed_platform()
            .unwrap_or(InstallPlatform::Windows)
            .needs_wine();
    let prefix = uses_wine.then(|| irori_runtime::prefix_path(&app, &settings, &game));
    let prefix_is_shared = prefix
        .as_ref()
        .is_some_and(|p| irori_runtime::prefix_is_shared(&app, &game, p));
    let is_dlc = game.is_dlc;
    let asked = prefix.clone().filter(|_| !prefix_is_shared && !is_dlc);
    let install_path = game.install_path().map(|p| p.display().to_string());
    let install_size = game.install.as_ref().and_then(|i| {
        if i.install_size_bytes > 0 {
            Some(irori_core::util::format_bytes(i.install_size_bytes))
        } else {
            let trimmed = i.install_size.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        }
    });
    let sideload = id.runner == Runner::Sideload;
    let options = cx.new(|_| UninstallOptions {
        id: id.clone(),
        title: title.clone(),
        sideload,
        is_dlc,
        is_recomp: id.runner == Runner::Recomp,
        is_romm,
        uses_wine,
        install_path,
        install_size,
        prefix,
        prefix_is_shared,
        sharing: Vec::new(),
        remove_prefix: false,
        delete_files: true,
        remove_settings: false,
        remove_user_data: false,
    });
    // Which other games play in the prefix: their settings are read off
    // the UI thread, and the box can't be ticked once some are found.
    if let Some(prefix) = asked {
        let (finder, game_id) = (b.clone(), id.clone());
        let task = irori_ui::state::run_infallible(cx, async move {
            let reader = finder.clone();
            finder
                .spawn_blocking(move || reader.games_sharing_prefix(&game_id, &prefix))
                .await
                .unwrap_or_default()
        });
        let weak = options.downgrade();
        cx.spawn(async move |cx| {
            let games = task.await.unwrap_or_default();
            if !games.is_empty() {
                let _ = weak.update(cx, |o, cx| {
                    o.sharing = games;
                    cx.notify();
                });
            }
        })
        .detach();
    }
    let heading = t_args("game.uninstall.title", &[("title", &title)]);
    let width = window.rem_size() * 42.;
    window.open_dialog(cx, move |dialog, _, _| {
        dialog
            .title(heading.clone())
            .width(width)
            .child(options.clone())
    });
}

/// Confirm removing a RomM game from the library (`delete_files: false` so it
/// is excluded from future RomM syncs without deleting local or server files).
pub fn open_remove_romm_dialog(id: GameId, window: &mut Window, cx: &mut App) {
    let Some(game) = backend(cx).game(&id) else {
        return;
    };
    let title = game.title.clone();
    let heading = t_args("game.romm.remove_title", &[("title", &title)]);
    window.open_alert_dialog(cx, move |alert, _, _| {
        let id = id.clone();
        let title = title.clone();
        alert
            .title(heading.clone())
            .description(t("game.romm.remove_description"))
            .confirm()
            .ok_text(t("game.romm.remove_confirm"))
            .ok_variant(gpui_kit::component::button::ButtonVariant::Danger)
            .on_ok(move |_, window, cx| {
                let b = backend(cx);
                let id = id.clone();
                let args = RemoveArgs {
                    delete_files: false,
                    ..Default::default()
                };
                run_reporting(
                    window,
                    cx,
                    t_args("game.romm.remove_failed", &[("title", &title)]),
                    async move { b.uninstall(&id, args).await },
                    |_, _, cx| navigate(Route::Library, cx),
                )
                .detach();
                true
            })
    });
}

/// Pick a new parent folder and move the game's files there.
pub fn open_move_dialog(id: GameId, window: &mut Window, cx: &mut App) {
    let Some(game) = backend(cx).game(&id) else {
        return;
    };
    let Some(current) = game.install_path() else {
        notify_error(
            window,
            cx,
            t("game.move.failed_generic"),
            &anyhow::anyhow!(t_args("game.move.no_location", &[("title", &game.title)])),
        );
        return;
    };
    let pick = pick_path(window, cx, true, t("game.move.pick"));
    window
        .spawn(cx, async move |cx| {
            let Some(target) = pick.await else { return };
            let _ = cx.update(|window, cx| confirm_move(game, current, target, window, cx));
        })
        .detach();
}

fn confirm_move(
    game: Arc<GameInfo>,
    current: PathBuf,
    target: PathBuf,
    window: &mut Window,
    cx: &mut App,
) {
    if target.starts_with(&current) {
        notify_error(
            window,
            cx,
            t("game.move.failed_generic"),
            &anyhow::anyhow!(t("game.move.inside_current")),
        );
        return;
    }
    let heading = t_args("game.move.title", &[("title", &game.title)]);
    let description = t_args(
        "game.move.description",
        &[
            ("from", &current.display().to_string()),
            ("to", &target.display().to_string()),
        ],
    );
    window.open_alert_dialog(cx, move |alert, _, _| {
        let game = game.clone();
        let target = target.clone();
        alert
            .title(heading.clone())
            .description(description.clone())
            .confirm()
            .ok_text(t("game.move.confirm"))
            .on_ok(move |_, window, cx| {
                let b = backend(cx);
                let id = game.id();
                let target = target.clone();
                run_reporting(
                    window,
                    cx,
                    t_args("game.move.failed", &[("title", &game.title)]),
                    async move { b.move_install(&id, target).await },
                    |_, _, _| {},
                )
                .detach();
                true
            })
    });
}

/// Ask how to stop a running install: keep the partial download (resumable)
/// or delete it.
pub fn open_cancel_download_dialog(id: GameId, window: &mut Window, cx: &mut App) {
    let title = backend(cx)
        .game(&id)
        .map(|g| g.title.clone())
        .unwrap_or_else(|| id.app_name.to_string());
    let heading = t_args("game.cancel_download.title", &[("title", &title)]);
    window.open_dialog(cx, move |dialog, _, _| {
        let keep_id = id.clone();
        let delete_id = id.clone();
        dialog.title(heading.clone()).child(
            v_flex()
                .gap_4()
                .child(div().text_sm().child(t("game.cancel_download.description")))
                .child(
                    DialogFooter::new()
                        .flex_wrap()
                        .child(
                            Button::new("cancel-dl-back")
                                .ghost()
                                .label(t("game.cancel_download.keep_installing"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("cancel-dl-keep")
                                .outline()
                                .label(t("game.cancel_download.stop_keep"))
                                .on_click(move |_, window, cx| {
                                    backend(cx).cancel_download(&keep_id, true);
                                    window.close_dialog(cx);
                                }),
                        )
                        .child(
                            Button::new("cancel-dl-delete")
                                .danger()
                                .label(t("game.cancel_download.stop_delete"))
                                .on_click(move |_, window, cx| {
                                    backend(cx).cancel_download(&delete_id, false);
                                    window.close_dialog(cx);
                                }),
                        ),
                ),
        )
    });
}

#[cfg(test)]
mod tests {
    use super::UninstallOptions;

    fn recomp_opts(is_recomp: bool, remove_user_data: bool) -> UninstallOptions {
        UninstallOptions {
            id: irori_core::GameId::new(
                if is_recomp {
                    irori_core::Runner::Recomp
                } else {
                    irori_core::Runner::Gog
                },
                "shipwright",
            ),
            title: "Ship of Harkinian".into(),
            sideload: false,
            is_dlc: false,
            is_recomp,
            is_romm: false,
            uses_wine: false,
            install_path: Some("/games/Ship of Harkinian".into()),
            install_size: Some("30.6 MiB".into()),
            prefix: None,
            prefix_is_shared: false,
            sharing: Vec::new(),
            remove_prefix: false,
            delete_files: true,
            remove_settings: false,
            remove_user_data,
        }
    }

    #[test]
    fn recomp_uninstall_preserves_user_data_by_default() {
        assert!(!recomp_opts(true, false).args().remove_user_data);
        assert!(recomp_opts(true, true).args().remove_user_data);
        assert!(!recomp_opts(false, true).args().remove_user_data);
    }

    #[test]
    fn romm_uninstall_never_uses_wine_and_deletes_local_copy() {
        let opts = UninstallOptions {
            id: irori_core::GameId::new(irori_core::Runner::Emulation, "romm:42"),
            title: "Chrono Trigger".into(),
            sideload: false,
            is_dlc: false,
            is_recomp: false,
            is_romm: true,
            uses_wine: false,
            install_path: Some("/roms/snes".into()),
            install_size: Some("4.0 MiB".into()),
            prefix: None,
            prefix_is_shared: false,
            sharing: Vec::new(),
            remove_prefix: true,
            delete_files: false,
            remove_settings: false,
            remove_user_data: true,
        };
        let args = opts.args();
        assert!(args.delete_files);
        assert!(!args.remove_prefix);
        assert!(!args.remove_user_data);
    }
}
