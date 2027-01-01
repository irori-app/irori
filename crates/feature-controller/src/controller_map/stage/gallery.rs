//! Read-only hardware cards. Only the selected card owns the mapping inspector.
use super::*;
use gpui_kit::{ElementId, StatefulInteractiveElement as _};
use irori_ui::gamepad::PadButton;
use irori_ui::settings_widgets::neutral_pill_tag;
use irori_ui::style::KeyboardFocusable as _;
use irori_ui_dialogs::controller_ui::{
    active_controller_from, battery_text, connection_label, select_controller, strip::slot_label,
};

fn columns(count: usize, width: f32) -> usize {
    count.clamp(
        1,
        if width >= 57. {
            3
        } else if width >= 37. {
            2
        } else {
            1
        },
    )
}

impl ButtonMapPanel {
    pub(in crate::controller_map) fn render_device_preview(
        &mut self,
        prefs: &ControllerPrefs,
        shown: ControllerKind,
        (width, height): (f32, f32),
        pads: &[ControllerInfo],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active = active_controller_from(pads, cx).map_or(0, |(i, _)| i);
        let cols = columns(pads.len(), width);
        let span = ((width - (cols - 1) as f32) / cols as f32).clamp(12., 34.);
        let w =
            (span - 2.5).min(((height - 23.) * drawing::WIDTH / drawing::HEIGHT).clamp(16., 29.));
        let mut grid = col().gap_3();
        let choice = match self.hovered_part {
            Some(Part::Button(b)) => Some(b),
            _ => self.preview_button,
        };
        for first in (0..pads.len().max(1)).step_by(cols) {
            let mut line = row().w_full().gap_3().justify_center();
            for slot in first..(first + cols).min(pads.len().max(1)) {
                let pad = pads.get(slot);
                let selected = slot == active;
                let kind = if selected {
                    shown
                } else {
                    pad.map_or(shown, |p| p.kind)
                };
                let shape = Shape::of(kind);
                let h = w * drawing::HEIGHT / drawing::WIDTH;
                let image = self.front_image(shape, &studio_svg_colours(cx), true, cx);
                let mut keys = Vec::with_capacity(20);
                let sample = pad.map(|p| Self::device_sample(p, cx)).unwrap_or_default();
                self.live_keys(shape, (w, h), &sample, cx, &mut keys);
                if selected {
                    keys.extend(self.device_keys(shape, (w, h), choice, cx));
                }
                let diagram = div()
                    .image_cache(self.images.clone())
                    .relative()
                    .flex_shrink_0()
                    .when(selected, |el| {
                        el.debug_selector(|| "device-controller-svg".into())
                    })
                    .w(rems(w))
                    .h(rems(h))
                    .child(img(image).size_full())
                    .children(keys);
                let card = panel_card(cx)
                    .max_w(rems(span))
                    .p_3()
                    .gap_2()
                    .items_center();
                let Some(pad) = pad else {
                    line = line.child(card.child(diagram));
                    continue;
                };
                let c = UiColors::of(cx);
                let key = pad.identity().profile_key();
                let header = row_between()
                    .child(neutral_pill_tag(slot_label(slot), cx))
                    .when(selected, |r| {
                        r.child(Icon::new(IconName::Check).small().text_color(c.primary))
                    });
                let status = row_between()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        row()
                            .gap_1p5()
                            .min_w_0()
                            .children(render_connection_badge(
                                ElementId::Name(format!("device-link-{slot}").into()),
                                pad.connection,
                                cx,
                            ))
                            .children(
                                connection_label(pad.connection)
                                    .map(|label| txt_xs(label, c.muted).min_w_0().truncate()),
                            ),
                    )
                    .children(battery_text(pad.battery).map(|b| {
                        row()
                            .gap_1p5()
                            .child(dot(
                                0.4,
                                if pad.battery.is_low() {
                                    c.danger
                                } else {
                                    c.success
                                },
                            ))
                            .child(txt_xs(b, c.muted))
                    }));
                let name = div()
                    .w_full()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .font_semibold()
                    .child(pad.name.clone());
                let card = card
                    .id(ElementId::Name(format!("device-slot-{slot}").into()))
                    .debug_selector(move || format!("device-slot-{slot}"))
                    .keyboard_focusable(cx)
                    .cursor_pointer()
                    .bg(c
                        .secondary
                        .blend(c.info.opacity(if selected { 0.065 } else { 0.015 })))
                    .when(selected, |el| el.border_color(c.primary.opacity(0.72)))
                    .hover(move |el| el.border_color(c.fg.opacity(0.45)))
                    .when(!selected, |el| {
                        el.on_click(move |_, _, cx| select_controller(slot, key.clone(), cx))
                    })
                    .child(header)
                    .child(diagram)
                    .child(name)
                    .child(status);
                line = line.child(card);
            }
            grid = grid.child(line);
        }
        let details = Self::device_details(prefs, shown, choice, cx);
        grid.debug_selector(|| "device-controller-map".into())
            .child(row().justify_center().w_full().child(
                txt_xs_bold(details, UiColors::of(cx).muted).min_w_0().when(
                    choice.is_none() && !pads.is_empty() && prefs.game_remap_enabled,
                    |d| d.invisible(),
                ),
            ))
            .into_any_element()
    }

    fn device_details(
        prefs: &ControllerPrefs,
        shown: ControllerKind,
        choice: Option<PadButton>,
        cx: &gpui_kit::App,
    ) -> SharedString {
        if !prefs.game_remap_enabled {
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
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grid_keeps_one_large_pad_and_wraps_multiple_devices() {
        for (count, width, expected) in [
            (0, 20., 1),
            (1, 90., 1),
            (2, 45., 2),
            (3, 35., 1),
            (3, 60., 3),
            (5, 45., 2),
        ] {
            assert_eq!(columns(count, width), expected);
        }
    }
}
