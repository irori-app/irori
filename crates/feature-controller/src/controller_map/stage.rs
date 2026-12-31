//! Hero interactive controller diagram stage for `In-game remaps` and `Test`.

mod live;
mod overlays;

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    Disableable as _, Icon, Sizable as _, Size, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Hsla, Image, ImageFormat, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Styled as _, div, img, rems,
};
use irori_settings_schema::controller_prefs::ControllerPrefs;
use irori_ui::components::CapsuleBtnVariant;
use irori_ui::gamepad::bindings::{ButtonMap, CALIBRATION_ORDER};
use irori_ui::gamepad::drawing::{self, Colours, Part, Shape};
use irori_ui::gamepad::telemetry::button_bit;
use irori_ui::gamepad::{ControllerInfo, ControllerKind, LivePadSnapshot};
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;

use crate::controllers::render_connection_badge;
use irori_ui::settings_widgets::CAPSULE_RADIUS;

use super::calibrate::{self, RumbleSide};
use super::universal::bindings;
use super::wizard::{calibration_button_name, calibration_cap_label};
use super::{
    ButtonMapPanel, PanelMode, abs_rect, btn_ic, btn_xs, col, dot, game_and_test_lit_parts,
    is_round_button, layout_family_name, panel_card, render_glyph_dropdown, render_keycap, row,
    row_between, stage_viewport_rems, studio_halo_backdrop, studio_svg_colours, txt_xs,
    txt_xs_bold, wizard, wrap_row,
};
use irori_settings_schema::controller_prefs::universal::Layout;

pub(super) struct OverlaySpec<'a> {
    pub(super) shape: Shape,
    pub(super) size: (f32, f32),
    pub(super) lit: &'a [Part],
    pub(super) active: &'a [Part],
    pub(super) remapped_mask: u32,
    pub(super) live: &'a LivePadSnapshot,
    pub(super) rumble: Option<RumbleSide>,
}

fn readout_line(text: SharedString, color: Hsla, bold: bool) -> AnyElement {
    txt_xs(text, color)
        .flex_1()
        .min_w_0()
        .when(bold, |d| d.font_medium())
        .debug_selector(|| "controller-stage-readout-text".into())
        .into_any_element()
}

pub(super) struct HeroStageCtx<'a> {
    pub(super) prefs: &'a ControllerPrefs,
    pub(super) pad: &'a ControllerInfo,
    pub(super) selected_pad: Option<ControllerInfo>,
    pub(super) shown: ControllerKind,
    pub(super) live: &'a LivePadSnapshot,
}

impl ButtonMapPanel {
    pub(super) fn base_svg_image(
        &mut self,
        shape: Shape,
        colours: &Colours,
        cx: &mut gpui_kit::App,
    ) -> Arc<Image> {
        self.front_image(shape, colours, false, cx)
    }

