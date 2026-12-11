//! Split play button and navigation button helpers for the game page hero.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, IntoElement as _, ParentElement as _, Styled as _, div, px, rems,
};
use irori_services::LaunchParams;
use irori_ui::i18n::t;

use crate::ops;
use crate::page::GamePage;

use super::PILL;

impl GamePage {
    /// Whether Play gets a ▾ menu (launch options, the user's own actions,
    /// sandbox and one-off variants). More actions leaves those to it.
    pub(crate) fn offers_play_menu(&self, cx: &App) -> bool {
        self.launch_options.len() > 1
            || !irori_ui::user_actions::list(&self.id, cx).is_empty()
            || self.id.runner.manages_installs()
    }

    /// Play as a split button: launch options (when the store offers
    /// several), the user's own actions and one-off variants (verbose logs,
    /// no update check).
    pub(super) fn render_play_button(
        &self,
        stacked: bool,
        is_browser: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let has_menu = self.offers_play_menu(cx);
        let play = self.render_play_pill(stacked, false, has_menu, cx);
        if !has_menu {
            return play;
        }
        let page = cx.entity();
        let options = if self.launch_options.len() > 1 {
            self.launch_options.clone()
        } else {
            Vec::new()
        };
        let current = self.selected_option.clone();
        let emulated = self.id.runner == irori_core::Runner::Emulation;
        let can_sandbox = irori_runtime::sandbox::applies_to(self.id.runner) && !is_browser;
        let configured_sandbox = self.sandbox;
        let show_prepare = self.needs_prepare;
        let id = self.id.clone();
        let (fill, ink) = {
            let t = cx.theme();
            (t.primary, t.primary_foreground)
        };
        let more = Button::new("play-with")
            .primary()
            .rounded_r_full()
            .rounded_l(px(0.))
            .h(rems(2.75))
            .px_3()
            .icon(Icon::new(IconName::ChevronDown).small().text_color(ink))
            .accessibility_label(t("game.hero.play_with"))
            .tooltip(t("game.hero.play_with"))
            .dropdown_menu(move |mut menu, _, cx| {
                menu = menu.label(t("game.hero.play_with"));
                if show_prepare {
                    let i = id.clone();
                    menu = menu
                        .item(
                            PopupMenuItem::new(t("game.menu.prepare_first_launch"))
                                .icon(IconName::Wrench)
                                .on_click(move |_, window, cx| {
                                    ops::prepare_game(&i, window, cx).detach();
                                }),
                        )
                        .separator();
                }
                for option in &options {
                    let page = page.clone();
                    let chosen = option.clone();
                    menu = menu.item(
                        PopupMenuItem::new(option.label())
                            .checked(current.as_ref() == Some(option))
                            .on_click(move |_, window, cx| {
                                let chosen = chosen.clone();
                                page.update(cx, |p, cx| p.play(Some(chosen), window, cx));
                            }),
                    );
                }
                if !options.is_empty() {
                    menu = menu.separator();
                }
                if emulated {
                    let id = id.clone();
                    menu = menu
                        .item(
                            PopupMenuItem::new(t("game.play_with.menu"))
                                .icon(IconName::Joystick)
                                .on_click(move |_, window, cx| {
                                    crate::open_play_with_dialog(id.clone(), window, cx)
                                }),
                        )
                        .separator();
                }
                menu = irori_ui::user_actions::menu_items(menu, &id, true, cx).separator();
                if can_sandbox {
                    let (page, option) = (page.clone(), current.clone());
                    menu = menu.item(
                        PopupMenuItem::new(t("game.menu.play_sandboxed"))
                            .icon(IconName::ShieldCheck)
                            .on_click(move |_, window, cx| {
                                let p = crate::page::sandbox::run_sandboxed_params(
                                    configured_sandbox,
                                    option.clone(),
                                );
                                page.update(cx, |page, cx| page.play_with(p, window, cx));
                            }),
                    );
                }
                for (label, icon, params) in crate::page::menu::PLAY_VARIANTS {
                    let page = page.clone();
                    let option = current.clone();
                    menu = menu.item(PopupMenuItem::new(t(label)).icon(icon).on_click(
                        move |_, window, cx| {
                            let p = params(LaunchParams {
                                option: option.clone(),
                                ..Default::default()
                            });
                            page.update(cx, |page, cx| page.play_with(p, window, cx));
                        },
                    ));
                }
                menu
            });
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
