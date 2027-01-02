//! Games & Tools section of [`super::PrefixDetailView`].

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    PathPromptOptions, SharedString, Styled as _, Window, div,
};
use irori_core::cmd_spec::CancellationToken;
use irori_services_prefixes::{PrefixDetail, PrefixServiceExt as _};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::surface_box;
use irori_ui::theme::UiColors;
use irori_ui::{Route, backend, navigate};

use super::PrefixDetailView;
use crate::common::{notify_error, notify_success};
use crate::wine::ui::{PillTone, eid, muted_xs, pill, pill_btn};

impl PrefixDetailView {
    pub(super) fn pick_and_run_installer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t("manage.wine.prefixes.detail.pick_installer")),
        });
        let path = self.path.clone();
        cx.spawn_in(window, async move |this, cx| {
            let Some(installer) = rx
                .await
                .ok()
                .and_then(Result::ok)
                .flatten()
                .and_then(|mut v| v.pop())
            else {
                return;
            };
            let task = cx.update(|_, cx| {
                let b = backend(cx);
                irori_ui::run(cx, async move {
                    b.run_prefix_installer(&path, &installer, CancellationToken::new())
                        .await
                })
            });
            let Ok(task) = task else { return };
            let res = task.await;
            if let Err(e) = this.update_in(cx, |this, window, cx| {
                match res {
                    Ok(_) => {
                        notify_success(t("manage.wine.prefixes.detail.installer_done"), window, cx)
                    }
                    Err(e) => {
                        notify_error(t("manage.wine.prefixes.detail.tool_failed"), &e, window, cx)
                    }
                }
                this.reload(window, cx);
            }) {
                tracing::debug!("prefix detail closed after installer: {e:#}");
            }
        })
        .detach();
    }

    pub(super) fn pick_and_run_exe(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t("manage.wine.prefixes.detail.pick_exe")),
        });
        let path = self.path.clone();
        cx.spawn_in(window, async move |_, cx| {
            let Some(exe) = rx
                .await
                .ok()
                .and_then(Result::ok)
                .flatten()
                .and_then(|mut v| v.pop())
            else {
                return;
            };
            let task = cx.update(|_, cx| {
                let b = backend(cx);
                irori_ui::run(cx, async move {
                    b.run_prefix_executable(&path, &exe, Vec::new()).await
                })
            });
            let Ok(task) = task else { return };
            let res = task.await;
            if let Err(e) = cx.update(|window, cx| {
                if let Err(e) = res {
                    notify_error(t("manage.wine.prefixes.detail.tool_failed"), &e, window, cx);
                }
            }) {
                tracing::debug!("window closed after run_exe: {e:#}");
            }
        })
        .detach();
    }

    pub(super) fn render_games_section(
        &self,
        detail: &PrefixDetail,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let p_game = detail.path.clone();
        let w_game = detail
            .effective_wine
            .is_set()
            .then(|| detail.effective_wine.clone());
        let p_tool = detail.path.clone();
        let w_tool = w_game.clone();

        let actions = h_flex()
            .gap_1p5()
            .flex_wrap()
            .child(
                pill_btn("pfx-add-game", t("manage.wine.prefixes.detail.add_game"))
                    .primary()
                    .icon(IconName::Plus)
                    .on_click(move |_, w, cx| {
                        irori_ui::hooks::open_add_game_in_prefix(
                            p_game.clone(),
                            w_game.clone(),
                            false,
                            w,
                            cx,
                        );
                    }),
            )
            .child(
                pill_btn("pfx-add-tool", t("manage.wine.prefixes.detail.add_tool"))
                    .outline()
                    .icon(IconName::Wrench)
                    .on_click(move |_, w, cx| {
                        irori_ui::hooks::open_add_game_in_prefix(
                            p_tool.clone(),
                            w_tool.clone(),
                            true,
                            w,
                            cx,
                        );
                    }),
            )
            .when(!cfg!(windows), |row| {
                row.child(
                    pill_btn(
                        "pfx-run-installer",
                        t("manage.wine.prefixes.detail.run_installer"),
                    )
                    .outline()
                    .icon(IconName::Download)
                    .on_click(cx.listener(|this, _, w, cx| this.pick_and_run_installer(w, cx))),
                )
                .child(
                    pill_btn("pfx-run-exe", t("manage.wine.prefixes.detail.run_exe"))
                        .ghost()
                        .icon(IconName::Play)
                        .on_click(cx.listener(|this, _, w, cx| this.pick_and_run_exe(w, cx))),
                )
            });

        let mut list = v_flex().w_full().gap_1();
        if detail.games.is_empty() && detail.tools.is_empty() {
            list = list.child(
                div()
                    .py_3()
                    .text_sm()
                    .text_color(c.muted)
                    .child(t("manage.wine.prefixes.detail.no_games")),
            );
        }

        for (ix, (gid, title)) in detail.games.iter().enumerate() {
            let gid_open = gid.clone();
            let gid_play = gid.clone();
            list = list.child(
                h_flex()
                    .id(eid("pfx-detail-game", ix))
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .py_2()
                    .when(ix > 0, |r| r.border_t_1().border_color(c.hairline))
                    .child(
                        Button::new(eid("pfx-game-open", ix))
                            .ghost()
                            .small()
                            .rounded_full()
                            .icon(IconName::Gamepad2)
                            .label(SharedString::from(title.clone()))
                            .on_click(move |_, _, cx| navigate(Route::Game(gid_open.clone()), cx)),
                    )
                    .child(
                        pill_btn(
                            eid("pfx-game-play", ix),
                            t("manage.wine.prefixes.detail.play"),
                        )
                        .outline()
                        .icon(IconName::Play)
                        .on_click(move |_, w, cx| {
                            irori_ui::hooks::play_game(gid_play.clone(), w, cx);
                        }),
                    ),
            );
        }

        for (ix, tool) in detail.tools.iter().enumerate() {
            list = list.child(self.render_tool_row(ix, tool, cx));
        }

        if !detail.former.is_empty() {
            list = list.child(div().pt_2().child(muted_xs(
                t_args(
                    "manage.wine.prefixes.former",
                    &[("games", &detail.former.join(", "))],
                ),
                cx,
            )));
        }

        surface_box(cx)
            .w_full()
            .p_4()
            .child(
                v_flex()
                    .w_full()
                    .gap_3()
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .flex_wrap()
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .child(t("manage.wine.prefixes.detail.games_title")),
                            )
                            .child(actions),
                    )
                    .child(list),
            )
            .into_any_element()
    }

    fn render_tool_row(
        &self,
        ix: usize,
        tool: &irori_services_prefixes::PrefixToolSummary,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let gid_play = tool.id.clone();
        let gid_vis = tool.id.clone();
        let show = tool.show_in_library;
        h_flex()
            .id(eid("pfx-detail-tool", ix))
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .py_2()
            .border_t_1()
            .border_color(c.hairline)
            .child(
                h_flex()
                    .min_w_0()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .text_sm()
                            .font_medium()
                            .truncate()
                            .child(tool.title.clone()),
                    )
                    .child(pill(
                        t("manage.wine.prefixes.detail.tool_badge"),
                        PillTone::Neutral,
                        false,
                        cx,
                    )),
            )
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .flex_shrink_0()
                    .child(muted_xs(
                        t("manage.wine.prefixes.detail.show_in_library"),
                        cx,
                    ))
                    .child(
                        Switch::new(eid("pfx-tool-vis", ix))
                            .checked(show)
                            .on_change(cx.listener(move |this, on: &bool, w, cx| {
                                let b = backend(cx);
                                if let Err(e) = b.set_tool_library_visibility(&gid_vis, *on) {
                                    notify_error(
                                        t("manage.wine.prefixes.detail.tool_failed"),
                                        &e,
                                        w,
                                        cx,
                                    );
                                }
                                this.reload(w, cx);
                            })),
                    )
                    .child(
                        pill_btn(
                            eid("pfx-tool-play", ix),
                            t("manage.wine.prefixes.detail.play"),
                        )
                        .outline()
                        .icon(IconName::Play)
                        .on_click(move |_, w, cx| {
                            irori_ui::hooks::play_game(gid_play.clone(), w, cx);
                        }),
                    ),
            )
            .into_any_element()
    }
}