    fn front_image(
        &mut self,
        shape: Shape,
        colours: &Colours,
        movable_sticks: bool,
        cx: &mut gpui_kit::App,
    ) -> Arc<Image> {
        let key = (shape, colours.clone(), movable_sticks);
        if let Some(existing) = self.base_svgs.get(&key) {
            return Arc::clone(existing);
        }
        let svg = if movable_sticks {
            drawing::live_base_svg(shape, colours)
        } else {
            drawing::svg_base(shape, colours)
        };
        let image = Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes()));
        if self.base_svgs.len() >= 12 {
            let h = self.window_handle;
            let evicted: Vec<_> = self.base_svgs.drain().map(|(_, old)| old).collect();
            cx.defer(move |cx| {
                for old in evicted {
                    irori_ui::art::drop_image_asset_in(old, h, cx);
                }
            });
        }
        self.base_svgs.insert(key, Arc::clone(&image));
        image
    }

    /// Live input inside the Studio compatibility page uses the same shell
    /// and sample as the tester without adding navigation targets.
    pub(in crate::controller_map) fn studio_test_diagram(
        &mut self,
        kind: ControllerKind,
        live: &LivePadSnapshot,
        window: &gpui_kit::Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let shape = Shape::of(kind);
        let width = (stage_viewport_rems(window, 20.).0 * 0.32).clamp(9., 17.);
        let height = width * drawing::HEIGHT / drawing::WIDTH;
        let image = self.front_image(shape, &studio_svg_colours(cx), true, cx);
        let mut keys = Vec::with_capacity(17);
        self.live_keys(shape, (width, height), live, cx, &mut keys);
        div()
            .debug_selector(|| "studio-live-controller".into())
            .image_cache(self.images.clone())
            .relative()
            .mx_auto()
            .flex_shrink_0()
            .w(rems(width))
            .h(rems(height))
            .child(img(image).size_full())
            .children(keys)
            .into_any_element()
    }

    /// A device preview is read-only. Pinning a key shows what the current game
    /// profile sends, without starting a remap or changing the Big Screen bindings.
    pub(super) fn render_device_preview(
        &mut self,
        prefs: &ControllerPrefs,
        shown: ControllerKind,
        available: (f32, f32),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let shape = Shape::of(shown);
        let image = self.base_svg_image(shape, &studio_svg_colours(cx), cx);
        // Leave room for the selected key's readout on a short desktop window.
        let max_width = (available.1 - 20.) * drawing::WIDTH / drawing::HEIGHT;
        let width = (available.0 - 2.).max(17.).min(max_width.clamp(17., 30.));
        let height = width * drawing::HEIGHT / drawing::WIDTH;
        let choice = match self.hovered_part {
            Some(Part::Button(b)) => Some(b),
            _ => self.preview_button,
        };
        let keys = self.device_keys(shape, (width, height), choice, cx);
        let details = if !prefs.game_remap_enabled {
            t("settings.controller_map.games.disabled_note")
        } else if let Some(physical) = choice {
            let pad = Self::active_game_pad(shown, cx);
            let logical = ButtonMap::translate_for_game_profile(
                prefs,
                prefs.active_game_profile_id(),
                physical,
                &pad.identity(),
            );
            if physical == logical {
                t_args(
                    "settings.controller_map.games.row_default",
                    &[("button", calibration_button_name(physical, shown).as_ref())],
                )
            } else {
                t_args(
                    "settings.controller_map.games.row_remapped",
                    &[
                        (
                            "physical",
                            calibration_button_name(physical, shown).as_ref(),
                        ),
                        ("logical", calibration_button_name(logical, shown).as_ref()),
                    ],
                )
            }
        } else {
            layout_family_name(shown).into()
        };
        let stage = div()
            .debug_selector(|| "device-controller-svg".into())
            .image_cache(self.images.clone())
            .relative()
            .flex_shrink_0()
            .w(rems(width))
            .h(rems(height))
            .child(img(image).size_full())
            .children(keys);
        panel_card(cx)
            .debug_selector(|| "device-controller-map".into())
            .child(super::overview::devices::heading(
                IconName::Gamepad2,
                "settings.field.panel_button_map.label",
                cx,
            ))
            .child(div().w_full().flex().justify_center().py_2().child(stage))
            .child(
                row_between()
                    .flex_wrap()
                    .gap_2()
                    .px_3p5()
                    .py_2()
                    .border_t_1()
                    .border_color(c.hairline)
                    .child(txt_xs_bold(details, c.fg))
                    .child(super::overview::devices::link(
                        "device-test",
                        "settings.subtab.controller.test",
                        "controller/test",
                    )),
            )
            .into_any_element()
    }

    /// The portable diagram is an inspector. The native editor below Advanced
    /// is the only place where a fallback remap may be changed.
    pub(super) fn render_portable_stage(
        &mut self,
        layout: Option<&Layout>,
        shown: ControllerKind,
        window: &gpui_kit::Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let shape = Shape::of(shown);
        let image = self.base_svg_image(shape, &studio_svg_colours(cx), cx);
        let (available, height) = stage_viewport_rems(window, 20.);
        let max_width = (height - 22.).clamp(11., 22.) * drawing::WIDTH / drawing::HEIGHT;
        let w = if self.studio.is_some() {
            (available * 0.32).clamp(9., 19.)
        } else {
            (available * 0.62).min(max_width).clamp(20., 32.)
        };
        let h = w * drawing::HEIGHT / drawing::WIDTH;
        let mut diagram = div()
            .debug_selector(|| "controller-portable-svg".into())
            .image_cache(self.images.clone())
            .relative()
            .flex_shrink_0()
            .w(rems(w))
            .h(rems(h))
            .children(studio_halo_backdrop(w, h, cx))
            .child(abs_rect(0., 0., w, h).child(img(image).size_full()));
        if let Some(studio) = &self.studio {
            let keys = self.device_keys(shape, (w, h), studio.highlight(), cx);
            return div()
                .flex()
                .justify_center()
                .child(diagram.children(keys))
                .into_any_element();
        }
        let mut readout = None;
        if let Some(layout) = layout {
            let expanded = self.universal.show_bindings;
            let keys = self.device_keys(shape, (w, h), self.preview_button, cx);
            let button = Button::new("controller-show-commands")
                .debug_selector(|| "controller-show-commands".into())
                .small()
                .rounded(CAPSULE_RADIUS)
                .h_8()
                .outline()
                .icon(if expanded {
                    IconName::ChevronUp
                } else {
                    IconName::ChevronDown
                })
                .label(t("settings.controller_map.universal.commands"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.universal.show_bindings = !this.universal.show_bindings;
                    this.preview_button = None;
                    cx.notify();
                }));
            diagram = diagram.children(keys).child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(rems(h * 0.80))
                    .flex()
                    .justify_center()
                    .child(button),
            );
            if expanded {
                readout = Some(
                    bindings::preview(layout, shown, cx)
                        .debug_selector(|| "controller-preview-commands".into())
                        .justify_center()
                        .into_any_element(),
                );
            } else if let Some(button) = self.preview_button {
                readout = Some(
                    row()
                        .debug_selector(|| "controller-preview-button".into())
                        .child(bindings::for_button(layout, button, shown, cx))
                        .into_any_element(),
                );
            }
        }
        panel_card(cx)
            .p_3()
            .gap_2()
            .items_center()
            .child(diagram)
            .children(readout.map(|r| {
                row()
                    .w_full()
                    .justify_center()
                    .border_t_1()
                    .border_color(UiColors::of(cx).hairline)
                    .pt_2()
                    .child(r)
            }))
            .into_any_element()
    }

    fn render_cradle_remap_button(
        &self,
        target_pad: Option<ControllerInfo>,
        box_h: f32,
        c: UiColors,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let disabled = target_pad.is_none();
        let label = t("settings.controller_map.remap_with_controller");
        let inner = row()
            .gap_2()
            .child(Icon::new(IconName::Gamepad2).small())
            .child(div().text_xs().font_semibold().child(label.clone()))
            .when(!disabled, |r| r.child(dot(0.375, c.success)));
        let btn = Button::new("controller-remap-wizard")
            .primary()
            .small()
            .rounded(CAPSULE_RADIUS)
            .h_8()
            .px_3p5()
            .accessibility_label(label)
            .disabled(disabled)
            .when(disabled, |b| {
                b.tooltip(t("settings.controller_map.remap_connect_tooltip"))
            })
            .child(inner)
            .on_click(cx.listener(move |this, _, window, cx| {
                let Some(target) = target_pad.clone() else {
                    return;
                };
                this.stop_editing(cx);
                let pid = Some(
                    ButtonMapPanel::prefs(cx)
                        .active_game_profile_id()
                        .to_owned(),
                );
                wizard::open_calibration_wizard_for_profile(target, pid, window, cx);
            }));
        div()
            .absolute()
            .left_0()
            .right_0()
            .top(rems(box_h * 0.80))
            .flex()
            .justify_center()
            .child(btn)
    }

    pub(super) fn render_hero_stage(
        &mut self,
        HeroStageCtx {
            prefs,
            pad,
            selected_pad,
            shown,
            live,
        }: HeroStageCtx<'_>,
        window: &gpui_kit::Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let (is_games, is_test) = (self.mode == PanelMode::Games, self.mode == PanelMode::Test);
        let (shape, colours) = (Shape::of(shown), studio_svg_colours(cx));
        let (lit, active) = (game_and_test_lit_parts(), self.active_parts());
        let (active_profile, pad_id) = (prefs.active_game_profile_id(), pad.identity());
        let remapped_mask = if is_games {
            CALIBRATION_ORDER.iter().fold(0u32, |m, &b| {
                if ButtonMap::physical_for_game_profile(prefs, active_profile, b, &pad_id) != b {
                    m | button_bit(b)
                } else {
                    m
                }
            })
        } else {
            0
        };

        let (avail_w, vis_h) = stage_viewport_rems(window, 24.0);
        let wing_max_w = (avail_w * 0.24).clamp(15.5, 24.5);
        let box_w = if is_games {
            let max_h = (vis_h - 26.0).clamp(15.0, 32.0) * drawing::WIDTH / drawing::HEIGHT;
            (avail_w * 0.56).min(max_h).clamp(24.0, 42.0)
        } else {
            let max_w = (avail_w - 2.0 * wing_max_w - 4.0).max(20.5);
            let max_h = (vis_h - 25.0).clamp(16.0, 27.5) * drawing::WIDTH / drawing::HEIGHT;
            max_w.min(max_h).clamp(20.5, 36.0)
        };
        let box_h = box_w * drawing::HEIGHT / drawing::WIDTH;

        let cur_image = self.front_image(shape, &colours, is_test, cx);
        let spec = OverlaySpec {
            shape,
            size: (box_w, box_h),
            lit: &lit,
            active: &active,
            remapped_mask,
            live,
            rumble: self.calibrate.active_rumble(),
        };
        let overlays = self.build_front_overlays(&spec, cx);

        let cradle_remap =
            is_games.then(|| self.render_cradle_remap_button(selected_pad.clone(), box_h, c, cx));

        let diagram = div()
            .debug_selector(|| "profile-controller-svg".into())
            .image_cache(self.images.clone())
            .relative()
            .flex_shrink_0()
            .w(rems(box_w))
            .h(rems(box_h))
            .children(studio_halo_backdrop(box_w, box_h, cx))
            .child(
                abs_rect(0.0, 0.0, box_w, box_h)
                    .child(img(cur_image).size_full())
                    .children(overlays),
            )
            .children(cradle_remap);

        let stage_top = is_test.then(|| {
            let conn_badge = selected_pad.as_ref().and_then(|p| {
                render_connection_badge("controller-stage-connection", p.connection, cx)
            });
            let glyph_chip = render_glyph_dropdown(
                "controller-glyphs",
                Size::XSmall,
                Some(t("settings.controller_map.shown_as")),
                prefs,
                shown,
            );
            let scope_key = "settings.controller_map.scope_calibrate";
            row_between()
                .flex_wrap()
                .gap_2()
                .child(
                    wrap_row()
                        .gap_2()
                        .child(txt_xs_bold(layout_family_name(shown), c.fg))
                        .child(glyph_chip)
                        .children(conn_badge)
                        .child(txt_xs(t(scope_key), c.muted)),
                )
                .child(self.render_cal_header_badges(live, selected_pad.is_some(), cx))
        });

        let has_pad = selected_pad.is_some();
        let arena: AnyElement = if is_test && !has_pad {
            v_flex()
                .w_full()
                .min_w_0()
                .py_6()
                .px_4()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .max_w(rems(32.0))
                        .text_sm()
                        .text_center()
                        .text_color(c.muted)
                        .child(t("settings.controller_map.cal.no_pad")),
                )
                .into_any_element()
        } else if is_test {
            let left = self.render_cal_stage_wing(true, live, shown, wing_max_w, cx);
            let right = self.render_cal_stage_wing(false, live, shown, wing_max_w, cx);
            let panels = wrap_row()
                .w_full()
                .min_w_0()
                .justify_center()
                .gap_3()
                .py_1();
            // Keep the two measurements on the same row when the diagram
            // and both minimum-width wings cannot fit side by side.
            if avail_w < box_w + 2. * (calibrate::MIN_WING_REM + 0.75) {
                v_flex()
                    .w_full()
                    .items_center()
                    .gap_3()
                    .child(diagram)
                    .child(panels.child(left).child(right))
                    .into_any_element()
            } else {
                panels
                    .when(avail_w >= 80., |r| r.gap_6())
                    .child(left)
                    .child(diagram)
                    .child(right)
                    .into_any_element()
            }
        } else {
            h_flex()
                .w_full()
                .min_w_0()
                .items_center()
                .justify_center()
                .py_1()
                .child(diagram)
                .into_any_element()
        };

        let dock = if is_test && !has_pad {
            div().into_any_element()
        } else if is_test {
            self.render_cal_buttons_dock(live, shown, cx)
        } else {
            self.render_games_dock(prefs, pad, shown, cx)
        };
        let hero_card = panel_card(cx)
            .overflow_hidden()
            .gap_3()
            .p_3()
            .when(self.editing_game_btn.is_some(), |d| {
                d.border_color(c.primary)
            })
            .when(is_games && !prefs.game_remap_enabled, |v| v.opacity(0.58))
            .children(stage_top)
            .child(arena)
            .child(dock);

        if is_test && has_pad {
            col()
                .gap_3()
                .child(hero_card)
                .child(self.render_cal_dashboard(live, selected_pad.as_ref(), cx))
                .into_any_element()
        } else {
            hero_card.into_any_element()
        }
    }

    fn render_games_dock(
        &self,
        prefs: &ControllerPrefs,
        pad: &ControllerInfo,
        shown: ControllerKind,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let (active_profile, pad_id) = (prefs.active_game_profile_id(), pad.identity());
        let dock_base = col()
            .pt_2p5()
            .px_1()
            .gap_2()
            .border_t_1()
            .border_color(if self.editing_game_btn.is_some() {
                c.primary
            } else {
                c.hairline
            })
            .debug_selector(|| "controller-stage-readout".into());

        if let Some(logical) = self.editing_game_btn {
            let cur = ButtonMap::physical_for_game_profile(prefs, active_profile, logical, &pad_id);
            let picks = CALIBRATION_ORDER.into_iter().enumerate().map(|(ix, b)| {
                let v = if cur == b {
                    CapsuleBtnVariant::Primary
                } else {
                    CapsuleBtnVariant::Outline
                };
                btn_xs(
                    ("dock-game-pick", ix),
                    v,
                    calibration_cap_label(b, shown),
                    cx.listener(move |this, _, _, cx| this.assign_game_button(logical, b, cx)),
                )
            });
            let prompt = readout_line(
                t_args(
                    "settings.controller_map.remapping_prompt",
                    &[("job", calibration_button_name(logical, shown).as_ref())],
                ),
                c.fg,
                true,
            );
            let cancel = btn_xs(
                "dock-cancel-game-edit",
                CapsuleBtnVariant::Ghost,
                t("settings.common.cancel"),
                cx.listener(|this, _, _, cx| this.stop_editing(cx)),
            );
            return dock_base
                .child(row_between().gap_2().child(prompt).child(cancel))
                .child(
                    wrap_row()
                        .gap_1()
                        .child(
                            txt_xs(t("settings.controller_map.assign_button"), c.primary)
                                .font_medium(),
                        )
                        .children(picks),
                )
                .into_any_element();
        }

        if let Some(Part::Button(logical)) = self.hovered_part {
            let phys =
                ButtonMap::physical_for_game_profile(prefs, active_profile, logical, &pad_id);
            let lname = calibration_button_name(logical, shown);
            let msg = if phys != logical {
                t_args(
                    "settings.controller_map.games.row_remapped",
                    &[
                        ("physical", calibration_button_name(phys, shown).as_ref()),
                        ("logical", lname.as_ref()),
                    ],
                )
            } else {
                t_args(
                    "settings.controller_map.games.row_default",
                    &[("button", lname.as_ref())],
                )
            };
            let cap = render_keycap(
                calibration_cap_label(phys, shown),
                is_round_button(phys),
                true,
                cx,
            );
            return dock_base
                .child(
                    row()
                        .gap_2()
                        .child(cap)
                        .child(readout_line(msg, c.fg, phys != logical)),
                )
                .into_any_element();
        }

        let remaps: Vec<_> = CALIBRATION_ORDER
            .into_iter()
            .filter_map(|l| {
                let p = ButtonMap::physical_for_game_profile(prefs, active_profile, l, &pad_id);
                (p != l).then_some((l, p))
            })
            .collect();
        if remaps.is_empty() {
            return dock_base
                .child(readout_line(
                    t("settings.controller_map.games.no_remaps_hint"),
                    c.muted,
                    false,
                ))
                .into_any_element();
        }

        let count_s = remaps.len().to_string();
        let chips = remaps.into_iter().enumerate().map(|(ix, (logical, phys))| {
            let lbl = format!(
                "{} -> {}",
                calibration_cap_label(phys, shown),
                calibration_cap_label(logical, shown)
            );
            btn_ic(
                ("dock-remap-chip", ix),
                CapsuleBtnVariant::Outline,
                Size::XSmall,
                IconName::X,
                Some(lbl.into()),
                cx.listener(move |this, _, _, cx| this.assign_game_button(logical, logical, cx)),
            )
        });
        let title = txt_xs_bold(
            t_args(
                "settings.controller_map.games.active_remaps",
                &[("count", count_s.as_str())],
            ),
            c.fg,
        );
        dock_base
            .child(wrap_row().w_full().gap_1p5().child(title).children(chips))
            .into_any_element()
    }
}
