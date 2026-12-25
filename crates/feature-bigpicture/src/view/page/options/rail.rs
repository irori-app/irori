//! Left navigation rail and sticky performance banners for `PageView::Options`.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, px, rems,
};
use irori_core::GameInfo;
use irori_services_emulation::EmulationServiceExt as _;
use irori_ui::components::RowClickFn;
use irori_ui::i18n::{t, t_args};

use super::super::preview::{rail_game_card, raw_install_size};
use super::conflict_message;
use crate::model::GameState;
use crate::view::glyphs::{active_kind, glyph};
use crate::view::row_helpers::{bp_chip, bp_dot, bp_h_box, bp_muted_xs, bp_trunc, bp_v_box};
use crate::view::tab_rail::{bp_bordered_pill, bp_section_cap, bp_status_banner};
use crate::view::{BigPictureView, Colors, OptionsFocus, OptionsTab};
use irori_ui::gamepad::GamepadInput;
use irori_ui_bigpicture::hooks::PagePerfSnapshot;
use irori_ui_bigpicture::types::{
    FrameGenMethod, OptiFsr4Mode, PerfSnapshot, SteamSyncStatus, active_frame_gen_method,
    active_opti_fsr4, frame_gen_method_label, vsync_label,
};

struct PerfSummaryFlags {
    fg_method: FrameGenMethod,
    opti_active: bool,
    fsr4_mode: OptiFsr4Mode,
    optifg_active: bool,
}

fn perf_flags(
    page_snap: Option<&PagePerfSnapshot>,
    snap: &PerfSnapshot,
    allow_unknown_enabled: bool,
) -> PerfSummaryFlags {
    let opti_active = page_snap.is_some_and(|s| {
        s.optiscaler_installed == Some(true)
            && if allow_unknown_enabled {
                s.optiscaler_enabled != Some(false)
            } else {
                s.optiscaler_enabled == Some(true)
            }
    });
    let opti_anr_fg = page_snap.is_some_and(|s| s.optiscaler_anr_fg);
    let fg_out = snap.optiscaler.fg_output.trim();
    let optifg_active = opti_active
        && (opti_anr_fg
            || snap.optiscaler.force_mlfg_rdna3
            || (!fg_out.is_empty()
                && !fg_out.eq_ignore_ascii_case("auto")
                && !fg_out.eq_ignore_ascii_case("nofg")));
    PerfSummaryFlags {
        fg_method: active_frame_gen_method(&snap.lsfg, &snap.afmf),
        opti_active,
        fsr4_mode: active_opti_fsr4(
            snap.fsr4_upgrade,
            snap.fsr4_rdna3_upgrade,
            snap.optiscaler.force_fsr4_i8,
            snap.optiscaler.fsr4_gpu_mode,
        ),
        optifg_active,
    }
}

fn clickable_action_banner(
    id: &'static str,
    icon: IconName,
    copy: (SharedString, SharedString, SharedString),
    glyph_el: AnyElement,
    c: Colors,
    on_click: RowClickFn,
) -> AnyElement {
    let (title, desc, btn_label) = copy;
    bp_status_banner(icon, c.primary, title, Some(desc), c)
        .id(id)
        .cursor_pointer()
        .hover(|s| s.bg(c.primary.opacity(0.22)))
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
                .child(glyph_el)
                .child(btn_label),
        )
        .on_click(move |ev, window, cx| on_click(ev, window, cx))
        .into_any_element()
}

pub(super) struct OptionsRailArgs<'a> {
    pub(super) game: &'a Arc<GameInfo>,
    pub(super) c: Colors,
    pub(super) active_tab: OptionsTab,
    pub(super) focus: OptionsFocus,
    pub(super) active_overlay: bool,
    pub(super) page_snap: Option<&'a PagePerfSnapshot>,
    pub(super) snap: &'a PerfSnapshot,
    pub(super) ludusavi_missing: bool,
    pub(super) override_count: usize,
    pub(super) rail_bg: Hsla,
}

fn rail_install_size_pill(game: &GameInfo, c: Colors) -> Option<AnyElement> {
    raw_install_size(game).map(|sz| {
        h_flex()
            .pt_0p5()
            .child(
                bp_bordered_pill(sz.into(), c.foreground, 0.08, 0.12)
                    .px_2()
                    .font_semibold()
                    .text_color(c.muted_foreground),
            )
            .into_any_element()
    })
}

