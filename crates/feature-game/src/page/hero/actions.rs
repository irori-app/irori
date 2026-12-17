//! Primary hero action controls (`render_primary`, split `Play ▾` /
//! `Install ▾` buttons, unified menu trigger) and navigation button helpers.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::component::select::Select;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, InteractiveElement as _, IntoElement as _, ParentElement as _,
    Role, StatefulInteractiveElement as _, Styled as _, canvas, div, px, rems,
};
use irori_core::{GameInfo, StatusKind};
use irori_services::LaunchParams;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::{backend, models};

use crate::page::GamePage;
use crate::state::PrimaryAction;
use crate::{manage, ops};

use super::PILL;

impl GamePage {
    /// Whether the primary action button (`Play ▾` or `Install ▾`) hosts the
    /// unified game menu, replacing the standalone `...` button in the tools
    /// row. Other states (`Stop`, `Downloading`, `ReadOnly`, `viewer_mode`…)
    /// keep the fallback `...` button so actions remain reachable without
    /// risking accidental clicks on `Stop` or `Cancel`.
    pub(crate) fn primary_hosts_game_menu(&self, cx: &App) -> bool {
        !irori_ui::models::viewer_mode(cx)
            && matches!(
                self.primary_action(cx),
                Some(PrimaryAction::Play | PrimaryAction::Install)
            )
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
            v_flex().gap_2()
        } else {
            h_flex().gap_2().flex_wrap()
        };
        match action {
            PrimaryAction::Install => {
                let show_bottle = crate::page::prepare_strip::can_install_in_windows_bottle(
                    cfg!(target_os = "macos"),
                    game,
                    self.extra.ready(),
                    crate::page::prepare_strip::bottle_is_active(cx),
                );
                let bottle_id = id.clone();
                row.child(self.render_install_button(game, stacked, cx))
                    .when(show_bottle, |r| {
                        r.child(
                            Button::new("install-in-windows-bottle")
                                .large()
                                .outline()
                                .rounded(PILL)
                                .icon(IconName::Package)
                                .label(t("game.hero.install_in_bottle"))
                                .tooltip(t("game.hero.install_in_bottle.tip"))
                                .on_click(move |_, window, cx| {
                                    ops::install_in_bottle(&bottle_id, window, cx)
                                }),
                        )
                    })
                    .into_any_element()
            }
            PrimaryAction::Play => row
                .child(self.render_play_button(game, stacked, cx))
                .when(stacked && self.launch_options.len() > 1, |r| {
                    r.child(
                        Select::new(&self.launch_select)
                            .placeholder(t("game.hero.launch_option_placeholder")),
                    )
                })
                .into_any_element(),
            PrimaryAction::Update => row
                .child(
                    Button::new("primary-action")
                        .primary()
                        .large()
                        .rounded(PILL)
                        .icon(IconName::CloudDownload)
                        .label(t("game.action.update"))
                        .on_click(cx.listener(|this, _, window, cx| this.run_primary(window, cx))),
                )
                .child(
                    Button::new("play-without-update")
                        .large()
                        .outline()
                        .rounded(PILL)
                        .icon(IconName::Play)
                        .label(t("game.action.play"))
                        .tooltip(t("game.hero.play_without_update"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            let params = LaunchParams {
                                option: this.selected_option.clone(),
                                skip_version_check: true,
                                ..Default::default()
                            };
                            this.play_with(params, window, cx);
                        })),
                )
                .into_any_element(),
            PrimaryAction::Stop => row
                .child({
                    let id = id.clone();
                    Button::new("back-to-game")
                        .debug_selector(|| "back-to-game".into())
                        .primary()
                        .large()
                        .rounded(PILL)
                        .icon(IconName::AppWindow)
                        .label(t("game.hero.back_to_game"))
                        .tooltip(t("game.hero.back_to_game_tooltip"))
                        .on_click(move |_, window, cx| {
                            irori_ui::game_window::back_to_game(id.clone(), window, cx)
                        })
                })
                .child(
                    Button::new("primary-action")
                        .large()
                        .rounded(PILL)
                        .icon(IconName::Square)
                        .label(t("game.action.stop"))
                        .loading(self.pending.contains("stop"))
                        .on_click(cx.listener(|this, _, window, cx| this.run_primary(window, cx))),
                )
                .child(
                    Button::new("running-log")
                        .large()
                        .ghost()
                        .rounded(PILL)
                        .icon(IconName::Stethoscope)
                        .label(t("game.menu.diagnostics"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            crate::open_diagnostics(this.id.clone(), window, cx)
                        })),
                )
                .into_any_element(),
            PrimaryAction::Launching => row
                .child(
                    Button::new("primary-action")
                        .primary()
                        .large()
                        .rounded(PILL)
                        .label(t("game.action.launching"))
                        .loading(true)
                        .disabled(true),
                )
                .child(
                    Button::new("cancel-launch")
                        .debug_selector(|| "cancel-launch".into())
                        .large()
                        .ghost()
                        .rounded(PILL)
                        .icon(IconName::X)
                        .label(t("game.hero.cancel_launch"))
                        .tooltip(t("game.hero.cancel_launch_tooltip"))
                        .on_click(move |_, _, cx| ops::cancel_launch(&id, cx)),
                )
                .into_any_element(),
            PrimaryAction::Downloading { update } => row
                .child(
                    Button::new("primary-action")
                        .large()
                        .outline()
                        .rounded(PILL)
                        .icon(IconName::Pause)
                        .label(t("game.hero.pause"))
                        .tooltip(t("game.hero.pause_tooltip"))
                        .on_click(|_, _, cx| ops::pause_downloads(cx)),
                )
                .child(
                    Button::new("cancel-download")
                        .large()
                        .ghost()
                        .rounded(PILL)
                        .icon(IconName::X)
                        .label(if update {
                            t("game.hero.cancel_update")
                        } else {
                            t("game.hero.cancel_install")
                        })
                        .on_click(move |_, window, cx| {
                            if update {
                                ops::cancel_download(&id, true, cx);
                            } else {
                                manage::open_cancel_download_dialog(id.clone(), window, cx);
                            }
                        }),
                )
                .into_any_element(),
            PrimaryAction::Resume => {
                let installed = game.is_installed;
                row.child(
                    Button::new("primary-action")
                        .primary()
                        .large()
                        .rounded(PILL)
                        .icon(IconName::Play)
                        .label(t("game.action.resume"))
                        .on_click(cx.listener(|this, _, window, cx| this.run_primary(window, cx))),
                )
                .child(
                    Button::new("cancel-download")
                        .large()
                        .ghost()
                        .rounded(PILL)
                        .icon(IconName::X)
                        .label(t("game.hero.cancel_install"))
                        .on_click(move |_, window, cx| {
                            if installed {
                                ops::cancel_download(&id, true, cx);
                            } else {
                                manage::open_cancel_download_dialog(id.clone(), window, cx);
                            }
                        }),
                )
                .into_any_element()
            }
            PrimaryAction::Queued => {
                let position = models(cx)
                    .downloads
                    .read(cx)
                    .queue
                    .active
                    .iter()
                    .position(|i| i.id == self.id);
                row.child(
                    Button::new("primary-action")
                        .large()
                        .outline()
                        .rounded(PILL)
                        .icon(IconName::X)
                        .label(t("game.action.remove_from_queue"))
                        .on_click(cx.listener(|this, _, window, cx| this.run_primary(window, cx))),
                )
                .when_some(position, |r, p| {
                    r.child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(t_args(
                                "game.hero.queue_position",
                                &[("position", &(p + 1).to_string())],
                            )),
                    )
                })
                .into_any_element()
            }
            PrimaryAction::Busy(StatusKind::Redist) if backend(cx).is_preparing(&self.id) => row
                .child(
                    Button::new("primary-action")
                        .primary()
                        .large()
                        .rounded(PILL)
                        .icon(IconName::Play)
                        .label(t("game.prepare.start_when_ready"))
                        .on_click(cx.listener(|this, _, window, cx| this.play(None, window, cx))),
                )
                .child(
                    Button::new("cancel-prepare")
                        .large()
                        .ghost()
                        .rounded(PILL)
                        .icon(IconName::X)
                        .label(t("game.common.cancel"))
                        .on_click(move |_, _, cx| ops::cancel_prepare(&id, cx)),
                )
                .into_any_element(),
            PrimaryAction::Busy(kind) => row
                .child(
                    Button::new("primary-action")
                        .large()
                        .rounded(PILL)
                        .label(crate::i18n::status_label(kind))
                        .loading(true)
                        .disabled(true),
                )
                .into_any_element(),
            PrimaryAction::Missing => row
                .child(
                    Button::new("primary-action")
                        .primary()
                        .large()
                        .rounded(PILL)
                        .icon(IconName::FolderSearch)
                        .label(t("game.action.locate_files"))
                        .on_click(cx.listener(|this, _, window, cx| this.run_primary(window, cx))),
                )
                .into_any_element(),
            PrimaryAction::NotInstallable | PrimaryAction::Unsupported => row
                .child(
                    Button::new("primary-action")
                        .large()
                        .rounded(PILL)
                        .icon(IconName::Ban)
                        .label(action.label())
                        .disabled(true),
                )
                .into_any_element(),
            PrimaryAction::ReadOnly => div().into_any_element(),
        }
    }

    /// Play as a signature primary capsule (or left half of the split capsule
    /// when `has_menu` is true).
    pub(super) fn render_play_pill(
        &self,
        stacked: bool,
        compact: bool,
        has_menu: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (fill, ink) = (theme.primary, theme.primary_foreground);
        let label = t("game.action.play");
        div()
            .id("primary-action")
            .role(Role::Button)
            .aria_label(label.clone())
            .keyboard_focusable(cx)
            .when_else(stacked, |d| d.flex_1().min_w_0(), |d| d.flex_shrink_0())
            .h(rems(if compact { 2.25 } else { 2.75 }))
            .when_else(compact, |d| d.px_4().text_sm(), |d| d.px_6())
            .flex()
            .items_center()
            .justify_center()
            .gap_2()
            .when_else(
                has_menu,
                |d| d.rounded_l_full().rounded_r(px(0.)),
                |d| d.rounded(PILL).shadow_md(),
            )
            .bg(fill)
            .text_color(ink)
            .font_extrabold()
            .cursor_pointer()
            .hover(|s| s.bg(fill.opacity(0.88)))
            .active(|s| s.bg(fill.opacity(0.76)))
            .child(Icon::new(IconName::Play).text_color(ink))
            .child(div().min_w_0().truncate().child(label))
            .on_click(cx.listener(|this, _, window, cx| this.run_primary(window, cx)))
            .into_any_element()
    }

    /// Right-half chevron button of a split primary pill (`Play ▾` /
    /// `Install ▾`) that opens the unified game menu and measures its own
    /// bottom edge for dropdown clamping.
    fn render_split_menu_trigger(&self, game: &GameInfo, cx: &mut Context<Self>) -> AnyElement {
        let menu_id = self.id.clone();
        let shortcuts = self.shortcuts_exist;
        let store_url = self.store_url(game);
        let page = cx.entity().downgrade();
        let anchor_bottom = self.more_anchor_bottom.clone();
        let measure_anchor = self.more_anchor_bottom.clone();
        let ink = cx.theme().primary_foreground;
        let anchor_measure = canvas(
            move |bounds, _, _| {
                measure_anchor.set(Some(bounds.bottom()));
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();

        div()
            .relative()
            .debug_selector(|| "game-more-trigger".into())
            .child(anchor_measure)
            .child(
                Button::new("game-more")
                    .primary()
                    .rounded_r_full()
                    .rounded_l(px(0.))
                    .h(rems(2.75))
                    .px_3()
                    .icon(Icon::new(IconName::ChevronDown).small().text_color(ink))
                    .accessibility_label(t("game.hero.more_actions"))
                    .tooltip(t("game.hero.more_actions"))
                    .dropdown_menu(move |menu, window, cx| {
                        crate::page::menu::build_menu(
                            menu,
                            &menu_id,
                            crate::page::menu::MenuOptions {
                                shortcuts_exist: shortcuts,
                                store_url: store_url.clone(),
                                page: Some(page.clone()),
                                anchor_bottom: anchor_bottom.get(),
                            },
                            window,
                            cx,
                        )
                    }),
            )
            .into_any_element()
    }

    /// Play as a unified split button (`Play ▾`) whose chevron hosts the full
    /// game menu (including `Play with >`).
    pub(super) fn render_play_button(
        &self,
        game: &GameInfo,
        stacked: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let play = self.render_play_pill(stacked, false, true, cx);
        let (fill, ink) = {
            let t = cx.theme();
            (t.primary, t.primary_foreground)
        };
        let more = self.render_split_menu_trigger(game, cx);
        h_flex()
            .when(stacked, |r| r.w_full())
            .items_center()
            .rounded_full()
            .bg(fill)
            .shadow_md()
            .child(play)
            .child(div().w(px(1.)).h(rems(1.35)).bg(ink.opacity(0.24)))
            .child(more)
            .into_any_element()
    }

    /// Install as a unified split button (`Install… ▾`) whose chevron hosts the
    /// game menu (import, shortcuts, open, edit, hide).
    pub(super) fn render_install_button(
        &self,
        game: &GameInfo,
        stacked: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (fill, ink) = {
            let t = cx.theme();
            (t.primary, t.primary_foreground)
        };
        let label = if backend(cx).store_manages_installs(self.id.runner) {
            t("game.common.install_ellipsis")
        } else {
            t_args(
                "game.menu.install_in_client",
                &[("store", self.id.runner.store_name())],
            )
        };
        let install = div()
            .id("primary-action")
            .role(Role::Button)
            .aria_label(label.clone())
            .keyboard_focusable(cx)
            .when_else(stacked, |d| d.flex_1().min_w_0(), |d| d.flex_shrink_0())
            .h(rems(2.75))
            .px_6()
            .flex()
            .items_center()
            .justify_center()
            .gap_2()
            .rounded_l_full()
            .rounded_r(px(0.))
            .bg(fill)
            .text_color(ink)
            .font_extrabold()
            .cursor_pointer()
            .hover(|s| s.bg(fill.opacity(0.88)))
            .active(|s| s.bg(fill.opacity(0.76)))
            .child(Icon::new(IconName::Download).text_color(ink))
            .child(div().min_w_0().truncate().child(label))
            .on_click(cx.listener(|this, _, window, cx| this.run_primary(window, cx)));
        let more = self.render_split_menu_trigger(game, cx);
        h_flex()
            .when(stacked, |r| r.w_full())
            .items_center()
            .rounded_full()
            .bg(fill)
            .shadow_md()
            .child(install)
            .child(div().w(px(1.)).h(rems(1.35)).bg(ink.opacity(0.24)))
            .child(more)
            .into_any_element()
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

/// Returns to where the page was opened from: the library when that is where
/// the user came from or there is no history (opened from a link), "Back"
/// otherwise.
pub(super) fn back_button(cx: &App) -> Button {
    let previous = irori_ui::nav::navigator(cx).read(cx).previous().cloned();
    let button = Button::new("game-back").ghost().icon(IconName::ArrowLeft);
    match previous {
        None => button
            .label(t("game.page.library"))
            .tooltip(t("game.page.back_to_library"))
            .on_click(|_, _, cx| irori_ui::navigate(irori_ui::Route::Library, cx)),
        Some(route) => button
            .label(if route == irori_ui::Route::Library {
                t("game.page.library")
            } else {
                t("game.page.back")
            })
            .tooltip(t("game.page.back"))
            .on_click(|_, _, cx| irori_ui::nav::go_back(cx)),
    }
}
