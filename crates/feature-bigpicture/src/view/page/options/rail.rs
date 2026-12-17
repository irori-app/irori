//! Left navigation rail and sticky performance banners for `PageView::Options`.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, px, rems,
};
use irori_core::GameInfo;
use irori_ui::components::{GameCover, StoreLogo};
use irori_ui::i18n::{t, t_args};

use super::super::preview::{raw_install_size, trunc};
use crate::gamepad::GamepadInput;
use crate::model::GameState;
use crate::text::store_name;
use crate::view::glyphs::{active_kind, glyph};
use crate::view::perf_studio::rows::vsync_label;
use crate::view::perf_studio::steam_sync::SteamSyncStatus;
use crate::view::perf_studio::{
    FrameGenMethod, OptiFsr4Mode, active_frame_gen_method, active_opti_fsr4, perf_conflicts,
};
use crate::view::{BigPictureView, Colors, OptionsFocus, OptionsTab};

/// Interactive row inside `PageView::Options`.
use super::conflict_message;
use crate::view::perf_studio::actions::PerfSnapshot;

pub(super) type OptionsBanners = (
    Option<AnyElement>,
    Option<AnyElement>,
    Option<AnyElement>,
    Option<AnyElement>,
    Option<AnyElement>,
);

impl BigPictureView {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_options_rail(
        &self,
        game: &Arc<GameInfo>,
        c: Colors,
        active_tab: OptionsTab,
        focus: OptionsFocus,
        active_overlay: bool,
        snap: &PerfSnapshot,
        ludusavi_missing: bool,
        override_count: usize,
        _is_dark: bool,
        rail_bg: gpui_kit::Hsla,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let render_rail_item =
            |tab: OptionsTab, badge: Option<AnyElement>, cx: &mut Context<Self>| {
                let active = active_tab == tab;
                let rail_focused = !active_overlay && focus == OptionsFocus::Rail && active;
                h_flex()
                    .id(SharedString::from(format!("bp-opt-tab-{tab:?}")))
                    .role(Role::Tab)
                    .aria_selected(active)
                    .relative()
                    .w_full()
                    .h(rems(2.75))
                    .px_3p5()
                    .gap_2p5()
                    .items_center()
                    .rounded(rems(0.7))
                    .cursor_pointer()
                    .map(|d| {
                        if active {
                            d.bg(c.primary)
                                .text_color(c.primary_foreground)
                                .font_bold()
                                .shadow_lg()
                                .when(rail_focused, |d| {
                                    d.border_2().border_color(gpui_kit::white().opacity(0.65))
                                })
                        } else {
                            d.text_color(c.foreground.opacity(0.82))
                                .font_medium()
                                .hover(|s| s.bg(c.foreground.opacity(0.08)))
                        }
                    })
                    .when(active, |d| {
                        d.child(
                            div()
                                .absolute()
                                .left(px(-9.0))
                                .top(rems(0.55))
                                .bottom(rems(0.55))
                                .w(px(3.5))
                                .rounded_full()
                                .bg(c.primary),
                        )
                    })
                    .child(Icon::new(tab.icon()).small().text_color(if active {
                        c.primary_foreground
                    } else {
                        c.muted_foreground
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .child(tab.label()),
                    )
                    .when_some(badge, |d, b| d.child(b))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.set_options_tab(tab, cx);
                        if let Some(p) = this.page.as_mut() {
                            p.opt_focus = OptionsFocus::Content;
                        }
                        this.focus.focus(window, cx);
                    }))
                    .into_any_element()
            };

