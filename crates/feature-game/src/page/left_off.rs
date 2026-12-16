//! "Where I left off" on the game page: a short note under the status, with
//! buttons to change or clear it (clearing offers Undo), or a quiet button
//! to write one. The note itself lives in the user data
//! (`UserData::left_off`) and travels with backups and sync.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, px,
};
use irori_core::GameInfo;
use irori_ui::i18n::t;
use irori_ui::models;
use irori_ui::style::KeyboardFocusable as _;

use super::GamePage;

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
        let (id, title) = (self.id.clone(), game.title.clone());
        let edit = move |label: Option<SharedString>| {
            let (id, title) = (id.clone(), title.clone());
            let button = Button::new("left-off-edit")
                .ghost()
                .small()
                .icon(IconName::Bookmark)
                .on_click(move |_, window, cx| {
                    irori_ui::journal::open_left_off_editor(id.clone(), &title, window, cx)
                });
            match label {
                Some(label) => button.label(label),
                None => button
                    .tooltip(t("game.left_off.edit"))
                    .accessibility_label(t("game.left_off.edit")),
            }
        };
        let Some(note) = note else {
            let (id, title) = (self.id.clone(), game.title.clone());
            let hairline = irori_ui::surface::hairline_color(cx);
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
                .rounded(cx.theme().radius_lg)
                .bg(self.ink.panel)
                .border_1()
                .border_color(hairline)
                .hover(move |s| s.bg(hover))
                .child(
                    Icon::new(IconName::Bookmark)
                        .xsmall()
                        .text_color(self.ink.panel_muted),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .font_medium()
                        .text_color(self.ink.panel_muted)
                        .child(label),
                )
                .child(
                    Icon::new(IconName::Pencil)
                        .xsmall()
                        .text_color(self.ink.panel_muted),
                )
                .on_click(move |_, window, cx| {
                    irori_ui::journal::open_left_off_editor(id.clone(), &title, window, cx)
                })
                .into_any_element();
        };
        let clear_id = self.id.clone();
        let ink = self.ink;
        let theme = cx.theme();
        v_flex()
            .w_full()
            .gap_1()
            .p_3()
            .rounded(theme.radius_lg)
            .bg(ink.panel)
            .border_1()
            .border_color(theme.border)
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
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .font_semibold()
                            .text_color(ink.panel_muted)
                            .child(t("game.left_off.title")),
                    )
                    .child(edit(None))
                    .child(
                        Button::new("left-off-clear")
                            .ghost()
                            .small()
                            .icon(IconName::X)
                            .tooltip(t("game.left_off.clear"))
                            .accessibility_label(t("game.left_off.clear"))
                            .on_click(move |_, window, cx| {
                                irori_ui::journal::set_left_off(
                                    clear_id.clone(),
                                    String::new(),
                                    window,
                                    cx,
                                )
                            }),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .text_sm()
                    .text_color(ink.text)
                    .line_clamp(4)
                    .child(note),
            )
            .into_any_element()
    }

    /// Main-column callout banner shown only when a "Where I left off" note exists.
    pub(super) fn render_left_off_callout(
        &self,
        game: &Arc<GameInfo>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let lib = models(cx).library.read(cx);
        let note = lib.user.left_off.get(&self.id.key())?.text.clone();
        let (eid, cid, title) = (self.id.clone(), self.id.clone(), game.title.clone());
        let th = cx.theme();
        let tint_bg = th
            .primary
            .opacity(if th.mode.is_dark() { 0.13 } else { 0.09 });
        let (el, cl) = (t("game.left_off.edit"), t("game.left_off.clear"));
        let edit = Button::new("left-off-callout-edit")
            .ghost()
            .xsmall()
            .rounded_full()
            .icon(IconName::Pencil)
            .tooltip(el.clone())
            .accessibility_label(el)
            .on_click(move |_, w, cx| {
                irori_ui::journal::open_left_off_editor(eid.clone(), &title, w, cx);
            });
        let clear = Button::new("left-off-callout-clear")
            .ghost()
            .xsmall()
            .rounded_full()
            .icon(IconName::X)
            .tooltip(cl.clone())
            .accessibility_label(cl)
            .on_click(move |_, w, cx| {
                irori_ui::journal::set_left_off(cid.clone(), String::new(), w, cx);
            });
        let body = v_flex()
            .flex_1()
            .min_w_0()
            .gap_1()
            .child(super::caption(t("game.left_off.title"), th.primary))
            .child(
                div()
                    .w_full()
                    .text_sm()
                    .text_color(self.ink.text)
                    .child(note),
            );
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
                .border_color(th.primary.opacity(0.42))
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_start()
                        .gap_2p5()
                        .child(
                            div().pt(px(2.)).flex_shrink_0().child(
                                Icon::new(IconName::Bookmark).small().text_color(th.primary),
                            ),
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
