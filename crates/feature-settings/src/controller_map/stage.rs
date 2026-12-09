//! Hero interactive controller diagram stage with zero-lag cached base SVGs,
//! GPU-composited button/stick/trigger/rumble overlays, flanking callouts or
//! unified tester wings, and contextual bottom dock.

mod overlays;

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Hsla, Image, ImageFormat, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Styled as _, div, img, rems,
};
use irori_bigpicture::gamepad::bindings::{ButtonMap, CALIBRATION_ORDER, REBINDABLE};
use irori_bigpicture::gamepad::drawing::{self, Colours, Part, Shape};
use irori_bigpicture::gamepad::telemetry::button_bit;
use irori_bigpicture::gamepad::{
    ControllerInfo, ControllerKind, GamepadInput, LivePadSnapshot, PadButton,
};
use irori_core::controller_prefs::ControllerPrefs;
use irori_ui::i18n::{t, t_args};

use crate::appearance::hex;
use crate::controllers::render_connection_badge;

use super::calibrate::RumbleSide;
use super::wizard::{calibration_button_name, calibration_cap_label};
use super::{
    ButtonMapPanel, Job, Place, entries, entry_for_part, guide_label, is_round_button, job_label,
    job_title, layout_family_name, lit_parts, render_keycap, wizard,
};

const HERO_WIDTH_FLANKED_REM: f32 = 20.5;
const HERO_WIDTH_SOLO_REM: f32 = 25.0;

