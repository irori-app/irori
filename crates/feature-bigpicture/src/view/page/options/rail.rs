//! Left navigation rail and sticky performance banners for `PageView::Options`.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_core::GameInfo;
use irori_ui::i18n::{t, t_args};

use super::super::preview::{raw_install_size, trunc};
use crate::model::GameState;
use crate::view::glyphs::{active_kind, glyph};
use crate::view::row_helpers::{bp_dot, bp_h_box, bp_trunc, bp_v_box};
use crate::view::tab_rail::{bp_section_cap, bp_status_banner};
use crate::view::{BigPictureView, Colors, OptionsFocus, OptionsTab};
use irori_ui::gamepad::GamepadInput;
use irori_ui_bigpicture::hooks::PagePerfSnapshot;
use irori_ui_bigpicture::options_ui::{
    conflict_message,
    panels::{clickable_action_banner, perf_flags, profile_summary, rail_identity},
};
use irori_ui_bigpicture::types::{
    FrameGenMethod, OptiFsr4Mode, PerfSnapshot, SteamSyncStatus, fps_cap_label,
    frame_gen_method_label,
};

pub(super) struct OptionsRailArgs<'a> {
    pub(super) game: &'a Arc<GameInfo>,
    pub(super) c: Colors,
    pub(super) active_tab: OptionsTab,
    pub(super) focus: OptionsFocus,
    pub(super) active_overlay: bool,
    pub(super) page_snap: Option<&'a PagePerfSnapshot>,
    pub(super) snap: &'a PerfSnapshot,
    pub(super) ludusavi_missing: bool,
    pub(super) compact: bool,
    pub(super) rail_bg: Hsla,
}

