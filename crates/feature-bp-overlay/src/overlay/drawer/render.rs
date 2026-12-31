//! Rendering for the transparent LayerShell in-game overlay drawer (~30 rem).

use gpui_kit::assets::IconName;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
    transparent_black,
};
use irori_settings_schema::settings::OverlaySide;
use irori_ui::i18n::t;

use super::rows::RowAccessory;
use super::state::{DrawerItem, DrawerPane, DrawerRow, DrawerTab};
use super::{OverlayDrawerView, metrics};
use irori_ui_bigpicture::Colors;
use irori_ui_bigpicture::glyphs::active_kind;
use irori_ui_bigpicture::row_helpers::{
    bp_chip, bp_h_box, bp_muted_xs, bp_selectable_style, bp_tint, bp_toggle_pill,
};
use irori_ui_bigpicture::tab_rail::{bp_modal_surface, bp_progress_bar};

impl OverlayDrawerView {
    pub(super) fn render_drawer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // The component root restores theme zoom every frame. Override it on
        // this window only, using the same logical height as the surface.
        let visible = irori_ui::style::visible_size(window);
        let fallback = || metrics::drawer_rem(visible.height, metrics::base_rem(cx));
        #[cfg(target_os = "linux")]
        let rem = super::tracking::current(window.window_handle(), cx)
            .map_or_else(fallback, |open| open.meta.metrics.rem());
        #[cfg(not(target_os = "linux"))]
        let rem = fallback();
        window.set_rem_size(rem);

        let c = Colors::base(cx).console_panel(cx);
        let pane = self.stack.current();
        self.reconcile_monitor(cx);
        let short = visible.height < rem * 55.;
        let compact = visible.height < rem * 36.
            || (short && matches!(pane, DrawerPane::HudFps | DrawerPane::FrameGen));
        let items = self.current_items(cx);
        self.stack.clamp_focus(items.len());
        let focused_ix = self.stack.focused_row();
        let layout = (visible, rem);
        if !items.is_empty() && self.last_layout.replace(layout) != Some(layout) && focused_ix > 0 {
            // ScrollHandle only knows the new viewport after this layout pass.
            cx.on_next_frame(window, move |this, _, cx| {
                if this.stack.current() == pane {
                    this.scroll.scroll_to_item(this.stack.focused_row());
                    cx.notify();
                }
            });
        }
        let kind = active_kind(cx);

        let header = self.render_header(pane, c, cx);
        let identity = (pane.is_root() || pane == DrawerPane::QuickTrial)
            .then(|| self.dashboard(short || !pane.is_root(), c, cx));
        let tab_rail = pane.is_root().then(|| self.render_tab_rail(kind, c, cx));
        let hud_warning = self.render_hud_warning(pane, c);
        let preview = self.hero(pane, short, c, window, cx);
        let tip = (!short)
            .then(|| self.focused_tip(items.get(focused_ix).map(|i| &i.row), c, cx))
            .flatten();
        let body = self.render_pane_body(pane, &items, focused_ix, c, cx);
        let status = self.render_status_banner(c);
        let footer = self.render_footer(pane, kind, c, cx);

