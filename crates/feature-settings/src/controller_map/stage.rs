//! Hero interactive controller diagram stage for `In-game remaps` and `Test`:
//! zero-lag cached base SVGs, GPU-composited button/stick/trigger/rumble
//! overlays, tester wings, and contextual bottom dock.

mod overlays;

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Hsla, Image, ImageFormat, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Styled as _, div, img, rems,
};
use irori_bigpicture::gamepad::bindings::{ButtonMap, CALIBRATION_ORDER};
use irori_bigpicture::gamepad::drawing::{self, Colours, Part, Shape};
use irori_bigpicture::gamepad::telemetry::button_bit;
use irori_bigpicture::gamepad::{ControllerInfo, ControllerKind, LivePadSnapshot, PadButton};
use irori_core::controller_prefs::ControllerPrefs;
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::hairline_color;

use crate::appearance::hex;
use crate::controllers::render_connection_badge;
use crate::widgets::{CAPSULE_RADIUS, group_panel};

use super::calibrate::RumbleSide;
use super::overview::{CONTROLLER_MAX_WIDTH_REM, SETTINGS_CHROME_W_REM};
use super::wizard::{calibration_button_name, calibration_cap_label};
use super::{
    ButtonMapPanel, PanelMode, game_and_test_lit_parts, is_round_button, layout_family_name,
    render_keycap, wizard,
};

pub(super) struct OverlaySpec<'a> {
    pub(super) shape: Shape,
    pub(super) shown: ControllerKind,
    pub(super) size: (f32, f32),
    pub(super) lit: &'a [Part],
    pub(super) active: &'a [Part],
    pub(super) remapped_mask: u32,
    pub(super) live: &'a LivePadSnapshot,
    pub(super) rumble: Option<RumbleSide>,
}

