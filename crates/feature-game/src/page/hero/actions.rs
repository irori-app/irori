//! Primary hero action controls (`render_primary`, split `Play ▾` /
//! `Install ▾` buttons, unified menu trigger) and navigation button helpers.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu};
use gpui_kit::component::select::Select;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, InteractiveElement as _, IntoElement as _, ParentElement as _,
    Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window, canvas, div, px,
    rems,
};
use irori_core::{GameId, GameInfo, StatusKind};
use irori_services::LaunchParams;
use irori_ui::i18n::{t, t_args};
use irori_ui::pack_theme::game_accent;
use irori_ui::style::ActionColors;
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::{backend, models};

use crate::page::GamePage;
use crate::page::ui::sm;
use crate::state::PrimaryAction;
use crate::{manage, ops};

use super::PILL;

fn large_pill(id: &'static str, label: SharedString) -> Button {
    Button::new(id).large().rounded(PILL).label(label)
}

fn cancel_download_btn(id: GameId, label: SharedString, direct: bool) -> Button {
    large_pill("cancel-download", label)
        .ghost()
        .icon(IconName::X)
        .on_click(move |_, window, cx| {
            if direct {
                ops::cancel_download(&id, true, cx);
            } else {
                manage::open_cancel_download_dialog(id.clone(), window, cx);
            }
        })
}

impl GamePage {
    /// Whether `Play ▾` / `Install ▾` hosts the unified game menu (replacing `…`).
    pub(crate) fn primary_hosts_game_menu(&self, cx: &App) -> bool {
        !irori_ui::models::viewer_mode(cx)
            && matches!(
                self.primary_action(cx),
                Some(PrimaryAction::Play | PrimaryAction::Install)
            )
    }

    pub(super) fn page_menu_builder(
        &self,
        game: &GameInfo,
        use_anchor: bool,
        cx: &Context<Self>,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
        let (menu_id, shortcuts, store_url, page) = (
            self.id.clone(),
            self.shortcuts_exist,
            self.store_url(game),
            cx.entity().downgrade(),
        );
        let anchor_bottom = use_anchor.then(|| self.more_anchor_bottom.clone());
        move |menu, window, cx| {
            crate::page::menu::build_menu(
                menu,
                &menu_id,
                crate::page::menu::MenuOptions {
                    shortcuts_exist: shortcuts,
                    store_url: store_url.clone(),
                    page: Some(page.clone()),
                    anchor_bottom: anchor_bottom.as_ref().and_then(|c| c.get()),
                },
                window,
                cx,
            )
        }
    }