        let saves_badge = ludusavi_missing.then(|| {
            div()
                .size(px(8.0))
                .rounded_full()
                .bg(c.danger)
                .into_any_element()
        });
        let rail_pill = |text: SharedString, active: bool| {
            div()
                .px_2()
                .py_0p5()
                .rounded_full()
                .bg(if active {
                    c.primary_foreground.opacity(0.18)
                } else {
                    c.foreground.opacity(0.12)
                })
                .text_xs()
                .font_bold()
                .text_color(if active {
                    c.primary_foreground
                } else {
                    c.foreground.opacity(0.82)
                })
                .child(text)
                .into_any_element()
        };
        let perf_badge = if let Some(fps) = snap.hud_profile.fps_limit {
            Some(rail_pill(
                format!("{fps}").into(),
                active_tab == OptionsTab::Performance,
            ))
        } else if snap.hud_enabled {
            Some(rail_pill(
                SharedString::new_static("HUD"),
                active_tab == OptionsTab::Performance,
            ))
        } else if snap.game_mode {
            Some(rail_pill(
                SharedString::new_static("GM"),
                active_tab == OptionsTab::Performance,
            ))
        } else {
            None
        };
        let fg_method = active_frame_gen_method(&snap.lsfg, &snap.afmf);
        let opti_active = self.perf_studio.as_ref().is_some_and(|s| {
            s.optiscaler_installed == Some(true) && s.optiscaler_enabled == Some(true)
        });
        let fsr4_mode = active_opti_fsr4(
            snap.fsr4_upgrade,
            snap.fsr4_rdna3_upgrade,
            snap.optiscaler.force_fsr4_i8,
            snap.optiscaler.fsr4_gpu_mode,
        );
        let optifg_active = opti_active
            && (snap.optiscaler.force_mlfg_rdna3
                || !matches!(
                    snap.optiscaler
                        .fg_output
                        .trim()
                        .to_ascii_lowercase()
                        .as_str(),
                    "" | "auto" | "nofg"
                ));
        let display_badge = if snap.gamescope.is_enabled() {
            Some(rail_pill(
                SharedString::new_static("GS"),
                active_tab == OptionsTab::DisplayScaling,
            ))
        } else if opti_active {
            Some(rail_pill(
                SharedString::new_static("Opti"),
                active_tab == OptionsTab::DisplayScaling,
            ))
        } else if fsr4_mode != OptiFsr4Mode::Off {
            Some(rail_pill(
                SharedString::new_static("FSR4"),
                active_tab == OptionsTab::DisplayScaling,
            ))
        } else {
            None
        };
        let framegen_badge = if fg_method != FrameGenMethod::Off {
            Some(rail_pill(
                SharedString::new_static("FG"),
                active_tab == OptionsTab::FrameGen,
            ))
        } else if optifg_active {
            Some(rail_pill(
                SharedString::new_static("OptiFG"),
                active_tab == OptionsTab::FrameGen,
            ))
        } else {
            None
        };
        let postfx_badge = snap.vkbasalt.enabled.then(|| {
            rail_pill(
                SharedString::new_static("FX"),
                active_tab == OptionsTab::PostFx,
            )
        });

        let group_cap = |key: &str| {
            div()
                .px_2()
                .pt_2()
                .pb_0p5()
                .text_xs()
                .font_bold()
                .text_color(c.primary.opacity(0.88))
                .child(SharedString::from(t(key).to_uppercase()))
        };

        let size_pill = raw_install_size(game).map(|sz| {
            div()
                .px_2()
                .py_0p5()
                .rounded_full()
                .bg(c.foreground.opacity(0.08))
                .border_1()
                .border_color(c.foreground.opacity(0.12))
                .text_xs()
                .font_semibold()
                .text_color(c.muted_foreground)
                .child(sz)
        });

        let rail_game_card = h_flex()
            .w_full()
            .min_w_0()
            .p_2p5()
            .gap_3()
            .items_center()
            .rounded(rems(0.8))
            .bg(c.foreground.opacity(0.05))
            .border_1()
            .border_color(c.foreground.opacity(0.10))
            .child(
                div()
                    .flex_shrink_0()
                    .rounded(rems(0.55))
                    .overflow_hidden()
                    .border_2()
                    .border_color(c.primary.opacity(0.75))
                    .child(
                        GameCover::new(game.clone())
                            .width(rems(3.1))
                            .radius(px(6.0)),
                    ),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(
                        trunc(game.title.clone())
                            .text_sm()
                            .font_bold()
                            .text_color(c.foreground),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1()
                            .text_xs()
                            .text_color(c.muted_foreground)
                            .when_some(StoreLogo::of_runner(game.runner()), |d, logo| {
                                d.child(logo.icon().xsmall().text_color(c.muted_foreground))
                            })
                            .child(trunc(format!(
                                "{} · {}",
                                store_name(game.runner()),
                                t("bigpicture.options.game_options_sub")
                            ))),
                    )
                    .when_some(size_pill, |v, pill| v.child(h_flex().child(pill))),
            );

