//! Present physical controls with the same legends as Irori's live tester.
use super::*;
use irori_settings_schema::controller_prefs::universal::Binding;
use irori_ui_dialogs::controller_ui::{render_button_badge, render_text_keycap};

fn pad(code: &str, kind: ControllerKind, cx: &App) -> AnyElement {
    let button = match code {
        "trigger.left" => Some(PadButton::LeftTrigger),
        "trigger.right" => Some(PadButton::RightTrigger),
        _ => code
            .strip_prefix("button.")
            .and_then(PadButton::from_any_id),
    };
    if let Some(button) = button {
        return render_button_badge(button, kind, cx);
    }
    if code.contains("_paddle") {
        return render_text_keycap(
            irori_settings_schema::controller_prefs::universal::button(code).unwrap_or("?"),
            cx,
        );
    }
    render_text_keycap(
        t(if code == "stick.left" {
            "settings.controller_map.cal.sticks_left"
        } else {
            "settings.controller_map.cal.sticks_right"
        }),
        cx,
    )
}

pub(in crate::controller_map) fn physical_key(code: &str) -> &str {
    match code {
        "Up" => "↑",
        "Left" => "←",
        "Down" => "↓",
        "Right" => "→",
        _ => code.strip_prefix("Key").unwrap_or(code),
    }
}

pub(in crate::controller_map) fn binding(
    b: &Binding,
    kind: ControllerKind,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let mut group = row()
        .gap_1p5()
        .flex_shrink_0()
        .child(pad(&b.input, kind, cx))
        .child(txt_xs("→", c.muted));
    let target = match b.action.as_str() {
        "keys.4way" => render_text_keycap(
            b.keys
                .as_ref()
                .map(|keys| {
                    keys.iter()
                        .map(|k| physical_key(k))
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .unwrap_or_default(),
            cx,
        ),
        "key" if b.key.as_deref() == Some("Space") => {
            render_text_keycap(t("settings.controller_map.universal.space"), cx)
        }
        "key" => render_text_keycap(
            physical_key(b.key.as_deref().unwrap_or_default()).to_owned(),
            cx,
        ),
        "mouse.left" => render_text_keycap(
            t("settings.controller_map.steam_controller.paddle_mouse_left"),
            cx,
        ),
        "mouse.right" => render_text_keycap(
            t("settings.controller_map.steam_controller.paddle_mouse_right"),
            cx,
        ),
        "mouse.move" => {
            render_text_keycap(t("settings.controller_map.steam_controller.gyro_mouse"), cx)
        }
        _ => pad(&b.action, kind, cx),
    };
    group = group.child(target);
    if b.action == "mouse.move" {
        group = group.child(txt_xs(
            format!("{} px/s", b.speed_px_s.unwrap_or(800)),
            c.muted,
        ));
    } else if b.keys.is_some() || b.input.starts_with("trigger.") {
        let ratio = b
            .deadzone
            .as_ref()
            .or(b.threshold.as_ref())
            .and_then(|n| n.as_f64())
            .unwrap_or(if b.keys.is_some() { 0.3 } else { 0.2 });
        group = group.child(txt_xs(
            format!("{:.1}%", ratio * 100.).replace(".0%", "%"),
            c.muted,
        ));
    }
    group.into_any_element()
}

pub(in crate::controller_map) fn for_button(
    layout: &Layout,
    button: PadButton,
    kind: ControllerKind,
    cx: &App,
) -> AnyElement {
    let mut actions = layout
        .bindings
        .iter()
        .filter(|binding| match binding.input.as_str() {
            "stick.left" => button == PadButton::LeftStickClick,
            "stick.right" => button == PadButton::RightStickClick,
            "trigger.left" => button == PadButton::LeftTrigger,
            "trigger.right" => button == PadButton::RightTrigger,
            code => {
                code.strip_prefix("button.")
                    .and_then(PadButton::from_any_id)
                    == Some(button)
            }
        })
        .peekable();
    if actions.peek().is_some() {
        return wrap_row()
            .gap_3()
            .justify_center()
            .children(actions.map(|b| binding(b, kind, cx)))
            .into_any_element();
    }
    let label = kind.button_label(button);
    txt_xs(
        t_args(
            "settings.controller_map.games.row_default",
            &[("button", label)],
        ),
        UiColors::of(cx).fg,
    )
    .into_any_element()
}

pub(in crate::controller_map) fn preview(layout: &Layout, kind: ControllerKind, cx: &App) -> Div {
    wrap_row()
        .gap_x_4()
        .gap_y_2()
        .children(layout.bindings.iter().map(|b| binding(b, kind, cx)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn physical_keys_hide_protocol_prefix() {
        assert_eq!(physical_key("KeyW"), "W");
        assert_eq!(physical_key("Left"), "←");
        assert_eq!(physical_key("Enter"), "Enter");
    }
}
