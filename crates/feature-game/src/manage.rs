//! Import, uninstall and move dialogs.

mod options;

use std::path::PathBuf;
use std::rc::Rc;

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::radio::RadioGroup;
use gpui_kit::component::{
    Disableable as _, Icon, Sizable as _, Size, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement, Render, SharedString, Styled, Window, div, rems,
};
use irori_core::{GameId, GameInfo, InstallPlatform, RemoveArgs, Runner};
use irori_ui::components::{
    CapsuleBtn, ConfirmModalSpec, ModalShellSpec, SectionCard, clamped_modal_height,
    clamped_modal_width, close_modal_button, modal_footer, open_confirm_modal, open_modal_shell,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{TEXT_CONTRAST, legible, max_h_scroll};
use irori_ui::surface::{icon_halo, surface_box};
use irori_ui::theme::UiColors;
use irori_ui::wine_choice::WineChoice;
use irori_ui::{Route, backend, models, navigate};

use crate::i18n::{platform_label, status_label};
use crate::install::installable_platforms;
use crate::ops::{
    muted_sm, muted_xs, notify_error, notify_success, open_entity_modal, pick_path, run_reporting,
    title_of,
};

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
    open_entity_modal(title, 34.0, form, window, cx);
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
                notify_success(t_args("game.import.done", &[("title", &title)]), window, cx);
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
            .child(muted_sm(t("game.import.description"), cx))
            .child(
                h_flex()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(Input::new(&self.path)))
                    .child(CapsuleBtn {
                        icon: Some(IconName::FolderOpen),
                        on_click: Some(Box::new(
                            cx.listener(|this, _, window, cx| this.browse(window, cx)),
                        )),
                        ..CapsuleBtn::outline("import-browse", t("game.common.browse"))
                    }),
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
            .child(modal_footer(
                None,
                vec![
                    close_modal_button("import-cancel", t("game.common.cancel")),
                    CapsuleBtn {
                        loading: self.submitting,
                        disabled: empty || self.submitting,
                        on_click: Some(Box::new(
                            cx.listener(|this, _, window, cx| this.submit(window, cx)),
                        )),
                        ..CapsuleBtn::primary("import-submit", t("game.import.submit"))
                    }
                    .into_any_element(),
                ],
                cx,
            ))
    }
}

/// Choices of an uninstall, owned by the open dialog.
pub struct UninstallOptions {
    id: GameId,
    title: String,
    sideload: bool,
    is_installed: bool,
    is_browser: bool,
    is_dlc: bool,
    is_recomp: bool,
    is_romm: bool,
    is_flatpak: bool,
    is_ms_store: bool,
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
    keep_in_library: bool,
}

impl UninstallOptions {
    /// Whether this game can stay in the library as uninstalled instead of
    /// leaving the library entirely.
    pub(crate) fn can_keep_in_library(&self) -> bool {
        self.is_installed
            && !self.is_dlc
            && ((self.sideload && !self.is_browser && !self.is_flatpak && !self.is_ms_store)
                || self.is_recomp)
    }

