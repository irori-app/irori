//! Header bar and reset confirmation dialog for `GameSettingsView`.

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, IntoElement, ParentElement as _, SharedString, Styled as _, Window, div, rems,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::{Route, backend};

use super::GameSettingsView;
use crate::widgets::CAPSULE_RADIUS;

impl GameSettingsView {
    pub(super) fn confirm_reset_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let title = self.title(cx);
        let form = self.form.downgrade();
        let width = window.rem_size() * 28.;
        window.open_dialog(cx, move |dialog, _, cx| {
            let (danger, muted_fg) = {
                let th = cx.theme();
                (th.danger, th.muted_foreground)
            };
            let form = form.clone();
            let title_el = h_flex()
                .items_center()
                .gap_2p5()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .flex_shrink_0()
                        .size(rems(1.9))
                        .rounded_full()
                        .bg(danger.opacity(0.14))
                        .border_1()
                        .border_color(danger.opacity(0.35))
                        .child(Icon::new(IconName::RotateCcw).small().text_color(danger)),
                )
                .child(t_args(
                    "settings.game.reset_all.title",
                    &[("title", &title)],
                ));
            dialog.title(title_el).w(width).child(
                v_flex()
                    .w_full()
                    .gap_3()
                    .child(
                        div()
                            .text_sm()
                            .text_color(muted_fg)
                            .child(t("settings.game.reset_all.description")),
                    )
                    .child(
                        DialogFooter::new()
                            .child(
                                Button::new("game-reset-all-cancel")
                                    .ghost()
                                    .rounded(CAPSULE_RADIUS)
                                    .label(t("settings.common.cancel"))
                                    .on_click(|_, window, cx| window.close_dialog(cx)),
                            )
                            .child(
                                Button::new("game-reset-all-confirm")
                                    .danger()
                                    .rounded(CAPSULE_RADIUS)
                                    .icon(IconName::RotateCcw)
                                    .label(t("settings.game.reset_all.confirm"))
                                    .on_click(move |_, window, cx| {
                                        window.close_dialog(cx);
                                        form.update(cx, |f, cx| f.reset_all(window, cx)).ok();
                                    }),
                            ),
                    )
                    .into_any_element(),
            )
        });
    }

    pub(super) fn title(&self, cx: &Context<Self>) -> SharedString {
        backend(cx)
            .game(&self.id)
            .map(|g| SharedString::from(g.title.clone()))
            .unwrap_or_else(|| SharedString::from(self.id.app_name.to_string()))
    }

    pub(super) fn render_header(
        &self,
        overridden: usize,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let title = self.title(cx);
        let id = self.id.clone();
        let on_close = self.on_close.clone();
        let hairline = irori_ui::surface::hairline_color(cx);
        let steam_controls = self.render_header_steam_controls(cx);

        div()
            .flex_shrink_0()
            .w_full()
            .border_b_1()
            .border_color(hairline)
            .px_5()
            .py_2()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_2()
                            .child(
                                Button::new("game-settings-back")
                                    .ghost()
                                    .small()
                                    .rounded(CAPSULE_RADIUS)
                                    .flex_shrink_0()
                                    .icon(IconName::ArrowLeft)
                                    .accessibility_label(t("settings.game.back"))
                                    .tooltip(t("settings.game.back"))
                                    .on_click(move |_, window, cx| match &on_close {
                                        Some(close) => close(window, cx),
                                        None => irori_ui::navigate(Route::Game(id.clone()), cx),
                                    }),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_base()
                                    .font_semibold()
                                    .child(title),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_1p5()
                            .children(steam_controls)
                            .when(self.on_close.is_none(), |row| {
                                row.child(
                                    Button::new("game-settings-defaults")
                                        .ghost()
                                        .small()
                                        .rounded(CAPSULE_RADIUS)
                                        .label(t("settings.game.open_defaults"))
                                        .on_click(|_, _, cx| {
                                            irori_ui::navigate(
                                                Route::Settings("game-defaults".into()),
                                                cx,
                                            )
                                        }),
                                )
                            })
                            .child(
                                Button::new("game-settings-reset-all")
                                    .outline()
                                    .small()
                                    .rounded(CAPSULE_RADIUS)
                                    .icon(IconName::RotateCcw)
                                    .label(t("settings.game.reset_all.action"))
                                    .disabled(overridden == 0)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.confirm_reset_all(window, cx)
                                    })),
                            ),
                    ),
            )
    }
}