/// The marker stays on the current category when focus moves into the content.
/// Only the element accepting the next command gets a focus outline.
fn rail_tab(
    tab: OptionsTab,
    args: &OptionsRailArgs<'_>,
    badge: Option<AnyElement>,
    cx: &mut Context<BigPictureView>,
) -> AnyElement {
    let c = args.c;
    let selected = tab == args.active_tab;
    let focused = selected && !args.active_overlay && args.focus == OptionsFocus::Rail;
    let icon = if tab == OptionsTab::DisplayScaling {
        IconName::Monitor
    } else {
        tab.icon()
    };
    let group = match tab {
        OptionsTab::Manage => Some(t("bigpicture.options.group.game")),
        OptionsTab::Performance => Some(t("bigpicture.page.performance")),
        _ => None,
    };
    let button = h_flex()
        .id(SharedString::from(format!("bp-opt-tab-{tab:?}")))
        .role(Role::Tab)
        .aria_selected(selected)
        .relative()
        .w_full()
        .flex_shrink_0()
        .h(rems(if args.compact { 2.55 } else { 3.0 }))
        .px_3p5()
        .gap_3p5()
        .rounded(rems(0.65))
        .border_2()
        .border_color(if focused {
            c.primary
        } else {
            gpui_kit::transparent_black()
        })
        .text_color(c.foreground.opacity(0.86))
        .font_medium()
        .cursor_pointer()
        .when(!selected, |d| d.hover(|s| s.bg(c.foreground.opacity(0.07))))
        .when(selected, |d| {
            d.bg(c.primary.opacity(if focused { 0.19 } else { 0.11 }))
                .font_bold()
                .text_color(c.primary)
                .child(
                    div()
                        .absolute()
                        .left(rems(-0.1))
                        .top(rems(0.35))
                        .bottom(rems(0.35))
                        .w(rems(0.1875))
                        .rounded_full()
                        .bg(c.primary),
                )
        })
        .child(
            Icon::new(icon)
                .size(rems(1.25))
                .flex_shrink_0()
                .text_color(if selected {
                    c.primary
                } else {
                    c.muted_foreground
                }),
        )
        .child(trunc(tab.label()).flex_1().text_size(rems(1.0625)))
        .when_some(badge, |d, b| d.child(b))
        .on_click(cx.listener(move |this, _, window, cx| {
            this.set_options_tab(tab, cx);
            if let Some(page) = this.page.as_mut() {
                page.opt_focus = OptionsFocus::Content;
            }
            this.focus.focus(window, cx);
        }));
    // One direct child per tab, including the group captions, for scroll_to_item.
    v_flex()
        .w_full()
        .flex_shrink_0()
        .when_some(group, |d, label| {
            d.child(
                bp_section_cap(label, c.primary)
                    .px_4()
                    .text_size(rems(0.8125))
                    .pt(rems(if args.compact {
                        0.4
                    } else if tab.is_perf() {
                        1.1
                    } else {
                        0.85
                    }))
                    .pb(rems(if args.compact { 0.4 } else { 0.85 })),
            )
        })
        .child(button)
        .into_any_element()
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
            (irori_settings_schema::controller_prefs::GAME_PROFILE_OFF, _, false, false) => {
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
            page_snap,
            snap,
            ludusavi_missing,
            compact,
            rail_bg,
            ..
        } = args;
        let flags = perf_flags(page_snap, snap, false);
        let tabs = self.visible_options_tabs(&game.id(), cx);
        let badge = |text: SharedString| {
            trunc(text)
                .flex_shrink_0()
                .max_w(rems(5.0))
                .text_sm()
                .font_bold()
                .text_color(c.muted_foreground)
                .into_any_element()
        };
        let items = tabs.into_iter().map(|tab| {
            let status = match tab {
                OptionsTab::Saves if ludusavi_missing => {
                    Some(bp_dot(0.5, c.danger).into_any_element())
                }
                OptionsTab::Controller => self.controller_rail_label(game, cx).map(badge),
                OptionsTab::Performance => snap
                    .hud_profile
                    .fps_limit
                    .map(|fps| fps_cap_label(Some(fps)))
                    .or_else(|| snap.hud_enabled.then(|| SharedString::new_static("HUD")))
                    .or_else(|| snap.game_mode.then(|| SharedString::new_static("GM")))
                    .map(badge),
                OptionsTab::DisplayScaling => snap
                    .gamescope
                    .is_enabled()
                    .then(|| SharedString::new_static("GS"))
                    .or_else(|| flags.opti_active.then(|| SharedString::new_static("Opti")))
                    .or_else(|| {
                        (flags.fsr4_mode != OptiFsr4Mode::Off)
                            .then(|| SharedString::new_static("FSR4"))
                    })
                    .map(badge),
                OptionsTab::FrameGen
                    if flags.optifg_active && flags.fg_method != FrameGenMethod::Off =>
                {
                    Some(
                        Icon::new(IconName::TriangleAlert)
                            .small()
                            .text_color(c.yellow)
                            .into_any_element(),
                    )
                }
                OptionsTab::FrameGen if flags.optifg_active => Some(badge("OptiFG".into())),
                OptionsTab::FrameGen if flags.fg_method != FrameGenMethod::Off => {
                    Some(badge(frame_gen_method_label(flags.fg_method)))
                }
                OptionsTab::PostFx if snap.vkbasalt.enabled => Some(badge("FX".into())),
                _ => None,
            };
            rail_tab(tab, &args, status, cx)
        });
        let tab_list = v_flex()
            .id("bp-opt-rail-scroll")
            .role(Role::TabList)
            .aria_description(t("bigpicture.options.rail_legend"))
            .flex_1()
            .min_h_0()
            .gap(rems(0.375))
            .overflow_y_scroll()
            .when_some(self.page.as_ref(), |d, p| {
                d.track_scroll(&p.opt_rail_scroll)
            })
            .children(items);

        bp_v_box(1.45, rail_bg, c.foreground.opacity(0.14))
            .w(rems(20.3))
            .flex_shrink_0()
            .h_full()
            .min_h_0()
            .px_4()
            .py(rems(if compact { 0.65 } else { 1.15 }))
            .child(rail_identity(game, raw_install_size(game), c, compact))
            .child(tab_list)
            .when(!compact, |d| {
                let count = irori_ui::backend(cx)
                    .settings
                    .cached_overrides(&game.id())
                    .map_or(0, |o| o.0.len());
                let info = if count == 0 {
                    t("bigpicture.options.profile_default")
                } else {
                    t_args(
                        "bigpicture.options.profile_overrides",
                        &[("count", &count.to_string())],
                    )
                };
                d.child(
                    h_flex()
                        .id("bp-opt-profile-info")
                        .aria_description(info.clone())
                        .tooltip(move |window, cx| {
                            irori_ui::tooltip::plain(info.clone(), window, cx)
                        })
                        .flex_shrink_0()
                        .mt_2()
                        .pt_4()
                        .px_2p5()
                        .gap_2p5()
                        .border_t_1()
                        .border_color(c.foreground.opacity(0.12))
                        .text_color(c.muted_foreground)
                        .child(
                            Icon::new(IconName::UserRound)
                                .size(rems(1.25))
                                .flex_shrink_0(),
                        )
                        .child(
                            trunc(t_args(
                                "bigpicture.options.profile_name",
                                &[("title", &game.title)],
                            ))
                            .text_size(rems(0.9375)),
                        ),
                )
            })
            .into_any_element()
    }

    fn steam_banner(
        &self,
        game: &Arc<GameInfo>,
        state: GameState,
        page_snap: Option<&PagePerfSnapshot>,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let kind = active_kind(cx);
        page_snap.and_then(|st| {
            let SteamSyncStatus::OutOfSync {
                can_close_steam, ..
            } = st.steam_sync
            else {
                return None;
            };
            let click_game = game.clone();
            let desc = if !can_close_steam {
                t("bigpicture.perf.steam_deck_note")
            } else if state.playing {
                t("bigpicture.perf.steam_running_banner_desc")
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
                    if this
                        .page
                        .as_ref()
                        .is_some_and(|page| page.id == click_game.id())
                    {
                        this.options_steam_banner(cx);
                    }
                    this.focus.focus(window, cx);
                })),
            ))
        })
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
        let restart_banner = (state.playing
            && self.enhancer_restart_needed
            && !page_snap.is_some_and(|s| s.steam_sync.is_out_of_sync()))
        .then(|| {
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

        let steam_banner = self.steam_banner(game, state, page_snap, c, cx);
        let double_fg = flags.fg_method != FrameGenMethod::Off && flags.optifg_active;
        let summary = if steam_banner.is_some()
            || restart_banner.is_some()
            || double_fg
            || page_snap.is_some_and(|s| !s.conflicts.is_empty())
        {
            None
        } else {
            profile_summary(game, active_tab, snap, &flags, c, row_bg)
        };
        let conflicts_banner = active_tab
            .is_perf()
            .then_some(page_snap)
            .flatten()
            .and_then(|st| {
                (double_fg || !st.conflicts.is_empty()).then(|| {
                    v_flex()
                        .w_full()
                        .flex_shrink_0()
                        .gap_1p5()
                        .when(double_fg, |d| {
                            d.child(bp_status_banner(
                                IconName::TriangleAlert,
                                c.yellow,
                                t_args(
                                    "bigpicture.perf.conflict.duplicate_fg",
                                    &[("engine", frame_gen_method_label(flags.fg_method).as_ref())],
                                ),
                                Some(t("bigpicture.perf.tab.framegen")),
                                c,
                            ))
                        })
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

        let perf_status_banner = page_snap.and_then(|st| {
            if let SteamSyncStatus::Unavailable(ref error) = st.steam_sync {
                return Some(
                    bp_status_banner(
                        IconName::TriangleAlert,
                        c.yellow,
                        t("bigpicture.perf.steam_unavailable"),
                        Some(error.clone()),
                        c,
                    )
                    .into_any_element(),
                );
            }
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
            steam_banner,
            conflicts_banner,
            perf_status_banner,
            restart_banner,
            summary,
        ]
        .into_iter()
        .flatten()
        .collect()
    }
}