        let override_summary = if override_count == 0 {
            t("bigpicture.options.profile_default")
        } else {
            t_args(
                "bigpicture.options.profile_overrides",
                &[("count", &override_count.to_string())],
            )
        };

        let left_rail = v_flex()
            .w(rems(19.5))
            .flex_shrink_0()
            .h_full()
            .min_h_0()
            .p_3p5()
            .gap_2()
            .rounded(rems(1.1))
            .bg(rail_bg)
            .border_1()
            .border_color(c.foreground.opacity(0.11))
            .child(rail_game_card)
            .child(
                v_flex()
                    .id("bp-opt-rail-scroll")
                    .flex_1()
                    .min_h_0()
                    .gap_1()
                    .overflow_y_scroll()
                    .child(group_cap("bigpicture.options.group.game"))
                    .child(render_rail_item(OptionsTab::Manage, None, cx))
                    .child(render_rail_item(OptionsTab::Compatibility, None, cx))
                    .child(render_rail_item(OptionsTab::Saves, saves_badge, cx))
                    .child(group_cap("bigpicture.page.performance"))
                    .child(render_rail_item(OptionsTab::Performance, perf_badge, cx))
                    .child(render_rail_item(
                        OptionsTab::DisplayScaling,
                        display_badge,
                        cx,
                    ))
                    .child(render_rail_item(OptionsTab::FrameGen, framegen_badge, cx))
                    .child(render_rail_item(OptionsTab::PostFx, postfx_badge, cx)),
            )
            .child(
                v_flex()
                    .pt_2p5()
                    .gap_1()
                    .border_t_1()
                    .border_color(c.foreground.opacity(0.08))
                    .items_center()
                    .child(
                        div()
                            .text_xs()
                            .text_color(c.muted_foreground)
                            .truncate()
                            .child(override_summary),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(c.muted_foreground.opacity(0.75))
                            .child(t("bigpicture.options.rail_legend")),
                    ),
            );

