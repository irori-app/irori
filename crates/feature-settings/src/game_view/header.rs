//! Header bar and reset confirmation dialog for `GameSettingsView`.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable as _, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{Context, IntoElement, ParentElement as _, SharedString, Styled as _, Window, div};
use irori_ui::i18n::{t, t_args};
use irori_ui::{Route, backend};

use super::GameSettingsView;
use crate::widgets::{CAPSULE_RADIUS, ConfirmDialogSpec, open_confirm_dialog};

impl GameSettingsView {
    pub(super) fn confirm_reset_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let title = self.title(cx);
        let form = self.form.downgrade();
        open_confirm_dialog(
            ConfirmDialogSpec {
                id_prefix: "game-reset-all",
                icon: IconName::RotateCcw,
                title: t_args("settings.game.reset_all.title", &[("title", &title)]),
                description: t("settings.game.reset_all.description"),
                confirm_label: t("settings.game.reset_all.confirm"),
                danger: true,
            },
            move |window, cx| {
                form.update(cx, |f, cx| f.reset_all(window, cx)).ok();
            },
            window,
            cx,
        );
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