fn readout_line(text: SharedString, color: Hsla, bold: bool) -> AnyElement {
    div()
        .flex_1()
        .min_w_0()
        .text_xs()
        .text_color(color)
        .when(bold, |d| d.font_medium())
        .debug_selector(|| "controller-stage-readout-text".into())
        .child(text)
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
    /// Cached static base SVG rasterized at most once per `(Shape, Colours)`.
    pub(super) fn base_svg_image(
        &mut self,
        shape: Shape,
        colours: &Colours,
        cx: &mut gpui_kit::App,
    ) -> Arc<Image> {
        let key = (shape, colours.clone());
        if let Some(existing) = self.base_svgs.get(&key) {
            return Arc::clone(existing);
        }
        let svg = drawing::svg_base(shape, colours);
        let image = Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes()));
        // Keep cache strictly bounded (3 shapes * 2 themes = 6), removing
        // evicted `ImageSource::Image` entries from GPUI's global asset table.
        if self.base_svgs.len() >= 12 {
            let window_handle = self.window_handle;
            let evicted: Vec<Arc<Image>> = self.base_svgs.drain().map(|(_, old)| old).collect();
            cx.defer(move |cx| {
                for old in evicted {
                    irori_ui::art::drop_image_asset_in(old, window_handle, cx);
                }
            });
        }
        self.base_svgs.insert(key, Arc::clone(&image));
        image
    }

    /// Render the Hero controller stage for `In-game remaps` or `Test`.
    pub(super) fn render_hero_stage(
        &mut self,
        ctx: HeroStageCtx<'_>,
        window: &gpui_kit::Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let HeroStageCtx {
            prefs,
            pad,
            selected_pad,
            shown,
            live,
        } = ctx;
        let theme = cx.theme();
        let (fg_main, fg_muted, primary, border, body, muted, ring, success) = (
            theme.foreground,
            theme.muted_foreground,
            theme.primary,
            theme.border,
            theme.secondary,
            theme.muted,
            theme.ring,
            theme.success,
        );

        let is_games = self.mode == PanelMode::Games;
        let is_test = self.mode == PanelMode::Test;

        let shape = Shape::of(shown);
        let studio_body = body.blend(fg_main.opacity(0.095));
        let studio_outline = border.blend(fg_main.opacity(0.24));
        let studio_part = muted.blend(fg_main.opacity(0.055));
        let halo_outer = fg_main.opacity(0.026);
        let halo_inner = primary.opacity(0.045);
        let colours = Colours {
            body: hex(studio_body),
            outline: hex(studio_outline),
            part: hex(studio_part),
            lit: hex(studio_body.blend(primary.opacity(0.26))),
            lit_stroke: hex(studio_body.blend(primary.opacity(0.74))),
            active: hex(primary),
            ring: hex(ring),
        };
        let lit = game_and_test_lit_parts();
        let active = self.active_parts();

        let active_profile = prefs.active_game_profile_id();
        let pad_id = pad.identity();
        let mut remapped_mask = 0u32;
        if is_games {
            for btn in CALIBRATION_ORDER {
                if ButtonMap::physical_for_game_profile(prefs, active_profile, btn, &pad_id) != btn
                {
                    remapped_mask |= button_bit(btn);
                }
            }
        }
        let vis = irori_ui::style::visible_size(window);
        let rem = f32::from(window.rem_size()).max(1.0);
        let vis_w_rem = f32::from(vis.width) / rem;
        let vis_h_rem = f32::from(vis.height) / rem;
        let avail_w_rem =
            (vis_w_rem - SETTINGS_CHROME_W_REM).clamp(24.0, CONTROLLER_MAX_WIDTH_REM - 4.5);

        let wing_max_w = (avail_w_rem * 0.24).clamp(15.5, 24.5);
        let box_w = if is_games {
            let avail_svg_h = (vis_h_rem - 26.0).clamp(15.0, 32.0);
            let max_w_from_h = avail_svg_h * drawing::WIDTH / drawing::HEIGHT;
            (avail_w_rem * 0.56).min(max_w_from_h).clamp(24.0, 42.0)
        } else {
            let max_w_from_w = (avail_w_rem - 2.0 * wing_max_w - 4.0).max(20.5);
            let avail_svg_h = (vis_h_rem - 31.0).clamp(13.5, 27.5);
            let max_w_from_h = avail_svg_h * drawing::WIDTH / drawing::HEIGHT;
            max_w_from_w.min(max_w_from_h).clamp(20.5, 36.0)
        };
        let box_h = box_w * drawing::HEIGHT / drawing::WIDTH;

        let cur_image = self.base_svg_image(shape, &colours, cx);
        let spec = OverlaySpec {
            shape,
            shown,
            size: (box_w, box_h),
            lit: &lit,
            active: &active,
            remapped_mask,
            live,
            rumble: self.calibrate.active_rumble(),
        };
        let overlays = self.build_front_overlays(&spec, cx);

        // `Remap with controller` button nestled in the natural cradle between grips on `In-game remaps`.
        let cradle_remap = is_games.then(|| {
            let target_pad = selected_pad.clone();
            let disabled = target_pad.is_none();
            let label_text = t("settings.controller_map.remap_with_controller");
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(rems(box_h * 0.80))
                .flex()
                .justify_center()
                .child(
                    Button::new("controller-remap-wizard")
                        .primary()
                        .small()
                        .rounded(CAPSULE_RADIUS)
                        .h_8()
                        .px_3p5()
                        .accessibility_label(label_text.clone())
                        .disabled(disabled)
                        .when(disabled, |btn| {
                            btn.tooltip(t("settings.controller_map.remap_connect_tooltip"))
                        })
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .child(Icon::new(IconName::Gamepad2).small())
                                .child(div().text_xs().font_semibold().child(label_text))
                                .when(!disabled, |row| {
                                    row.child(div().size_1p5().rounded_full().bg(success))
                                }),
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let Some(target) = target_pad.clone() else {
                                return;
                            };
                            this.stop_editing(cx);
                            let target_profile = Some(
                                ButtonMapPanel::prefs(cx)
                                    .active_game_profile_id()
                                    .to_owned(),
                            );
                            wizard::open_calibration_wizard_for_profile(
                                target,
                                target_profile,
                                window,
                                cx,
                            );
                        })),
                )
        });

        let diagram = div()
            .image_cache(self.images.clone())
            .relative()
            .flex_shrink_0()
            .w(rems(box_w))
            .h(rems(box_h))
            // Soft concentric studio backdrop behind the controller (zero blur cost).
            .child(
                div()
                    .absolute()
                    .left(rems(-box_w * 0.08))
                    .top(rems(box_h * 0.04))
                    .w(rems(box_w * 1.16))
                    .h(rems(box_h * 0.88))
                    .rounded_full()
                    .bg(halo_outer),
            )
            .child(
                div()
                    .absolute()
                    .left(rems(box_w * 0.08))
                    .top(rems(box_h * 0.14))
                    .w(rems(box_w * 0.84))
                    .h(rems(box_h * 0.66))
                    .rounded_full()
                    .bg(halo_inner),
            )
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .w(rems(box_w))
                    .h(rems(box_h))
                    .child(img(cur_image).size_full())
                    .children(overlays),
            )
            .children(cradle_remap);

        let editing = self.editing_game_btn.is_some();
        let stage_conn_badge = selected_pad
            .as_ref()
            .and_then(|p| render_connection_badge("controller-stage-connection", p.connection, cx));
        let stage_top = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .items_center()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(fg_main)
                            .child(layout_family_name(shown)),
                    )
                    .child(self.render_glyph_chip(prefs, shown))
                    .children(stage_conn_badge)
                    .child(div().text_xs().text_color(fg_muted).child(t(if is_games {
                        "settings.controller_map.scope_games"
                    } else {
                        "settings.controller_map.scope_calibrate"
                    }))),
            )
            .when(is_test, |row| {
                row.child(self.render_cal_header_badges(live, selected_pad.is_some(), cx))
            });

        let arena: AnyElement = if is_test {
            let left_col = self.render_cal_stage_wing(true, live, shown, wing_max_w, cx);
            let right_col = self.render_cal_stage_wing(false, live, shown, wing_max_w, cx);
            h_flex()
                .w_full()
                .min_w_0()
                .flex_wrap()
                .items_center()
                .justify_center()
                .when(avail_w_rem >= 80.0, |r| r.gap_6())
                .when(avail_w_rem < 80.0, |r| r.gap_3())
                .py_1()
                .child(left_col)
                .child(diagram)
                .child(right_col)
                .into_any_element()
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

        let dock = if is_test {
            self.render_cal_buttons_dock(live, shown, cx)
        } else {
            self.render_games_dock(prefs, pad, shown, cx)
        };

        let hero_card = group_panel(cx)
            .min_w_0()
            .overflow_hidden()
            .flex()
            .flex_col()
            .gap_3()
            .p_3()
            .when(editing, |d| d.border_color(primary))
            .when(is_games && !prefs.game_remap_enabled, |v| v.opacity(0.58))
            .child(stage_top)
            .child(arena)
            .child(dock);

        if is_test {
            let dashboard = self.render_cal_dashboard(live, selected_pad.as_ref(), cx);
            v_flex()
                .w_full()
                .min_w_0()
                .gap_3()
                .child(hero_card)
                .child(dashboard)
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
        let (muted_fg, fg, primary) = {
            let theme = cx.theme();
            (theme.muted_foreground, theme.foreground, theme.primary)
        };
        let border = hairline_color(cx);
        let editing = self.editing_game_btn.is_some();

        let dock_base = v_flex()
            .w_full()
            .min_w_0()
            .pt_2p5()
            .px_1()
            .gap_2()
            .border_t_1()
            .border_color(if editing { primary } else { border })
            .debug_selector(|| "controller-stage-readout".into());

        // Active listening + inline 17-button quick-pick dock for In-game remaps.
        if let Some(logical) = self.editing_game_btn {
            let active_profile = prefs.active_game_profile_id();
            let current_phys = ButtonMap::physical_for_game_profile(
                prefs,
                active_profile,
                logical,
                &pad.identity(),
            );
            let picks = CALIBRATION_ORDER.into_iter().enumerate().map(|(ix, b)| {
                let selected = current_phys == b;
                Button::new(("dock-game-pick", ix))
                    .when(selected, |btn| btn.primary())
                    .when(!selected, |btn| btn.outline())
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .label(calibration_cap_label(b, shown))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.assign_game_button(logical, b, cx);
                    }))
            });
            return dock_base
                .child(
                    h_flex()
                        .w_full()
                        .justify_between()
                        .items_center()
                        .gap_2()
                        .child(readout_line(
                            t_args(
                                "settings.controller_map.remapping_prompt",
                                &[("job", calibration_button_name(logical, shown).as_ref())],
                            ),
                            fg,
                            true,
                        ))
                        .child(
                            Button::new("dock-cancel-game-edit")
                                .ghost()
                                .xsmall()
                                .rounded(CAPSULE_RADIUS)
                                .label(t("settings.common.cancel"))
                                .on_click(cx.listener(|this, _, _, cx| this.stop_editing(cx))),
                        ),
                )
                .child(
                    h_flex()
                        .gap_1()
                        .flex_wrap()
                        .items_center()
                        .child(
                            div()
                                .text_xs()
                                .font_medium()
                                .text_color(primary)
                                .child(t("settings.controller_map.assign_button")),
                        )
                        .children(picks),
                )
                .into_any_element();
        }

        // Idle dock: hovered readout OR compact removable chips of active remaps.
        let active_profile = prefs.active_game_profile_id();
        let pad_id = pad.identity();
        if let Some(Part::Button(logical)) = self.hovered_part {
            let physical =
                ButtonMap::physical_for_game_profile(prefs, active_profile, logical, &pad_id);
            let logical_name = calibration_button_name(logical, shown);
            let msg = if physical != logical {
                let physical_name = calibration_button_name(physical, shown);
                t_args(
                    "settings.controller_map.games.row_remapped",
                    &[
                        ("physical", physical_name.as_ref()),
                        ("logical", logical_name.as_ref()),
                    ],
                )
            } else {
                t_args(
                    "settings.controller_map.games.row_default",
                    &[("button", logical_name.as_ref())],
                )
            };
            return dock_base
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(render_keycap(
                            calibration_cap_label(physical, shown),
                            is_round_button(physical),
                            true,
                            cx,
                        ))
                        .child(readout_line(msg, fg, physical != logical)),
                )
                .into_any_element();
        }

        let remaps: Vec<(PadButton, PadButton)> = CALIBRATION_ORDER
            .into_iter()
            .filter_map(|logical| {
                let phys =
                    ButtonMap::physical_for_game_profile(prefs, active_profile, logical, &pad_id);
                (phys != logical).then_some((logical, phys))
            })
            .collect();

        if remaps.is_empty() {
            return dock_base
                .child(readout_line(
                    t("settings.controller_map.games.no_remaps_hint"),
                    muted_fg,
                    false,
                ))
                .into_any_element();
        }

        let count_str = remaps.len().to_string();
        let chips = remaps.into_iter().enumerate().map(|(ix, (logical, phys))| {
            let label = format!(
                "{} -> {}",
                calibration_cap_label(phys, shown),
                calibration_cap_label(logical, shown)
            );
            Button::new(("dock-remap-chip", ix))
                .outline()
                .xsmall()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::X)
                .label(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.assign_game_button(logical, logical, cx);
                }))
        });

        dock_base
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .gap_1p5()
                    .items_center()
                    .child(div().text_xs().font_semibold().text_color(fg).child(t_args(
                        "settings.controller_map.games.active_remaps",
                        &[("count", count_str.as_str())],
                    )))
                    .children(chips),
            )
            .into_any_element()
    }
}