        let mut panel = div()
            .id("irori-ingame-overlay-drawer")
            .track_focus(&self.focus)
            .debug_selector(|| "overlay-panel".into())
            .size_full()
            .when(
                matches!(pane, DrawerPane::AudioOutputs | DrawerPane::Microphone),
                |d| {
                    let height = 10.5
                        + items.len().max(1) as f32 * 3.25
                        + if pane == DrawerPane::Microphone {
                            2.5
                        } else {
                            0.
                        };
                    d.max_h(rems(height + if status.is_some() { 3.5 } else { 0. }))
                },
            )
            .flex()
            .flex_col()
            .bg(bp_modal_surface(c, 0.94, 0.96, cx))
            .border_color(c.foreground.opacity(0.14))
            .border_1()
            .overflow_hidden()
            .p(rems(if compact { 0.5 } else { 1.0625 }))
            .gap(rems(if compact {
                0.375
            } else if pane == DrawerPane::Root(DrawerTab::Menu) {
                0.6
            } else {
                0.8125
            }))
            .child(header)
            .children(tab_rail)
            .children(identity)
            .when(pane == DrawerPane::Root(DrawerTab::Controllers), |d| {
                d.children(self.controller_info(c, cx))
            })
            .when(pane == DrawerPane::Favorites, |d| {
                let blocked = items
                    .get(focused_ix)
                    .is_some_and(|item| self.pin_blocked(&item.row));
                let accent = if blocked { c.primary } else { c.foreground };
                d.child(
                    bp_h_box(
                        0.75,
                        accent.opacity(0.08),
                        accent.opacity(if blocked { 0.52 } else { 0.1 }),
                    )
                    .p_3()
                    .child(
                        div()
                            .min_w_0()
                            .text_sm()
                            .text_color(c.foreground)
                            .child(t(if blocked {
                                "bigpicture.overlay.drawer.favorites_full"
                            } else {
                                "bigpicture.overlay.drawer.favorites_hint"
                            })),
                    ),
                )
            })
            .when_some(self.mode_confirm.as_ref(), |d, confirm| {
                d.child(
                    bp_h_box(0.75, c.primary.opacity(0.12), c.primary.opacity(0.32))
                        .p_3()
                        .gap_2()
                        .text_color(c.foreground)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(confirm.display_label.clone()),
                        )
                        .child(div().font_bold().child(confirm.applied.plain())),
                )
            })
            .when(matches!(pane, DrawerPane::EndSession(_)), |d| {
                d.child(
                    div()
                        .truncate()
                        .text_size(rems(1.1875))
                        .font_bold()
                        .text_color(c.foreground)
                        .child(self.game_title.clone()),
                )
                .child(
                    bp_h_box(0.6, c.danger.opacity(0.12), c.danger.opacity(0.5))
                        .p_3()
                        .text_sm()
                        .text_color(c.foreground)
                        .child(t("bigpicture.quick.unsaved")),
                )
            })
            .children(self.session_note(pane, hud_warning.is_some() || preview.is_some(), c, cx))
            .when(
                matches!(
                    pane,
                    DrawerPane::FrameGen | DrawerPane::Root(DrawerTab::Performance)
                ),
                |d| {
                    d.when_some(self.readiness().warning(), |d, warning| {
                        d.child(warning_banner(warning, c, "overlay-framegen-warning"))
                    })
                },
            )
            .children(hud_warning)
            .children(preview)
            .child(body)
            .children(tip)
            .children(status)
            .child(footer);

        if self.physical_keyboard && pane.is_keyboard() {
            panel = panel.capture_key_down(cx.listener(
                |this, event: &gpui_kit::KeyDownEvent, _, cx| {
                    this.handle_physical_key_down(event, cx);
                },
            ));
        }

        #[cfg(windows)]
        if !pane.is_keyboard() || !self.physical_keyboard {
            panel = panel.capture_key_down(cx.listener(
                |this, event: &gpui_kit::KeyDownEvent, _, cx| {
                    if this.navigate_by_key(&event.keystroke, cx) {
                        cx.stop_propagation();
                    }
                },
            ));
        }

        let slide = if self.side == OverlaySide::Left {
            -8.0
        } else {
            8.0
        };
        div()
            .image_cache(self.image_cache.clone())
            .size_full()
            .bg(transparent_black())
            .font_family(cx.theme().font_family.clone())
            .text_color(c.foreground)
            .child(irori_ui::motion::slide_in("overlay-open", panel, slide))
            .into_any_element()
    }

    fn render_status_banner(&self, c: Colors) -> Option<AnyElement> {
        self.status_banner.as_ref().map(|(msg, is_err)| {
            let tint = if *is_err { c.danger } else { c.primary };
            bp_h_box(0.55, tint.opacity(0.16), tint.opacity(0.45))
                .debug_selector(|| "overlay-status".into())
                .px_3()
                .py_1p5()
                .child(
                    div()
                        .text_xs()
                        .min_w_0()
                        .line_clamp(2)
                        .font_medium()
                        .text_color(c.foreground)
                        .child(msg.clone()),
                )
                .into_any_element()
        })
    }

    fn session_note(
        &self,
        pane: DrawerPane,
        has_warning: bool,
        c: Colors,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let unavailable = || {
            if cfg!(windows) {
                format!("RTSS · {}", t("bigpicture.overlay.output_unavailable")).into()
            } else {
                t("bigpicture.quick.no_session_hud")
            }
        };
        let note = match pane {
            DrawerPane::QuickTrial if !self.trial_allowed() => unavailable(),
            DrawerPane::Root(DrawerTab::Performance) if self.live.hud.is_none() => {
                if self.live.busy {
                    t("bigpicture.overlay.drawer.loading")
                } else {
                    unavailable()
                }
            }
            DrawerPane::HudFps if self.live.hud.is_some() && !has_warning => {
                if self.live.hud.is_some_and(|state| state.visible) {
                    format!(
                        "{} · {}",
                        t("bigpicture.perf.active_now"),
                        irori_ui_bigpicture::types::hud_preset_label(
                            self.perf_snapshot(cx).hud_profile.preset
                        )
                    )
                    .into()
                } else {
                    t("bigpicture.perf.live_reload_note")
                }
            }
            _ => return None,
        };
        Some(
            div()
                .text_sm()
                .text_color(c.muted_foreground)
                .child(note)
                .into_any_element(),
        )
    }

    fn render_hud_warning(&self, pane: DrawerPane, c: Colors) -> Option<AnyElement> {
        if !matches!(
            pane,
            DrawerPane::Root(DrawerTab::Performance) | DrawerPane::HudFps
        ) {
            return None;
        }
        if self.hud_needs_steam_launch_options() {
            Some(warning_banner(
                t("bigpicture.overlay.drawer.steam_hud_needs_launch_options"),
                c,
                "overlay-hud-warning",
            ))
        } else if self.hud_pending() {
            Some(warning_banner(
                t("bigpicture.overlay.drawer.session_hud_needs_restart"),
                c,
                "overlay-hud-warning",
            ))
        } else {
            None
        }
    }

    fn render_pane_body(
        &self,
        pane: DrawerPane,
        items: &[DrawerItem],
        focused_ix: usize,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let DrawerPane::Keyboard(purpose) = pane {
            return div()
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .child(self.render_keyboard_pane(purpose, c, cx))
                .into_any_element();
        }
        // Keep one direct child per `DrawerItem` on the scroll container so
        // `self.scroll.scroll_to_item(self.stack.focused_row())` maps 1:1.
        let row_els = items.iter().enumerate().map(|(ix, item)| {
            let row_el = self.render_row(ix, &item.row, ix == focused_ix, c, cx);
            let row_el = if ix == focused_ix
                && pane == DrawerPane::Root(DrawerTab::Performance)
                && matches!(item.row, DrawerRow::SessionFps | DrawerRow::GsFpsLimit)
            {
                v_flex()
                    .flex_shrink_0()
                    .rounded(rems(0.82))
                    .border_2()
                    .border_color(c.primary)
                    .bg(bp_tint(c.primary, c, 0.18, 0.14))
                    .child(row_el)
                    .child(self.render_cap_choices(&item.row, c, cx))
                    .into_any_element()
            } else if matches!(item.row, DrawerRow::SaveAndRestart(_)) {
                v_flex()
                    .flex_shrink_0()
                    .gap_1()
                    .child(row_el)
                    .child(
                        div()
                            .px_2()
                            .text_sm()
                            .text_color(c.muted_foreground)
                            .child(self.restart_reasons()),
                    )
                    .into_any_element()
            } else {
                row_el
            };
            match item.section {
                Some(section) => v_flex()
                    .flex_shrink_0()
                    .gap_1p5()
                    .when(ix > 0, |d| d.pt_2())
                    .child(
                        div()
                            .px_2()
                            .text_size(rems(0.8125))
                            .font_bold()
                            .text_color(c.primary)
                            .truncate()
                            .child(section.label().to_uppercase()),
                    )
                    .child(row_el)
                    .into_any_element(),
                None => row_el,
            }
        });
        let extra = match pane {
            DrawerPane::Microphone | DrawerPane::AudioOutputs if items.is_empty() => {
                Some(bp_muted_xs(t("bigpicture.overlay.output_unavailable"), c).into_any_element())
            }
            DrawerPane::Achievements => Some(self.render_achievements_body(c)),
            DrawerPane::Notes => Some(self.render_notes_list(c)),
            DrawerPane::Captures => Some(self.render_captures_list(c)),
            _ => None,
        };
        let list = v_flex()
            .id("overlay-drawer-scroll")
            .w_full()
            .pr_1p5()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .gap_1p5()
            .when(pane == DrawerPane::Root(DrawerTab::Menu), |d| d.gap_1())
            .children(row_els)
            .children(extra.map(|el| div().pt_1().child(el)));
        v_flex()
            .relative()
            .flex_1()
            .min_h_0()
            .child(list)
            .vertical_scrollbar(&self.scroll)
            .into_any_element()
    }

    fn render_cap_choices(&self, row: &DrawerRow, c: Colors, cx: &mut Context<Self>) -> AnyElement {
        use irori_ui_dialogs::perf::perf_domain::fps_cap_options;
        let mango = matches!(row, DrawerRow::SessionFps);
        let current = if mango {
            self.live.hud.and_then(|h| h.fps_limit)
        } else {
            Some(self.gamescope_live.fps_limit).filter(|&fps| fps != 0)
        };
        let caps = fps_cap_options(current);
        let ix = caps.iter().position(|&cap| cap == current).unwrap_or(0);
        // Reserve a permanent slot for uncapped while following custom values.
        let start = ix
            .saturating_sub(3)
            .min(caps.len().saturating_sub(7))
            .max(1);
        let profile =
            super::perf_pane::fps_limit_label(self.perf_snapshot(cx).hud_profile.fps_limit);
        v_flex()
            .gap_1p5()
            .px_3()
            .pb_2p5()
            .child(
                h_flex().gap_1().children(
                    caps.into_iter()
                        .enumerate()
                        .filter(|(i, _)| *i == 0 || *i >= start)
                        .take(8)
                        .map(|(i, cap)| {
                            let (fg, bg) = if i == ix {
                                (c.primary_foreground, c.primary)
                            } else {
                                (c.foreground, c.foreground.opacity(0.08))
                            };
                            let target = row.clone();
                            h_flex()
                                .id(("drawer-cap", i))
                                .flex_1()
                                .justify_center()
                                .rounded(rems(0.38))
                                .h(rems(2.25))
                                .cursor_pointer()
                                .bg(bg)
                                .text_color(fg)
                                .text_sm()
                                .font_bold()
                                .child(cap.map_or_else(|| "∞".to_owned(), |v| v.to_string()))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if i != ix {
                                        this.step_perf_row(&target, i as isize - ix as isize, cx);
                                    }
                                }))
                        }),
                ),
            )
            .child(bp_muted_xs(
                format!("{} · {profile}", t("bigpicture.quick.profile")).into(),
                c,
            ))
            .into_any_element()
    }

    fn render_row(
        &self,
        row_ix: usize,
        row: &DrawerRow,
        focused: bool,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if *row == DrawerRow::Plan(super::profiles::Action::Choose) {
            return self.profile_picker(row_ix, focused, c, cx);
        }
        if row == &DrawerRow::QuickBar {
            return self.quick_strip(row_ix, focused, c, cx);
        }
        if self.stack.current() == DrawerPane::Root(DrawerTab::Audio)
            && matches!(
                row,
                DrawerRow::SystemVolume | DrawerRow::GameVolume | DrawerRow::MediaVolume
            )
            && let Some(level) = self.audio_level(row_ix, row, focused, c, cx)
        {
            return level;
        }
        if let Some(visual) = self.visual_row(row_ix, row, focused, c, cx) {
            return visual;
        }
        let spec = self.row_spec(row, cx);
        let row_click = row.clone();
        let expanded = focused
            && self.stack.current() == DrawerPane::Root(DrawerTab::Performance)
            && matches!(row, DrawerRow::SessionFps | DrawerRow::GsFpsLimit);
        let accessory = render_accessory(
            spec.accessory,
            row,
            row_ix,
            cx,
            focused,
            self.stack.current() == DrawerPane::Root(DrawerTab::Menu),
            c,
        );
        let native = row == &DrawerRow::Panel(super::panel::Control::Open);
        let icon_color = if native && !focused {
            c.green
        } else if spec.danger {
            c.danger
        } else if focused || spec.accent {
            c.primary
        } else {
            c.muted_foreground
        };
        let size = match self.stack.current() {
            DrawerPane::Root(DrawerTab::Menu) if *row != DrawerRow::Resume => 2.58,
            DrawerPane::Root(DrawerTab::Performance)
                if matches!(
                    row,
                    DrawerRow::OpenHudFps | DrawerRow::OpenFrameGen | DrawerRow::OpenTrial
                ) =>
            {
                3.65
            }
            DrawerPane::Root(DrawerTab::Controllers | DrawerTab::System | DrawerTab::Audio) => 3.58,
            DrawerPane::NativePanel | DrawerPane::QuickTrial => 3.5,
            _ => 2.875,
        };
        let base = h_flex()
            .id(spec.id)
            .role(Role::MenuItem)
            .aria_selected(focused)
            .w_full()
            .h(rems(size))
            .flex_shrink_0()
            .px_3()
            .gap_2p5()
            .items_center()
            .rounded(rems(0.82))
            .when(focused, |d| d.border_2())
            .when(!focused, |d| d.border_1())
            .cursor_pointer()
            .text_size(rems(1.0625));

        bp_selectable_style(base, focused, spec.danger, c)
            .when(native && !focused, |d| {
                d.bg(c.green.opacity(0.085))
                    .border_color(c.green.opacity(0.28))
            })
            .when(expanded, |d| d.border_0().bg(c.background.opacity(0.)))
            .when(spec.accent && !focused, |d| {
                d.bg(c.primary.opacity(0.14))
                    .border_color(c.primary.opacity(0.45))
            })
            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                if this.stack.focused_row() != row_ix {
                    this.stack.set_focused_row(row_ix);
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.stack.set_focused_row(row_ix);
                this.activate_row(row_click.clone(), cx);
            }))
            .child(Icon::new(spec.icon).size(rems(1.25)).text_color(icon_color))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .when(*row == DrawerRow::GamescopeIntegration, |d| {
                        d.line_clamp(2).text_size(rems(0.92))
                    })
                    .when(*row != DrawerRow::GamescopeIntegration, |d| d.truncate())
                    .font_semibold()
                    .child(spec.label),
            )
            .children(accessory)
            .into_any_element()
    }
}

