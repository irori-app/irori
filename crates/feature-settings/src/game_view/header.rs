//! Header bar and reset confirmation dialog for `GameSettingsView`.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable as _, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString, Styled as _,
    Window, div, rems,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::{Route, backend};

use super::{GameSection, GameSettingsView};
use crate::widgets::{CAPSULE_RADIUS, ConfirmDialogSpec, open_confirm_dialog};

impl GameSettingsView {
    fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.on_close {
            Some(close) => close(window, cx),
            None => irori_ui::navigate(Route::Game(self.id.clone()), cx),
        }
    }

    pub(super) fn confirm_opti_exit(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
        leave: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> bool {
        if !matches!(
            self.section,
            GameSection::OptiScaler | GameSection::FrameGen
        ) {
            return false;
        }
        let Some(panel) = self
            .form
            .read(cx)
            .optiscaler_panel()
            .filter(|p| (p.has_unsaved_changes)(cx))
        else {
            return false;
        };
        let view = cx.weak_entity();
        open_confirm_dialog(
            ConfirmDialogSpec {
                id_prefix: "opti-leave",
                icon: IconName::RotateCcw,
                title: t("settings.optiscaler.status.unsaved"),
                description: t("settings.graphics.review_fg"),
                confirm_label: t("settings.optiscaler.discard"),
                danger: true,
            },
            move |window, cx| {
                drop(view.update(cx, |this, cx| {
                    (panel.discard_pending_changes)(window, cx);
                    leave(this, window, cx);
                }));
            },
            window,
            cx,
        );
        true
    }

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
            .map_or_else(|| self.id.app_name.to_string(), |g| g.title.clone())
            .into()
    }

    pub(super) fn render_header(
        &self,
        overridden: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let wide = self.wide_header(window);
        let controls = self.render_header_steam_controls(cx);
        let compact = controls.is_some()
            && irori_ui::style::visible_size(window).width < window.rem_size() * 88.;
        let title = if wide && self.section == GameSection::Wine {
            self.wine_tabs(cx)
                .iter()
                .find(|tab| tab.id == self.wine_tab)
                .map_or_else(
                    || self.section_label(self.section, cx),
                    |tab| t(tab.label_key),
                )
        } else if wide {
            self.section_label(self.section, cx)
        } else {
            self.title(cx)
        };

        let hairline = irori_ui::surface::hairline_color(cx);

        div()
            .flex_shrink_0()
            .w_full()
            .border_b_1()
            .border_color(hairline)
            .px_5()
            .py(rems(if wide { 1. } else { 0.5 }))
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_x_3()
                    .gap_y_2()
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w(rems(if compact { 10. } else { 16. }))
                            .max_w_full()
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
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        if !this.confirm_opti_exit(window, cx, Self::go_back) {
                                            this.go_back(window, cx);
                                        }
                                    })),
                            )
                            .child(
                                div()
                                    .debug_selector(|| "game-settings-header-title".into())
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .when_else(wide, |v| v.text_2xl(), |v| v.text_base())
                                    .font_semibold()
                                    .child(title),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_1p5()
                            .when(wide, |row| {
                                row.child(div().w(rems(13.5)).child(self.search_box(cx)))
                            })
                            .children(controls)
                            .when(self.on_close.is_none(), |row| {
                                let page = match self.section {
                                    GameSection::DisplayPerformance
                                        if self.display_perf_tab == "gamescope" =>
                                    {
                                        "game-defaults/gamescope"
                                    }
                                    GameSection::DisplayPerformance
                                    | GameSection::ShadersHdr
                                    | GameSection::Upscaling
                                    | GameSection::OptiScaler
                                    | GameSection::FrameGen => "game-defaults/performance",
                                    GameSection::Replay => "game-defaults/replay",
                                    _ => "game-defaults",
                                };
                                row.child(
                                    Button::new("game-settings-defaults")
                                        .ghost()
                                        .small()
                                        .rounded(CAPSULE_RADIUS)
                                        .label(t("settings.game.open_defaults"))
                                        .on_click(move |_, _, cx| {
                                            irori_ui::navigate(Route::Settings(page.into()), cx)
                                        }),
                                )
                            })
                            .child(
                                Button::new("game-settings-reset-all")
                                    .outline()
                                    .small()
                                    .rounded(CAPSULE_RADIUS)
                                    .icon(IconName::RotateCcw)
                                    .when_else(
                                        compact,
                                        |b| {
                                            b.tooltip(t("settings.game.reset_all.action"))
                                                .accessibility_label(t(
                                                    "settings.game.reset_all.action",
                                                ))
                                        },
                                        |b| b.label(t("settings.game.reset_all.action")),
                                    )
                                    .disabled(overridden == 0)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.confirm_reset_all(window, cx)
                                    })),
                            ),
                    ),
            )
    }
}
