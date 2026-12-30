//! "Where I left off" on the game page: a short note under the status, with
//! buttons to change or clear it (clearing offers Undo), or a quiet button
//! to write one.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, px,
};
use irori_core::{GameId, GameInfo};
use irori_ui::i18n::t;
use irori_ui::models;
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::theme::UiColors;

use super::GamePage;
use super::ui::{sm, trunc_xs};

fn icon_action(id: &'static str, icon: IconName, label: SharedString, pill: bool) -> Button {
    Button::new(id)
        .ghost()
        .when_else(pill, |b| b.xsmall().rounded_full(), |b| b.small())
        .icon(icon)
        .tooltip(label.clone())
        .accessibility_label(label)
}

fn left_off_buttons(
    edit_id: &'static str,
    clear_id: &'static str,
    edit_icon: IconName,
    pill: bool,
    game_id: &GameId,
    title: &str,
) -> (Button, Button) {
    let (eid, cid, title) = (game_id.clone(), game_id.clone(), title.to_owned());
    let edit =
        icon_action(edit_id, edit_icon, t("game.left_off.edit"), pill).on_click(move |_, w, cx| {
            irori_ui_dialogs::journal::open_left_off_editor(eid.clone(), &title, w, cx)
        });
    let clear = icon_action(clear_id, IconName::X, t("game.left_off.clear"), pill).on_click(
        move |_, w, cx| irori_ui_dialogs::journal::set_left_off(cid.clone(), String::new(), w, cx),
    );
    (edit, clear)
}

impl GamePage {
    pub(super) fn render_left_off(
        &self,
        game: &Arc<GameInfo>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let note = models(cx)
            .library
            .read(cx)
            .user
            .left_off
            .get(&self.id.key())
            .map(|l| SharedString::from(l.text.clone()));
        let c = UiColors::of(cx);
        let radius = cx.theme().radius_lg;
        let Some(note) = note else {
            let (id, title) = (self.id.clone(), game.title.clone());
            let hover = irori_ui::surface::hover_wash(cx);
            let label = t("game.left_off.write");
            return h_flex()
                .id("left-off-write-card")
                .role(Role::Button)
                .aria_label(label.clone())
                .keyboard_focusable(cx)
                .cursor_pointer()
                .w_full()
                .items_center()
                .gap_2()
                .px_3()
                .py_2()
                .rounded(radius)
                .bg(self.ink.panel)
                .border_1()
                .border_color(c.hairline)
                .hover(move |s| s.bg(hover))
                .child(
                    Icon::new(IconName::Bookmark)
                        .xsmall()
                        .text_color(self.ink.panel_muted),
                )
                .child(trunc_xs(label, self.ink.panel_muted).flex_1().font_medium())
                .child(
                    Icon::new(IconName::Pencil)
                        .xsmall()
                        .text_color(self.ink.panel_muted),
                )
                .on_click(move |_, window, cx| {
                    irori_ui_dialogs::journal::open_left_off_editor(id.clone(), &title, window, cx)
                })
                .into_any_element();
        };
        let (edit, clear) = left_off_buttons(
            "left-off-edit",
            "left-off-clear",
            IconName::Bookmark,
            false,
            &self.id,
            &game.title,
        );
        let ink = self.ink;
        super::panel(ink.panel, cx)
            .gap_1()
            .p_3()
            .border_color(c.border)
            .child(
                h_flex()
                    .w_full()
                    .gap_1()
                    .items_center()
                    .child(
                        Icon::new(IconName::Bookmark)
                            .xsmall()
                            .text_color(ink.panel_muted),
                    )
                    .child(
                        trunc_xs(t("game.left_off.title"), ink.panel_muted)
                            .flex_1()
                            .font_semibold(),
                    )
                    .child(edit)
                    .child(clear),
            )
            .child(sm(note, ink.text).w_full().line_clamp(4))
            .into_any_element()
    }

    /// Main-column callout banner shown only when a "Where I left off" note exists.
    pub(super) fn render_left_off_callout(
        &self,
        game: &Arc<GameInfo>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let note = models(cx)
            .library
            .read(cx)
            .user
            .left_off
            .get(&self.id.key())?
            .text
            .clone();
        let c = UiColors::of(cx);
        let th = cx.theme();
        let tint_bg = c
            .primary
            .opacity(if th.mode.is_dark() { 0.13 } else { 0.09 });
        let (edit, clear) = left_off_buttons(
            "left-off-callout-edit",
            "left-off-callout-clear",
            IconName::Pencil,
            true,
            &self.id,
            &game.title,
        );
        let body = v_flex()
            .flex_1()
            .min_w_0()
            .gap_1()
            .child(super::caption(t("game.left_off.title"), c.primary))
            .child(sm(note, self.ink.text).w_full());
        Some(
            h_flex()
                .id("game-left-off-callout")
                .debug_selector(|| "game-left-off-callout".into())
                .w_full()
                .items_start()
                .justify_between()
                .gap_3()
                .px_4()
                .py_3()
                .rounded(th.radius_lg)
                .bg(tint_bg)
                .border_1()
                .border_color(c.primary.opacity(0.42))
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_start()
                        .gap_2p5()
                        .child(
                            div()
                                .pt(px(2.))
                                .flex_shrink_0()
                                .child(Icon::new(IconName::Bookmark).small().text_color(c.primary)),
                        )
                        .child(body),
                )
                .child(
                    h_flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap_1()
                        .child(edit)
                        .child(clear),
                )
                .into_any_element(),
        )
    }
}