impl BigPictureView {
    fn controller_rail_label(&self, game: &GameInfo, cx: &gpui_kit::App) -> Option<SharedString> {
        let gs = self.effective_game_settings(&game.id(), cx);
        let raw = gs.controller_profile.trim();
        let has_sdl = !raw.is_empty();
        let has_scc = gs
            .sc_controller_profile
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty());
        let has_vpad = gs.virtual_xbox_pad == Some(true);
        match (raw, has_sdl, has_scc, has_vpad) {
            (irori_core::controller_prefs::GAME_PROFILE_OFF, _, false, false) => {
                Some(t("bigpicture.toggle.off"))
            }
            (_, true, true, _) => Some(SharedString::new_static("SDL+SCC")),
            (_, true, false, true) => Some(SharedString::new_static("SDL+360")),
            (_, true, false, false) => Some(SharedString::new_static("SDL")),
            (_, false, true, _) => Some(SharedString::new_static("SCC")),
            (_, false, false, true) => Some(SharedString::new_static("360")),
            _ => None,
        }
    }

    pub(super) fn render_options_rail(
        &self,
        args: OptionsRailArgs<'_>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let OptionsRailArgs {
            game,
            c,
            active_tab,
            focus,
            active_overlay,
            page_snap,
            snap,
            ludusavi_missing,
            override_count,
            rail_bg,
        } = args;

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

        let rail_pill = |text: SharedString, tab: OptionsTab| {
            let active = active_tab == tab;
            let (bg, fg) = if active {
                (c.primary_foreground.opacity(0.18), c.primary_foreground)
            } else {
                (c.foreground.opacity(0.12), c.foreground.opacity(0.82))
            };
            bp_chip(text, bg, fg).font_bold().into_any_element()
        };

        let flags = perf_flags(page_snap, snap, false);
        let saves_badge = ludusavi_missing.then(|| bp_dot(0.5, c.danger).into_any_element());
        let controller_badge = self
            .controller_rail_label(game, cx)
            .map(|lbl| rail_pill(lbl, OptionsTab::Controller));
        let perf_badge = snap
            .hud_profile
            .fps_limit
            .map(|fps| format!("{fps}").into())
            .or_else(|| snap.hud_enabled.then(|| SharedString::new_static("HUD")))
            .or_else(|| snap.game_mode.then(|| SharedString::new_static("GM")))
            .map(|lbl| rail_pill(lbl, OptionsTab::Performance));
        let display_badge = snap
            .gamescope
            .is_enabled()
            .then(|| SharedString::new_static("GS"))
            .or_else(|| flags.opti_active.then(|| SharedString::new_static("Opti")))
            .or_else(|| {
                (flags.fsr4_mode != OptiFsr4Mode::Off).then(|| SharedString::new_static("FSR4"))
            })
            .map(|lbl| rail_pill(lbl, OptionsTab::DisplayScaling));
        let framegen_badge = (flags.fg_method != FrameGenMethod::Off)
            .then(|| SharedString::new_static("FG"))
            .or_else(|| {
                flags
                    .optifg_active
                    .then(|| SharedString::new_static("OptiFG"))
            })
            .map(|lbl| rail_pill(lbl, OptionsTab::FrameGen));
        let postfx_badge = snap
            .vkbasalt
            .enabled
            .then(|| rail_pill(SharedString::new_static("FX"), OptionsTab::PostFx));

        let group_cap = |key: &str| {
            bp_section_cap(t(key), c.primary.opacity(0.88))
                .px_2()
                .pt_2()
                .pb_0p5()
        };
        let size_el = rail_install_size_pill(game, c);
        let override_summary = if override_count == 0 {
            t("bigpicture.options.profile_default")
        } else {
            t_args(
                "bigpicture.options.profile_overrides",
                &[("count", &override_count.to_string())],
            )
        };

        bp_v_box(1.1, rail_bg, c.foreground.opacity(0.11))
            .w(rems(19.5))
            .flex_shrink_0()
            .h_full()
            .min_h_0()
            .p_3p5()
            .gap_2()
            .child(rail_game_card(
                game,
                "bigpicture.options.game_options_sub",
                3.1,
                size_el,
                c,
            ))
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
                    .child(render_rail_item(
                        OptionsTab::Controller,
                        controller_badge,
                        cx,
                    ))
                    .when(irori_ui::backend(cx).supports_emu_cheats(&game.id()), |d| {
                        d.child(render_rail_item(OptionsTab::Cheats, None, cx))
                    })
                    .when(
                        irori_ui::backend(cx).supports_emu_textures(&game.id()),
                        |d| d.child(render_rail_item(OptionsTab::Textures, None, cx)),
                    )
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
            .child(Self::render_options_rail_footer(override_summary, c))
            .into_any_element()
    }

    fn render_options_rail_footer(override_summary: SharedString, c: Colors) -> AnyElement {
        v_flex()
            .pt_2p5()
            .gap_1()
            .border_t_1()
            .border_color(c.foreground.opacity(0.08))
            .items_center()
            .child(bp_muted_xs(override_summary, c).truncate())
            .child(
                bp_muted_xs(t("bigpicture.options.rail_legend"), c)
                    .text_color(c.muted_foreground.opacity(0.75)),
            )
            .into_any_element()
    }

    pub(super) fn render_options_banners(
        &self,
        game: &Arc<GameInfo>,
        state: GameState,
        active_tab: OptionsTab,
        (page_snap, snap): (Option<&PagePerfSnapshot>, &PerfSnapshot),
        (c, row_bg): (Colors, Hsla),
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let kind = active_kind(cx);
        let flags = perf_flags(page_snap, snap, true);
        let restart_banner = (state.playing && self.enhancer_restart_needed).then(|| {
            clickable_action_banner(
                "bp-opt-restart-banner",
                IconName::RotateCw,
                (
                    t("bigpicture.quick.save_and_restart"),
                    t("bigpicture.perf.next_launch_note"),
                    t("bigpicture.quick.save_and_restart"),
                ),
                glyph(GamepadInput::Search, kind, c, cx),
                c,
                Box::new(cx.listener(|this, _, window, cx| {
                    this.with_bridge(Some(window), cx, |this, _, cx| {
                        if let Some(t) = this.tuning.as_ref() {
                            t.restart_game_for_perf(cx);
                        }
                    });
                    this.focus.focus(window, cx);
                })),
            )
        });

        let steam_banner = page_snap.and_then(|st| {
            let SteamSyncStatus::OutOfSync {
                can_close_steam, ..
            } = st.steam_sync
            else {
                return None;
            };
            let click_game = game.clone();
            let desc = if state.playing {
                t("bigpicture.perf.steam_running_banner_desc")
            } else if !can_close_steam {
                t("bigpicture.perf.steam_deck_note")
            } else {
                t("bigpicture.perf.steam_apply_desc")
            };
            let btn_label = t(if !can_close_steam {
                "bigpicture.perf.steam_copy_btn"
            } else {
                "bigpicture.perf.steam_apply_btn"
            });
            Some(clickable_action_banner(
                "bp-opt-steam-banner",
                IconName::RefreshCw,
                (t("bigpicture.perf.steam_out_of_sync"), desc, btn_label),
                glyph(GamepadInput::Search, kind, c, cx),
                c,
                Box::new(cx.listener(move |this, _, window, cx| {
                    this.options_trigger_primary_banner(&click_game, cx);
                    this.focus.focus(window, cx);
                })),
            ))
        });

        let active_stack_bar = active_tab
            .is_perf()
            .then(|| {
                let mut chips: Vec<SharedString> = Vec::new();
                if let Some(fps) = snap.hud_profile.fps_limit {
                    chips.push(format!("{fps} FPS").into());
                }
                if snap.hud_profile.vsync != irori_core::HudVsync::Default {
                    chips.push(format!("VSync: {}", vsync_label(snap.hud_profile.vsync)).into());
                }
                for (on, label) in [
                    (snap.hud_enabled, "HUD"),
                    (snap.game_mode, "GameMode"),
                    (snap.amd_anti_lag, "Anti-Lag"),
                    (snap.gamescope.is_enabled(), "Gamescope"),
                    (flags.opti_active, "OptiScaler"),
                    (flags.fsr4_mode != OptiFsr4Mode::Off, "FSR 4"),
                ] {
                    if on {
                        chips.push(SharedString::new_static(label));
                    }
                }
                if flags.fg_method != FrameGenMethod::Off {
                    chips.push(frame_gen_method_label(flags.fg_method));
                }
                if flags.optifg_active {
                    chips.push(SharedString::new_static("OptiFG"));
                }
                if snap.vkbasalt.enabled {
                    chips.push(SharedString::new_static("vkBasalt"));
                }
                (!chips.is_empty()).then(|| {
                    bp_h_box(0.75, row_bg, c.foreground.opacity(0.09))
                        .flex_shrink_0()
                        .flex_wrap()
                        .px_3()
                        .py_1p5()
                        .gap_1p5()
                        .child(
                            Icon::new(IconName::Layers)
                                .xsmall()
                                .flex_shrink_0()
                                .text_color(c.primary),
                        )
                        .children(chips.into_iter().map(|chip| {
                            bp_bordered_pill(chip, c.primary, 0.14, 0.32).text_color(c.foreground)
                        }))
                        .into_any_element()
                })
            })
            .flatten();

        let conflicts_banner = active_tab
            .is_perf()
            .then_some(page_snap)
            .flatten()
            .and_then(|st| {
                (!st.conflicts.is_empty()).then(|| {
                    v_flex()
                        .w_full()
                        .flex_shrink_0()
                        .gap_1p5()
                        .children(st.conflicts.iter().copied().map(|conflict| {
                            bp_status_banner(
                                IconName::TriangleAlert,
                                c.danger,
                                conflict_message(conflict),
                                None,
                                c,
                            )
                        }))
                        .into_any_element()
                })
            });

        let perf_status_banner = active_tab.perf_tab().and(page_snap).and_then(|st| {
            if let Some(label) = st.busy_label.clone() {
                Some(
                    bp_h_box(0.75, c.primary.opacity(0.14), c.primary.opacity(0.38))
                        .flex_shrink_0()
                        .px_3p5()
                        .py_2()
                        .gap_2p5()
                        .child(Spinner::new())
                        .child(bp_trunc(label, c.foreground).text_sm().font_semibold())
                        .into_any_element(),
                )
            } else {
                st.status_msg.clone().map(|(msg, is_err)| {
                    let (icon, accent) = if is_err {
                        (IconName::TriangleAlert, c.danger)
                    } else {
                        (IconName::Check, c.green)
                    };
                    bp_status_banner(icon, accent, msg, None, c).into_any_element()
                })
            }
        });

        [
            active_stack_bar,
            restart_banner,
            steam_banner,
            conflicts_banner,
            perf_status_banner,
        ]
        .into_iter()
        .flatten()
        .collect()
    }
}