fn warning_banner(msg: SharedString, c: Colors, selector: &'static str) -> AnyElement {
    let ink = if selector == "overlay-framegen-warning" {
        c.yellow
    } else {
        c.danger
    };
    bp_h_box(0.6, ink.opacity(0.09), ink.opacity(0.32))
        .flex_shrink_0()
        .debug_selector(move || selector.into())
        .p_2p5()
        .gap_2()
        .items_start()
        .child(
            Icon::new(IconName::TriangleAlert)
                .size(rems(1.0))
                .text_color(ink)
                .flex_shrink_0(),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_xs()
                .font_medium()
                .text_color(c.foreground)
                .child(msg),
        )
        .into_any_element()
}

fn render_accessory(
    accessory: RowAccessory,
    row: &DrawerRow,
    row_ix: usize,
    cx: &mut Context<OverlayDrawerView>,
    focused: bool,
    compact: bool,
    c: Colors,
) -> Option<AnyElement> {
    let arrow = |icon, step, adjustable: bool| {
        let glyph = Icon::new(icon)
            .size(rems(0.95))
            .text_color(c.muted_foreground);
        if !adjustable {
            return glyph.into_any_element();
        }
        let target = row.clone();
        h_flex()
            .id((if step < 0 { "ov-prev" } else { "ov-next" }, row_ix))
            .w(rems(1.25))
            .h(rems(2.25))
            .justify_center()
            .rounded(rems(0.4))
            .hover(|s| s.bg(c.foreground.opacity(0.12)))
            .child(glyph)
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.stack.set_focused_row(row_ix);
                this.adjust_row(&target, step, cx);
            }))
            .into_any_element()
    };
    let value = |text: Option<SharedString>, adjustable: bool| {
        h_flex()
            .flex_shrink_0()
            .gap_1p5()
            .when(adjustable, |d| {
                d.child(arrow(IconName::ChevronLeft, -1, true))
            })
            .children(text.map(|val| {
                div()
                    .truncate()
                    .max_w(rems(11.0))
                    .font_semibold()
                    .text_base()
                    .text_color(if focused {
                        c.primary
                    } else {
                        c.foreground.opacity(0.86)
                    })
                    .child(val)
            }))
            .child(arrow(IconName::ChevronRight, 1, adjustable))
            .into_any_element()
    };
    match accessory {
        RowAccessory::None => None,
        RowAccessory::Choices(choice) => {
            let target = row.clone();
            Some(choice.render(
                c,
                cx.listener(move |this, delta: &isize, _, cx| {
                    this.stack.set_focused_row(row_ix);
                    this.step_perf_row(&target, *delta, cx);
                }),
            ))
        }
        RowAccessory::Chevron(text) => Some(value(text, false)),
        RowAccessory::Toggle(on) => Some(bp_toggle_pill(on, c).into_any_element()),
        RowAccessory::Stepper(val) => Some(value(Some(val), true)),
        RowAccessory::Level { percent, muted } if compact => Some(value(
            Some(if muted {
                t("bigpicture.overlay.muted")
            } else {
                format!("{percent}%").into()
            }),
            true,
        )),
        RowAccessory::Badge(val) => {
            Some(bp_chip(val, c.foreground.opacity(0.08), c.muted_foreground).into_any_element())
        }
        RowAccessory::Level { percent, muted } => {
            let adjustable = !muted || *row != DrawerRow::InputVolume;
            Some(
                h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap_1()
                    .when(adjustable, |d| {
                        d.child(arrow(IconName::ChevronLeft, -1, true))
                    })
                    .when(!muted, |d| {
                        d.child(div().w(rems(3.25)).child(bp_progress_bar(
                            percent as f32 / 100.0,
                            0.34,
                            c.primary,
                            c,
                        )))
                    })
                    .child(
                        div()
                            .min_w(rems(2.8))
                            .max_w(rems(6.5))
                            .truncate()
                            .text_sm()
                            .font_semibold()
                            .text_color(if muted {
                                c.muted_foreground
                            } else {
                                c.foreground
                            })
                            .child(if muted {
                                t("bigpicture.overlay.muted")
                            } else {
                                format!("{percent}%").into()
                            }),
                    )
                    .when(adjustable, |d| {
                        d.child(arrow(IconName::ChevronRight, 1, true))
                    })
                    .into_any_element(),
            )
        }
        RowAccessory::Check(active) => active.then(|| {
            Icon::new(IconName::Check)
                .small()
                .text_color(c.primary)
                .into_any_element()
        }),
    }
}