    /// Wrap `button` as the `"game-more-trigger"` dropdown anchor and measure
    /// its bottom edge during prepaint for dropdown clamping.
    pub(super) fn more_menu_trigger(
        &self,
        button: Button,
        game: &GameInfo,
        cx: &Context<Self>,
    ) -> AnyElement {
        let measure_anchor = self.more_anchor_bottom.clone();
        let anchor_measure = canvas(
            move |bounds, _, _| measure_anchor.set(Some(bounds.bottom())),
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();
        div()
            .relative()
            .flex_shrink_0()
            .debug_selector(|| "game-more-trigger".into())
            .child(anchor_measure)
            .child(button.dropdown_menu(self.page_menu_builder(game, true, cx)))
            .into_any_element()
    }

    /// The primary action and its companions, side by side or, `stacked`,
    /// one above the other at the column's width.
    pub(in crate::page) fn render_primary(
        &mut self,
        action: PrimaryAction,
        game: &GameInfo,
        stacked: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if irori_ui::models::viewer_mode(cx) && !matches!(action, PrimaryAction::Stop) {
            return gpui_kit::Empty.into_any_element();
        }
        let id = self.id.clone();
        let row: Div = if stacked {
            v_flex().w_full()
        } else {
            h_flex().flex_wrap()
        }
        .gap_2();
        let run_primary = cx.listener(|this, _, window, cx| this.run_primary(window, cx));
        match action {
            PrimaryAction::Install => {
                let show_bottle = crate::page::prepare_strip::can_install_in_windows_bottle(
                    cfg!(target_os = "macos"),
                    game,
                    self.extra.ready(),
                    crate::page::prepare_strip::bottle_is_active(cx),
                );
                row.child(self.render_install_button(game, stacked, cx))
                    .when(show_bottle, |r| {
                        r.child(
                            large_pill(
                                "install-in-windows-bottle",
                                t("game.hero.install_in_bottle"),
                            )
                            .outline()
                            .icon(IconName::Package)
                            .tooltip(t("game.hero.install_in_bottle.tip"))
                            .on_click(move |_, w, cx| ops::install_in_bottle(&id, w, cx)),
                        )
                    })
            }
            PrimaryAction::Play => row
                .child(self.render_split_primary(
                    IconName::Play,
                    t("game.action.play"),
                    game,
                    stacked,
                    cx,
                ))
                .when(stacked && self.launch_options.len() > 1, |r| {
                    r.child(
                        Select::new(&self.launch_select)
                            .placeholder(t("game.hero.launch_option_placeholder")),
                    )
                }),
            PrimaryAction::Update => row
                .child(
                    large_pill("primary-action", t("game.action.update"))
                        .primary()
                        .icon(IconName::CloudDownload)
                        .on_click(run_primary),
                )
                .child(
                    large_pill("play-without-update", t("game.action.play"))
                        .outline()
                        .icon(IconName::Play)
                        .tooltip(t("game.hero.play_without_update"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            let params = LaunchParams {
                                option: this.selected_option.clone(),
                                skip_version_check: true,
                                ..Default::default()
                            };
                            this.play_with(params, window, cx);
                        })),
                ),
            PrimaryAction::Stop => row
                .child(
                    large_pill("back-to-game", t("game.hero.back_to_game"))
                        .debug_selector(|| "back-to-game".into())
                        .primary()
                        .icon(IconName::AppWindow)
                        .tooltip(t("game.hero.back_to_game_tooltip"))
                        .on_click(move |_, window, cx| {
                            irori_ui::game_window::back_to_game(id.clone(), window, cx)
                        }),
                )
                .child(
                    large_pill("primary-action", t("game.action.stop"))
                        .icon(IconName::Square)
                        .loading(self.pending.contains("stop"))
                        .on_click(run_primary),
                )
                .child(
                    large_pill("running-log", t("game.menu.diagnostics"))
                        .ghost()
                        .icon(IconName::Stethoscope)
                        .on_click(cx.listener(|this, _, window, cx| {
                            crate::open_diagnostics(this.id.clone(), window, cx)
                        })),
                ),
            PrimaryAction::Launching => row
                .child(
                    large_pill("primary-action", t("game.action.launching"))
                        .primary()
                        .loading(true)
                        .disabled(true),
                )
                .child(
                    large_pill("cancel-launch", t("game.hero.cancel_launch"))
                        .debug_selector(|| "cancel-launch".into())
                        .ghost()
                        .icon(IconName::X)
                        .tooltip(t("game.hero.cancel_launch_tooltip"))
                        .on_click(move |_, _, cx| ops::cancel_launch(&id, cx)),
                ),
            PrimaryAction::Downloading { update } => {
                let cancel_key = if update {
                    "game.hero.cancel_update"
                } else {
                    "game.hero.cancel_install"
                };
                row.child(
                    large_pill("primary-action", t("game.hero.pause"))
                        .outline()
                        .icon(IconName::Pause)
                        .tooltip(t("game.hero.pause_tooltip"))
                        .on_click(|_, _, cx| ops::pause_downloads(cx)),
                )
                .child(cancel_download_btn(id, t(cancel_key), update))
            }
            PrimaryAction::Resume => row
                .child(
                    large_pill("primary-action", t("game.action.resume"))
                        .primary()
                        .icon(IconName::Play)
                        .on_click(run_primary),
                )
                .child(cancel_download_btn(
                    id,
                    t("game.hero.cancel_install"),
                    game.is_installed,
                )),
            PrimaryAction::Queued => {
                let position = models(cx)
                    .downloads
                    .read(cx)
                    .queue
                    .active
                    .iter()
                    .position(|i| i.id == self.id);
                row.child(
                    large_pill("primary-action", t("game.action.remove_from_queue"))
                        .outline()
                        .icon(IconName::X)
                        .on_click(run_primary),
                )
                .when_some(position, |r, p| {
                    r.child(sm(
                        t_args(
                            "game.hero.queue_position",
                            &[("position", &(p + 1).to_string())],
                        ),
                        cx.theme().muted_foreground,
                    ))
                })
            }
            PrimaryAction::Busy(StatusKind::Redist) if backend(cx).is_preparing(&self.id) => row
                .child(
                    large_pill("primary-action", t("game.prepare.start_when_ready"))
                        .primary()
                        .icon(IconName::Play)
                        .on_click(cx.listener(|this, _, w, cx| this.play(None, w, cx))),
                )
                .child(
                    large_pill("cancel-prepare", t("game.common.cancel"))
                        .ghost()
                        .icon(IconName::X)
                        .on_click(move |_, _, cx| ops::cancel_prepare(&id, cx)),
                ),
            PrimaryAction::Busy(kind) => row.child(
                large_pill("primary-action", crate::i18n::status_label(kind))
                    .loading(true)
                    .disabled(true),
            ),
            PrimaryAction::Missing => row.child(
                large_pill("primary-action", t("game.action.locate_files"))
                    .primary()
                    .icon(IconName::FolderSearch)
                    .on_click(run_primary),
            ),
            PrimaryAction::NotInstallable | PrimaryAction::Unsupported => row.child(
                large_pill("primary-action", action.label())
                    .icon(IconName::Ban)
                    .disabled(true),
            ),
            PrimaryAction::ReadOnly => div(),
        }
        .into_any_element()
    }

    pub(super) fn action_colors(game: &GameInfo, cx: &mut Context<Self>) -> Option<ActionColors> {
        let prefs = &models(cx).settings.read(cx).app.ui;
        let accent = game_accent(prefs, cx)?;
        let url = game
            .hero_art()
            .or_else(|| game.wide_cover_art())
            .or_else(|| game.cover_art())?;
        let ambient = irori_ui::art::ambient(url, cx)?;
        Some(accent.colors(ambient.rgb))
    }