        // Right content pane rows.
        left_rail.into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_options_banners(
        &self,
        game: &Arc<GameInfo>,
        state: GameState,
        active_tab: OptionsTab,
        snap: &PerfSnapshot,
        c: Colors,
        row_bg: gpui_kit::Hsla,
        cx: &mut Context<Self>,
    ) -> OptionsBanners {
        let kind = active_kind(cx);
        let fg_method = active_frame_gen_method(&snap.lsfg, &snap.afmf);
        let opti_active = self.perf_studio.as_ref().is_some_and(|s| {
            s.optiscaler_installed == Some(true) && s.optiscaler_enabled != Some(false)
        });
        let fsr4_mode = active_opti_fsr4(
            snap.fsr4_upgrade,
            snap.fsr4_rdna3_upgrade,
            snap.optiscaler.force_fsr4_i8,
            snap.optiscaler.fsr4_gpu_mode,
        );
        let optifg_active = opti_active
            && (!snap.optiscaler.fg_output.eq_ignore_ascii_case("auto")
                && !snap.optiscaler.fg_output.eq_ignore_ascii_case("nofg")
                || snap.optiscaler.force_mlfg_rdna3);
        let restart_banner: Option<AnyElement> = (state.playing && self.enhancer_restart_needed)
            .then(|| {
                h_flex()
                    .id("bp-opt-restart-banner")
                    .w_full()
                    .flex_shrink_0()
                    .px_3p5()
                    .py_2p5()
                    .gap_3()
                    .items_center()
                    .rounded(rems(0.8))
                    .bg(c.primary.opacity(0.16))
                    .border_1()
                    .border_color(c.primary.opacity(0.45))
                    .cursor_pointer()
                    .hover(|s| s.bg(c.primary.opacity(0.22)))
                    .child(
                        Icon::new(IconName::RotateCw)
                            .small()
                            .flex_shrink_0()
                            .text_color(c.primary),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_sm()
                                    .font_bold()
                                    .text_color(c.foreground)
                                    .child(t("bigpicture.quick.save_and_restart")),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(c.muted_foreground)
                                    .child(t("bigpicture.perf.next_launch_note")),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .px_3()
                            .py_1()
                            .gap_1p5()
                            .items_center()
                            .rounded_full()
                            .bg(c.primary)
                            .text_color(c.primary_foreground)
                            .text_xs()
                            .font_bold()
                            .child(glyph(GamepadInput::Search, kind, c, cx))
                            .child(t("bigpicture.quick.save_and_restart")),
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.perf_studio_restart_game(cx);
                        this.focus.focus(window, cx);
                    }))
                    .into_any_element()
            });

        let steam_banner: Option<AnyElement> = self.perf_studio.as_ref().and_then(|st| {
            let SteamSyncStatus::OutOfSync {
                can_close_steam, ..
            } = st.steam_sync
            else {
                return None;
            };
            let click_game = game.clone();
            let desc = if !can_close_steam {
                t("bigpicture.perf.steam_deck_note")
            } else {
                t("bigpicture.perf.steam_apply_desc")
            };
            let btn_label = if !can_close_steam {
                t("bigpicture.perf.steam_copy_btn")
            } else {
                t("bigpicture.perf.steam_apply_btn")
            };
            Some(
                h_flex()
                    .id("bp-opt-steam-banner")
                    .w_full()
                    .flex_shrink_0()
                    .px_3p5()
                    .py_2p5()
                    .gap_3()
                    .items_center()
                    .rounded(rems(0.8))
                    .bg(c.primary.opacity(0.14))
                    .border_1()
                    .border_color(c.primary.opacity(0.45))
                    .cursor_pointer()
                    .hover(|s| s.bg(c.primary.opacity(0.20)))
                    .child(
                        Icon::new(IconName::RefreshCw)
                            .small()
                            .flex_shrink_0()
                            .text_color(c.primary),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_sm()
                                    .font_bold()
                                    .text_color(c.foreground)
                                    .child(t("bigpicture.perf.steam_out_of_sync")),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(c.muted_foreground)
                                    .line_clamp(2)
                                    .child(if state.playing {
                                        t("bigpicture.perf.steam_running_banner_desc")
                                    } else {
                                        desc
                                    }),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .px_3()
                            .py_1()
                            .gap_1p5()
                            .items_center()
                            .rounded_full()
                            .bg(c.primary)
                            .text_color(c.primary_foreground)
                            .text_xs()
                            .font_bold()
                            .child(glyph(GamepadInput::Search, kind, c, cx))
                            .child(btn_label),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.options_trigger_primary_banner(&click_game, cx);
                        this.focus.focus(window, cx);
                    }))
                    .into_any_element(),
            )
        });

        let active_stack_bar: Option<AnyElement> = active_tab
            .is_perf()
            .then(|| {
                let mut chips: Vec<SharedString> = Vec::new();
                if let Some(fps) = snap.hud_profile.fps_limit {
                    chips.push(SharedString::from(format!("{fps} FPS")));
                }
                if snap.hud_profile.vsync != irori_core::HudVsync::Default {
                    chips.push(SharedString::from(format!(
                        "VSync: {}",
                        vsync_label(snap.hud_profile.vsync)
                    )));
                }
                if snap.hud_enabled {
                    chips.push(SharedString::new_static("HUD"));
                }
                if snap.game_mode {
                    chips.push(SharedString::new_static("GameMode"));
                }
                if snap.amd_anti_lag {
                    chips.push(SharedString::new_static("Anti-Lag"));
                }
                if snap.gamescope.is_enabled() {
                    chips.push(SharedString::new_static("Gamescope"));
                }
                if opti_active {
                    chips.push(SharedString::new_static("OptiScaler"));
                }
                if fsr4_mode != OptiFsr4Mode::Off {
                    chips.push(SharedString::new_static("FSR 4"));
                }
                if fg_method != FrameGenMethod::Off {
                    chips.push(crate::view::perf_studio::frame_gen_method_label(fg_method));
                }
                if optifg_active {
                    chips.push(SharedString::new_static("OptiFG"));
                }
                if snap.vkbasalt.enabled {
                    chips.push(SharedString::new_static("vkBasalt"));
                }
                if chips.is_empty() {
                    return None;
                }
                Some(
                    h_flex()
                        .w_full()
                        .flex_shrink_0()
                        .flex_wrap()
                        .px_3()
                        .py_1p5()
                        .gap_1p5()
                        .items_center()
                        .rounded(rems(0.75))
                        .bg(row_bg)
                        .border_1()
                        .border_color(c.foreground.opacity(0.09))
                        .child(
                            Icon::new(IconName::Layers)
                                .xsmall()
                                .flex_shrink_0()
                                .text_color(c.primary),
                        )
                        .children(chips.into_iter().map(|chip| {
                            div()
                                .px_2()
                                .py_0p5()
                                .rounded_full()
                                .bg(c.primary.opacity(0.14))
                                .border_1()
                                .border_color(c.primary.opacity(0.32))
                                .text_xs()
                                .font_semibold()
                                .text_color(c.foreground)
                                .child(chip)
                        }))
                        .into_any_element(),
                )
            })
            .flatten();

        let conflicts_banner: Option<AnyElement> = active_tab
            .is_perf()
            .then_some(self.perf_studio.as_ref())
            .flatten()
            .and_then(|st| {
                let conflicts = perf_conflicts(snap, st);
                if conflicts.is_empty() {
                    return None;
                }
                Some(
                    v_flex()
                        .w_full()
                        .flex_shrink_0()
                        .gap_1p5()
                        .children(conflicts.into_iter().map(|conflict| {
                            h_flex()
                                .w_full()
                                .px_3()
                                .py_2()
                                .gap_2()
                                .items_center()
                                .rounded(rems(0.75))
                                .bg(c.danger.opacity(0.12))
                                .border_1()
                                .border_color(c.danger.opacity(0.38))
                                .child(
                                    Icon::new(IconName::TriangleAlert)
                                        .small()
                                        .flex_shrink_0()
                                        .text_color(c.danger),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_xs()
                                        .font_semibold()
                                        .text_color(c.foreground)
                                        .child(conflict_message(conflict)),
                                )
                        }))
                        .into_any_element(),
                )
            });

        let perf_status_banner: Option<AnyElement> = active_tab
            .perf_tab()
            .and(self.perf_studio.as_ref())
            .and_then(|st| {
                if let Some(label) = st.busy_label.clone() {
                    Some(
                        h_flex()
                            .w_full()
                            .flex_shrink_0()
                            .px_3p5()
                            .py_2()
                            .gap_2p5()
                            .items_center()
                            .rounded(rems(0.75))
                            .bg(c.primary.opacity(0.14))
                            .border_1()
                            .border_color(c.primary.opacity(0.38))
                            .child(Spinner::new())
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(c.foreground)
                                    .child(label),
                            )
                            .into_any_element(),
                    )
                } else if let Some((msg, is_err)) = st.status_msg.clone() {
                    let accent = if is_err { c.danger } else { c.green };
                    Some(
                        h_flex()
                            .w_full()
                            .flex_shrink_0()
                            .px_3p5()
                            .py_2()
                            .gap_2p5()
                            .items_center()
                            .rounded(rems(0.75))
                            .bg(accent.opacity(0.14))
                            .border_1()
                            .border_color(accent.opacity(0.38))
                            .child(
                                Icon::new(if is_err {
                                    IconName::TriangleAlert
                                } else {
                                    IconName::Check
                                })
                                .small()
                                .flex_shrink_0()
                                .text_color(accent),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(c.foreground)
                                    .child(msg),
                            )
                            .into_any_element(),
                    )
                } else {
                    None
                }
            });

        (
            restart_banner,
            steam_banner,
            active_stack_bar,
            conflicts_banner,
            perf_status_banner,
        )
    }
}
