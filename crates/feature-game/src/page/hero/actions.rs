//! Split primary button (`Play ▾` / `Install ▾`), unified menu trigger, and
//! navigation button helpers for the game page hero.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement as _, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, canvas, div, px, rems,
};
use irori_core::GameInfo;
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::KeyboardFocusable as _;

use crate::page::GamePage;
use crate::state::PrimaryAction;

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