    /// Arguments for `Backend::uninstall`.
    pub fn args(&self) -> RemoveArgs {
        RemoveArgs {
            remove_prefix: self.remove_prefix && self.uses_wine && !self.keeps_prefix(),
            delete_files: if !self.is_installed || self.is_flatpak || self.is_ms_store {
                false
            } else if self.is_romm {
                true
            } else {
                self.delete_files
            },
            remove_settings: self.remove_settings && !self.is_dlc,
            remove_user_data: self.remove_user_data && self.is_recomp && !self.is_dlc,
            keep_in_library: self.keep_in_library && self.can_keep_in_library(),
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
        let leaves_library = (self.sideload || self.is_recomp) && !args.keep_in_library;
        window.close_dialog(cx);
        run_reporting(
            window,
            cx,
            t_args("game.uninstall.failed", &[("title", &title)]),
            async move { b.uninstall(&id, args).await },
            move |_, _, cx| {
                if leaves_library {
                    navigate(Route::Library, cx);
                }
            },
        )
        .detach();
    }
}

fn open_recomp_uninstall(
    heading: SharedString,
    options: Entity<UninstallOptions>,
    window: &mut Window,
    cx: &mut App,
) {
    let body = options.clone();
    let footer = Rc::new(move |_: &mut Window, cx: &mut App| {
        let colors = UiColors::of(cx);
        let cancel = CapsuleBtn {
            size: Size::Medium,
            debug_id: Some("uninstall-cancel".into()),
            on_click: Some(Box::new(|_, w, cx| w.close_dialog(cx))),
            ..CapsuleBtn::outline("uninstall-cancel", t("game.common.cancel"))
        };
        let target = options.downgrade();
        let [idle, hover, pressed] =
            [0.12, 0.20, 0.25].map(|alpha| colors.bg.blend(colors.danger.opacity(alpha)));
        let ink = legible(colors.danger, &[idle, hover, pressed], TEXT_CONTRAST, cx);
        let confirm = Button::new("uninstall-confirm")
            .debug_selector(|| "uninstall-confirm".to_owned())
            .custom(
                ButtonCustomVariant::new(cx)
                    .color(idle)
                    .foreground(ink)
                    .hover(hover)
                    .active(pressed),
            )
            .rounded_full()
            .border_1()
            .border_color(colors.danger.opacity(0.55))
            .px_4()
            .font_semibold()
            .icon(IconName::Trash)
            .label(t("game.uninstall.confirm"))
            .on_click(move |_, w, cx| {
                target.update(cx, |options, cx| options.confirm(w, cx)).ok();
            });
        modal_footer(
            None,
            vec![cancel.into_any_element(), confirm.into_any_element()],
            cx,
        )
    });
    window.open_dialog(cx, move |dialog, w, cx| {
        let close = CapsuleBtn {
            debug_id: Some("uninstall-close".into()),
            on_click: Some(Box::new(|_, w, cx| w.close_dialog(cx))),
            size: Size::Medium,
            variant: irori_ui::components::CapsuleBtnVariant::Outline,
            ..CapsuleBtn::icon_only("uninstall-close", IconName::X, t("game.install.close"))
        };
        dialog
            .w(clamped_modal_width(46., w))
            .rounded(rems(1.1))
            .overflow_hidden()
            .close_button(false)
            .title(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_3()
                    .child(div().flex_1().min_w_0().child(heading.clone()))
                    .child(close),
            )
            .child(max_h_scroll(
                "recomp-uninstall-scroll",
                clamped_modal_height(38., w),
                div().w_full().child(body.clone()),
            ))
            .footer(footer(w, cx))
    });
}

impl Render for UninstallOptions {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = UiColors::of(cx);
        let port = self.is_recomp && !self.is_dlc;
        let mut check_row = Self::checkbox_renderer(window, port, colors);
        let mut rows: Vec<AnyElement> = Vec::new();
        if self.can_keep_in_library() {
            rows.push(check_row(
                "uninstall-keep-in-library",
                t("game.uninstall.keep_in_library"),
                t("game.uninstall.keep_in_library_help"),
                self.keep_in_library,
                false,
                |this, v| this.keep_in_library = v,
                cx,
            ));
        }
        if self.is_flatpak || self.is_ms_store {
            let note = if self.is_ms_store {
                t("game.uninstall.ms_store_kept")
            } else {
                t("game.uninstall.flatpak_kept")
            };
            rows.push(
                div()
                    .px_4()
                    .py_3()
                    .child(muted_xs(note, cx))
                    .into_any_element(),
            );
        } else if self.is_installed && (!self.is_romm || self.is_dlc) {
            let (label, help) = if self.is_recomp && !self.is_dlc {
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
            rows.push(check_row(
                "uninstall-delete-files",
                label,
                help,
                self.delete_files,
                false,
                |this, v| this.delete_files = v,
                cx,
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
            rows.push(check_row(
                "uninstall-remove-prefix",
                t("game.uninstall.delete_prefix"),
                help,
                self.remove_prefix && !self.keeps_prefix(),
                self.keeps_prefix(),
                |this, v| this.remove_prefix = v,
                cx,
            ));
        }
        if self.is_recomp && !self.is_dlc {
            rows.push(check_row(
                "uninstall-remove-user-data",
                t("game.uninstall.remove_user_data"),
                t("game.uninstall.remove_user_data_help"),
                self.remove_user_data,
                false,
                |this, v| this.remove_user_data = v,
                cx,
            ));
        }
        if !self.is_dlc {
            rows.push(check_row(
                "uninstall-remove-settings",
                t("game.uninstall.remove_settings"),
                t("game.uninstall.remove_settings_help"),
                self.remove_settings,
                false,
                |this, v| this.remove_settings = v,
                cx,
            ));
        }

        let location_bar = self.install_path.as_ref().map(|path| {
            surface_box(cx)
                .when(port, |row| row.rounded(rems(0.8)))
                .flex()
                .w_full()
                .px_3p5()
                .py_2p5()
                .gap_2p5()
                .items_center()
                .child(
                    Icon::new(IconName::HardDrive)
                        .small()
                        .flex_shrink_0()
                        .text_color(colors.muted),
                )
                .child(muted_xs(path.clone(), cx).flex_1().min_w_0().truncate())
                .when_some(self.install_size.clone(), |row, size| {
                    row.child(muted_xs(size, cx).flex_shrink_0().font_medium())
                })
        });

        let confirm_label = if !self.is_installed && (self.sideload || self.is_recomp) {
            t("game.uninstall.remove_confirm")
        } else {
            t("game.uninstall.confirm")
        };

        if port && self.is_installed {
            return v_flex()
                .w_full()
                .gap_2p5()
                .pr_1()
                .child(
                    h_flex()
                        .items_start()
                        .gap_3()
                        .p_3()
                        .rounded(rems(0.8))
                        .bg(colors.success.opacity(0.07))
                        .border_1()
                        .border_color(colors.success.opacity(0.26))
                        .child(icon_halo(
                            IconName::ShieldCheck,
                            colors.success,
                            rems(1.9),
                            cx,
                        ))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_1()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_semibold()
                                        .text_color(colors.success_fg)
                                        .child(t("game.uninstall.recomp_safe_title")),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(colors.fg)
                                        .child(t("game.uninstall.recomp_safe_body")),
                                ),
                        ),
                )
                .children(location_bar)
                .children(rows);
        }
        v_flex()
            .gap_4()
            .when(self.is_romm && !self.is_dlc, |col| {
                col.child(
                    Alert::info("uninstall-romm-safe", t("game.uninstall.romm_safe_body"))
                        .title(t("game.uninstall.romm_safe_title")),
                )
            })
            .children(location_bar)
            .when(!rows.is_empty(), |col| {
                col.child(SectionCard::new().rows(rows))
            })
            .child(modal_footer(
                None,
                vec![
                    close_modal_button("uninstall-cancel", t("game.common.cancel")),
                    CapsuleBtn {
                        icon: Some(IconName::Trash),
                        on_click: Some(Box::new(
                            cx.listener(|this, _, window, cx| this.confirm(window, cx)),
                        )),
                        ..CapsuleBtn::danger("uninstall-confirm", confirm_label)
                    }
                    .into_any_element(),
                ],
                cx,
            ))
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
    let is_recomp = id.runner == Runner::Recomp;
    let is_installed = game.is_installed;
    let is_browser = game.browser_url.is_some();
    let is_flatpak = game.flatpak_app_id.is_some();
    let is_ms_store = game.ms_store_aumid.is_some();
    let mut opts = UninstallOptions {
        id: id.clone(),
        title: title.clone(),
        sideload,
        is_installed,
        is_browser,
        is_dlc,
        is_recomp,
        is_romm,
        is_flatpak,
        is_ms_store,
        uses_wine,
        install_path,
        install_size,
        prefix,
        prefix_is_shared,
        sharing: Vec::new(),
        remove_prefix: false,
        delete_files: is_installed && !is_flatpak && !is_ms_store,
        remove_settings: false,
        remove_user_data: false,
        keep_in_library: false,
    };
    opts.keep_in_library = opts.can_keep_in_library();
    let options = cx.new(|_| opts);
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
    let heading = if !is_installed && (sideload || is_recomp) {
        t_args("game.uninstall.remove_title", &[("title", &title)])
    } else {
        t_args("game.uninstall.title", &[("title", &title)])
    };
    if id.runner == Runner::Recomp && is_installed && !is_dlc {
        open_recomp_uninstall(heading, options, window, cx);
    } else {
        open_entity_modal(heading, 42.0, options, window, cx);
    }
}

/// Confirm removing a RomM game from the library (`delete_files: false` so it
/// is excluded from future RomM syncs without deleting local or server files).
pub fn open_remove_romm_dialog(id: GameId, window: &mut Window, cx: &mut App) {
    let Some(game) = backend(cx).game(&id) else {
        return;
    };
    let title = game.title.clone();
    let spec = ConfirmModalSpec::new(
        "remove-romm",
        IconName::Trash,
        t_args("game.romm.remove_title", &[("title", &title)]),
        t("game.romm.remove_description"),
        t("game.common.cancel"),
        t("game.romm.remove_confirm"),
    )
    .danger(true);
    open_confirm_modal(
        spec,
        Rc::new(move |window, cx| {
            let (b, id) = (backend(cx), id.clone());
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
        }),
        window,
        cx,
    );
}

/// Pick a new parent folder and move the game's files there.
pub fn open_move_dialog(id: GameId, window: &mut Window, cx: &mut App) {
    let Some(game) = backend(cx).game(&id) else {
        return;
    };
    let Some(current) = game.install_path() else {
        notify_error(
            t("game.move.failed_generic"),
            &anyhow::anyhow!(t_args("game.move.no_location", &[("title", &game.title)])),
            window,
            cx,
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
            t("game.move.failed_generic"),
            &anyhow::anyhow!(t("game.move.inside_current")),
            window,
            cx,
        );
        return;
    }
    let spec = ConfirmModalSpec::new(
        "move-game",
        IconName::FolderOpen,
        t_args("game.move.title", &[("title", &game.title)]),
        t_args(
            "game.move.description",
            &[
                ("from", &current.display().to_string()),
                ("to", &target.display().to_string()),
            ],
        ),
        t("game.common.cancel"),
        t("game.move.confirm"),
    );
    open_confirm_modal(
        spec,
        Rc::new(move |window, cx| {
            let (b, id, target) = (backend(cx), game.id(), target.clone());
            run_reporting(
                window,
                cx,
                t_args("game.move.failed", &[("title", &game.title)]),
                async move { b.move_install(&id, target).await },
                |_, _, _| {},
            )
            .detach();
        }),
        window,
        cx,
    );
}

/// Ask how to stop a running install: keep the partial download (resumable)
/// or delete it.
pub fn open_cancel_download_dialog(id: GameId, window: &mut Window, cx: &mut App) {
    let title = title_of(&id, cx);
    let spec = ModalShellSpec::new(
        t_args("game.cancel_download.title", &[("title", &title)]),
        32.0,
    );
    let body = Rc::new(|_: &mut Window, _: &mut App| {
        div()
            .text_sm()
            .child(t("game.cancel_download.description"))
            .into_any_element()
    });
    let footer = Rc::new(move |_: &mut Window, cx: &mut App| {
        let (keep_id, delete_id) = (id.clone(), id.clone());
        modal_footer(
            None,
            vec![
                close_modal_button("cancel-dl-back", t("game.cancel_download.keep_installing")),
                CapsuleBtn {
                    on_click: Some(Box::new(move |_, window, cx| {
                        backend(cx).cancel_download(&keep_id, true);
                        window.close_dialog(cx);
                    })),
                    ..CapsuleBtn::outline("cancel-dl-keep", t("game.cancel_download.stop_keep"))
                }
                .into_any_element(),
                CapsuleBtn {
                    on_click: Some(Box::new(move |_, window, cx| {
                        backend(cx).cancel_download(&delete_id, false);
                        window.close_dialog(cx);
                    })),
                    ..CapsuleBtn::danger("cancel-dl-delete", t("game.cancel_download.stop_delete"))
                }
                .into_any_element(),
            ],
            cx,
        )
    });
    open_modal_shell(spec, body, Some(footer), window, cx);
}

#[cfg(test)]
#[path = "manage_tests.rs"]
mod tests;