pub(super) struct OverlaySpec<'a> {
    pub(super) shape: Shape,
    pub(super) shown: ControllerKind,
    pub(super) size: (f32, f32),
    pub(super) lit: &'a [Part],
    pub(super) active: &'a [Part],
    pub(super) remapped_mask: u32,
    pub(super) chord_guide: bool,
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
    pub(super) map: &'a ButtonMap,
    pub(super) pad: &'a ControllerInfo,
    pub(super) primary_pad: Option<ControllerInfo>,
    pub(super) actual: ControllerKind,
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

    /// Render the Hero controller stage: header + 3-column arena (flanking callouts
    /// + large cached Hero SVG with `Remap with controller` nestled between grips)
    /// + contextual bottom dock.
    pub(super) fn render_hero_stage(
        &mut self,
        ctx: HeroStageCtx<'_>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let HeroStageCtx {
            prefs,
            map,
            pad,
            primary_pad,
            actual,
            shown,
            live,
        } = ctx;
        let theme = cx.theme();
        let (fg_main, fg_muted, primary, border, bg, body, muted, ring, success, radius_lg) = (
            theme.foreground,
            theme.muted_foreground,
            theme.primary,
            theme.border,
            theme.background,
            theme.secondary,
            theme.muted,
            theme.ring,
            theme.success,
            theme.radius_lg,
        );

        let shape = Shape::of(shown);
        let colours = Colours {
            body: hex(body),
            outline: hex(border),
            part: hex(muted),
            lit: hex(body.blend(primary.opacity(0.24))),
            lit_stroke: hex(body.blend(primary.opacity(0.68))),
            active: hex(primary),
            ring: hex(ring),
        };
        let lit = lit_parts(self.place, map, actual);
        let active = self.active_parts(map, actual);
        let chord_guide =
            self.place == Place::Irori && matches!(self.hovered_job, Some(Job::Chord(_)));

        let active_profile = prefs.active_game_profile_id();
        let pad_id = pad.identity();
        let mut remapped_mask = 0u32;
        if self.place == Place::Games {
            for btn in CALIBRATION_ORDER {
                if ButtonMap::physical_for_game_profile(prefs, active_profile, btn, &pad_id) != btn
                {
                    remapped_mask |= button_bit(btn);
                }
            }
        }
        let box_w = if self.place == Place::Games {
            HERO_WIDTH_SOLO_REM
        } else {
            HERO_WIDTH_FLANKED_REM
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
            chord_guide,
            live,
            rumble: self.calibrate.active_rumble(),
        };
        let overlays = self.build_front_overlays(&spec, cx);

        // `Remap with controller` button nestled in the natural cradle between the grips!
        let cradle_remap = (self.place != Place::Calibrate).then(|| {
            let target_pad = primary_pad.clone();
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
                        .rounded_full()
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
                            let target_profile = (this.place == Place::Games).then(|| {
                                ButtonMapPanel::prefs(cx)
                                    .active_game_profile_id()
                                    .to_owned()
                            });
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

        let editing = self.editing_job.is_some() || self.editing_game_btn.is_some();
        let stage_conn_badge = primary_pad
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
                    .children(stage_conn_badge)
                    .child(
                        div()
                            .text_xs()
                            .text_color(fg_muted)
                            .child(t(match self.place {
                                Place::Irori => "settings.controller_map.scope_irori",
                                Place::Games => "settings.controller_map.scope_games",
                                Place::Calibrate => "settings.controller_map.scope_calibrate",
                            })),
                    ),
            )
            .when(self.place == Place::Calibrate, |row| {
                row.child(self.render_cal_header_badges(live, primary_pad.is_some(), cx))
            });

        let arena: AnyElement = match self.place {
            Place::Irori => {
                let left_col = v_flex()
                    .flex_1()
                    .min_w(rems(10.5))
                    .max_w(rems(14.5))
                    .gap_2()
                    .child(self.render_irori_callout_pill(
                        Job::Input(GamepadInput::PrevPage),
                        map,
                        actual,
                        shown,
                        cx,
                    ))
                    .child(self.render_irori_callout_pill(
                        Job::Input(GamepadInput::Menu),
                        map,
                        actual,
                        shown,
                        cx,
                    ))
                    .child(self.render_irori_callout_pill(Job::Move, map, actual, shown, cx))
                    .child(self.render_irori_callout_pill(
                        Job::Input(GamepadInput::Guide),
                        map,
                        actual,
                        shown,
                        cx,
                    ));
                let right_col = v_flex()
                    .flex_1()
                    .min_w(rems(10.5))
                    .max_w(rems(14.5))
                    .gap_2()
                    .child(self.render_irori_callout_pill(
                        Job::Input(GamepadInput::NextPage),
                        map,
                        actual,
                        shown,
                        cx,
                    ))
                    .child(self.render_irori_callout_pill(
                        Job::Input(GamepadInput::Search),
                        map,
                        actual,
                        shown,
                        cx,
                    ))
                    .child(self.render_irori_callout_pill(
                        Job::Input(GamepadInput::Alt),
                        map,
                        actual,
                        shown,
                        cx,
                    ))
                    .child(self.render_irori_callout_pill(
                        Job::Input(GamepadInput::Back),
                        map,
                        actual,
                        shown,
                        cx,
                    ))
                    .child(self.render_irori_callout_pill(
                        Job::Input(GamepadInput::Confirm),
                        map,
                        actual,
                        shown,
                        cx,
                    ));
                h_flex()
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .child(left_col)
                    .child(diagram)
                    .child(right_col)
                    .into_any_element()
            }
            Place::Games => h_flex()
                .w_full()
                .min_w_0()
                .items_center()
                .justify_center()
                .py_1()
                .child(diagram)
                .into_any_element(),
            Place::Calibrate => {
                let left_col = self.render_cal_stage_wing(true, live, shown, cx);
                let right_col = self.render_cal_stage_wing(false, live, shown, cx);
                h_flex()
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .child(left_col)
                    .child(diagram)
                    .child(right_col)
                    .into_any_element()
            }
        };

        let dock = if self.place == Place::Calibrate {
            self.render_cal_buttons_dock(live, shown, cx)
        } else {
            self.render_stage_dock(prefs, map, pad, actual, shown, cx)
        };

        let hero_card = v_flex()
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .gap_3()
            .p_3()
            .rounded(radius_lg)
            .bg(bg.opacity(0.45))
            .border_1()
            .border_color(if editing { primary } else { border })
            .when(
                self.place == Place::Games && !prefs.game_remap_enabled,
                |v| v.opacity(0.58),
            )
            .child(stage_top)
            .child(arena)
            .child(dock);

        if self.place == Place::Calibrate {
            let dashboard = self.render_cal_dashboard(live, primary_pad.as_ref(), cx);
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

    fn render_stage_dock(
        &self,
        prefs: &ControllerPrefs,
        map: &ButtonMap,
        pad: &ControllerInfo,
        actual: ControllerKind,
        shown: ControllerKind,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (border, muted_fg, fg, primary, secondary, radius) = (
            theme.border,
            theme.muted_foreground,
            theme.foreground,
            theme.primary,
            theme.secondary,
            theme.radius,
        );
        let editing = self.editing_job.is_some() || self.editing_game_btn.is_some();

        let dock_base = v_flex()
            .w_full()
            .min_w_0()
            .px_3()
            .py_2()
            .gap_2()
            .rounded(radius)
            .bg(if editing {
                primary.opacity(0.08)
            } else {
                secondary
            })
            .border_1()
            .border_color(if editing { primary } else { border })
            .debug_selector(|| "controller-stage-readout".into());

        // Active listening + inline quick-pick dock for Big Picture mode.
        if let Some(job) = self.editing_job {
            let current = map.button_for(job, actual);
            let picks = REBINDABLE.into_iter().enumerate().map(|(ix, b)| {
                let selected = current == Some(b);
                Button::new(("dock-irori-pick", ix))
                    .when(selected, |btn| btn.primary())
                    .when(!selected, |btn| btn.outline())
                    .xsmall()
                    .rounded_full()
                    .label(shown.button_label(b))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.assign(job, b, window, cx);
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
                                &[("job", job_label(job).as_ref())],
                            ),
                            fg,
                            true,
                        ))
                        .child(
                            Button::new("dock-cancel-edit")
                                .ghost()
                                .xsmall()
                                .rounded_full()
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

        // Active listening + inline 17-button quick-pick dock for In games mode.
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
                    .rounded_full()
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
                                .rounded_full()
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

        // In games idle dock: show hovered readout OR compact removable chips of active remaps.
        if self.place == Place::Games {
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
                    let phys = ButtonMap::physical_for_game_profile(
                        prefs,
                        active_profile,
                        logical,
                        &pad_id,
                    );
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
                    .rounded_full()
                    .icon(IconName::X)
                    .label(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.assign_game_button(logical, logical, cx);
                    }))
            });

            return dock_base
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
                .into_any_element();
        }

        // Big Picture idle dock: hovered readout OR compact Guide shortcuts strip.
        let inspected = self
            .hovered_job
            .and_then(|job| entries(self.place).iter().copied().find(|e| e.job == job))
            .or_else(|| {
                self.hovered_part
                    .and_then(|part| entry_for_part(self.place, part, map, actual))
            });

        if let Some(entry) = inspected {
            let badge: SharedString = match entry.job {
                Job::Move => t("settings.controller_map.dpad_and_stick"),
                Job::Input(GamepadInput::Guide) => guide_label(shown).into(),
                Job::Input(input) => map.button_for(input, actual).map_or_else(
                    || t("settings.controller_map.no_button"),
                    |b| shown.button_label(b).into(),
                ),
                Job::Chord(input) => {
                    let button = match input {
                        GamepadInput::Up | GamepadInput::Down => shown.glyph(input).to_owned(),
                        _ => map
                            .button_for(input, actual)
                            .map_or("?", |b| shown.button_label(b))
                            .to_owned(),
                    };
                    t_args("settings.controller_map.with_guide", &[("button", &button)])
                }
            };
            return dock_base
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(render_keycap(badge, false, true, cx))
                        .child(readout_line(
                            format!("{}: {}", job_title(entry.job), t(entry.text)).into(),
                            fg,
                            true,
                        )),
                )
                .into_any_element();
        }

        // Compact Guide shortcuts strip + idle hint.
        let guide_name = guide_label(shown);
        let alt_btn = map
            .button_for(GamepadInput::Alt, actual)
            .map_or("X", |b| shown.button_label(b));
        let next_btn = map
            .button_for(GamepadInput::NextPage, actual)
            .map_or("RB", |b| shown.button_label(b));
        dock_base
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(fg)
                                    .child(t("settings.controller_map.guide_shortcuts_label")),
                            )
                            .child(Tag::secondary().xsmall().outline().child(format!(
                                "{guide_name} + {alt_btn} · {}",
                                t("settings.controller_map.guide.clip")
                            )))
                            .child(Tag::secondary().xsmall().outline().child(format!(
                                "{guide_name} + {next_btn} · {}",
                                t("settings.controller_map.guide.screenshot")
                            )))
                            .child(Tag::secondary().xsmall().outline().child(format!(
                                "{guide_name} + ↑↓ · {}",
                                t("settings.controller_map.guide.volume_up")
                            ))),
                    )
                    .child(readout_line(
                        t("settings.controller_map.stage_idle"),
                        muted_fg,
                        false,
                    )),
            )
            .into_any_element()
    }
}