    pub(super) fn render_primary_pill(
        &self,
        icon: IconName,
        label: SharedString,
        stacked: bool,
        compact: bool,
        art: Option<ActionColors>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let fill = cx.theme().primary;
        let ActionColors {
            fill,
            ink,
            hover,
            pressed,
        } = art.unwrap_or(ActionColors {
            fill,
            ink: cx.theme().primary_foreground,
            hover: fill.opacity(0.88),
            pressed: fill.opacity(0.76),
        });
        let truncate = stacked && label.chars().count() > 12;
        div()
            .id("primary-action")
            .debug_selector(|| "primary-action-pill".into())
            .role(Role::Button)
            .aria_label(label.clone())
            .keyboard_focusable(cx)
            .when_else(stacked, |d| d.flex_1().min_w_0(), |d| d.flex_shrink_0())
            .h(rems(if compact { 2.25 } else { 2.75 }))
            .px(rems(if compact || stacked { 1.0 } else { 1.5 }))
            .when(compact, |d| d.text_sm())
            .flex()
            .items_center()
            .justify_center()
            .gap_2()
            .when_else(
                !compact,
                |d| d.rounded_l_full().rounded_r(px(0.)),
                |d| d.rounded(PILL).shadow_md(),
            )
            .bg(fill)
            .text_color(ink)
            .font_extrabold()
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .active(move |s| s.bg(pressed))
            .child(Icon::new(icon).flex_shrink_0().text_color(ink))
            .child(
                div()
                    .debug_selector(|| "primary-action-label".into())
                    .when_else(
                        truncate,
                        |d| d.min_w_0().truncate(),
                        |d| d.whitespace_nowrap(),
                    )
                    .child(label),
            )
            .on_click(cx.listener(|this, _, window, cx| this.run_primary(window, cx)))
            .into_any_element()
    }

    fn render_split_primary(
        &self,
        icon: IconName,
        label: SharedString,
        game: &GameInfo,
        stacked: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let art = Self::action_colors(game, cx);
        let pill = self.render_primary_pill(icon, label, stacked, false, art, cx);
        let (fill, ink) = art.map_or((cx.theme().primary, cx.theme().primary_foreground), |c| {
            (c.fill, c.ink)
        });
        let chevron = Button::new("game-more")
            .primary()
            .when_some(art, |button, c| {
                button.custom(
                    ButtonCustomVariant::new(cx)
                        .foreground(c.ink)
                        .hover(c.hover)
                        .active(c.pressed),
                )
            })
            .rounded_r_full()
            .rounded_l(px(0.))
            .h(rems(2.75))
            .px_3()
            .icon(Icon::new(IconName::ChevronDown).small().text_color(ink))
            .accessibility_label(t("game.hero.more_actions"))
            .tooltip(t("game.hero.more_actions"));
        let more = self.more_menu_trigger(chevron, game, cx);
        h_flex()
            .when_else(stacked, |r| r.w_full().min_w_0(), |r| r.flex_shrink_0())
            .items_center()
            .rounded_full()
            .bg(fill)
            .shadow_md()
            .child(pill)
            .child(
                div()
                    .flex_shrink_0()
                    .w(px(1.))
                    .h(rems(1.35))
                    .bg(ink.opacity(0.24)),
            )
            .child(more)
            .into_any_element()
    }

    /// Install as a unified split button (`Install… ▾`) hosting the game menu.
    pub(super) fn render_install_button(
        &self,
        game: &GameInfo,
        stacked: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let label = if backend(cx).store_manages_installs(&self.id.runner) {
            t("game.common.install_ellipsis")
        } else {
            t_args(
                "game.menu.install_in_client",
                &[("store", self.id.runner.store_name())],
            )
        };
        self.render_split_primary(IconName::Download, label, game, stacked, cx)
    }
}

/// Opens the game's own page, from the library's views of it.
pub(in crate::page) fn open_page_button(id: &irori_core::GameId) -> Button {
    let id = id.clone();
    Button::new("game-open-page")
        .outline()
        .rounded(PILL)
        .icon(IconName::Maximize2)
        .label(t("game.panel.open_page"))
        .on_click(move |_, _, cx| irori_ui::navigate(irori_ui::Route::Game(id.clone()), cx))
}

/// Returns to the previous page, or Library when opened directly.
pub(super) fn back_button(cx: &App) -> Button {
    let prev = irori_ui::nav::navigator(cx).read(cx).previous().cloned();
    let is_lib = prev.is_none() || prev == Some(irori_ui::Route::Library);
    let tip = if prev.is_none() {
        "game.page.back_to_library"
    } else {
        "game.page.back"
    };
    Button::new("game-back")
        .ghost()
        .icon(IconName::ArrowLeft)
        .label(t(if is_lib {
            "game.page.library"
        } else {
            "game.page.back"
        }))
        .tooltip(t(tip))
        .on_click(move |_, _, cx| {
            if prev.is_none() {
                irori_ui::navigate(irori_ui::Route::Library, cx)
            } else {
                irori_ui::nav::go_back(cx)
            }
        })
}
