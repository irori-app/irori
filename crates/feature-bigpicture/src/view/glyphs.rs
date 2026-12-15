//! Controller button glyphs and keyboard keycaps shared by chrome and drawers.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _};
use gpui_kit::{AnyElement, App, Hsla, IntoElement, ParentElement as _, Styled as _, div, rems};
use irori_ui::style::{ICON_CONTRAST, TEXT_CONTRAST, legible};

use super::Colors;
use crate::gamepad::{self, ControllerKind, GamepadInput};

/// The family of the controller in hand, `None` for the keyboard.
pub(crate) fn active_kind(cx: &App) -> Option<ControllerKind> {
    gamepad::model(cx).and_then(|m| m.read(cx).active_kind())
}

/// A button as printed on the controller of `kind`, or a key without one.
pub(crate) fn glyph(
    input: GamepadInput,
    kind: Option<ControllerKind>,
    c: Colors,
    cx: &App,
) -> AnyElement {
    let size = rems(1.75);
    let Some(kind) = kind else {
        return keycap(input, c);
    };
    let button = gamepad::bindings::current().button_for(input, kind);
    let face = matches!(
        button,
        Some(
            gamepad::PadButton::South
                | gamepad::PadButton::East
                | gamepad::PadButton::West
                | gamepad::PadButton::North
        )
    );
    if !face {
        return match input {
            GamepadInput::Left | GamepadInput::Right | GamepadInput::Up | GamepadInput::Down => {
                arrow(input, c)
            }
            _ => {
                let playstation = matches!(
                    kind,
                    ControllerKind::PlayStation4 | ControllerKind::PlayStation5
                );
                let label = if button == Some(gamepad::PadButton::Start)
                    && !playstation
                    && kind != ControllerKind::Nintendo
                {
                    "Start"
                } else {
                    kind.glyph(input)
                };
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .justify_center()
                    .h(rems(1.5))
                    .min_w(rems(2.25))
                    .px_1p5()
                    .rounded(c.radius)
                    .bg(c.foreground.opacity(0.14))
                    .text_xs()
                    .font_bold()
                    .text_color(c.foreground)
                    .child(label)
                    .into_any_element()
            }
        };
    }
    let playstation = matches!(
        kind,
        ControllerKind::PlayStation4 | ControllerKind::PlayStation5
    );
    let colour = face_colour(input, kind, c);
    let on = c.foreground.opacity(0.14);
    let (fill, text) = match colour {
        Some(colour) if playstation => (on, legible(colour, &[c.background], ICON_CONTRAST, cx)),
        Some(colour) => (colour, legible(c.background, &[colour], TEXT_CONTRAST, cx)),
        None => (c.foreground.opacity(0.85), c.background),
    };
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .size(size)
        .rounded_full()
        .bg(fill)
        .text_sm()
        .font_extrabold()
        .text_color(text)
        .child(kind.glyph(input))
        .into_any_element()
}

/// Colour of a face button, `None` for Nintendo's plain ones.
fn face_colour(input: GamepadInput, kind: ControllerKind, c: Colors) -> Option<Hsla> {
    if kind == ControllerKind::Nintendo {
        return None;
    }
    let playstation = matches!(
        kind,
        ControllerKind::PlayStation4 | ControllerKind::PlayStation5
    );
    use crate::gamepad::PadButton;
    Some(
        match gamepad::bindings::current().button_for(input, kind)? {
            PadButton::South if playstation => c.blue,
            PadButton::West if playstation => c.magenta,
            PadButton::North if playstation => c.green,
            PadButton::South => c.green,
            PadButton::East => c.red,
            PadButton::West => c.blue,
            PadButton::North => c.yellow,
            _ => return None,
        },
    )
}

fn arrow(input: GamepadInput, c: Colors) -> AnyElement {
    let icon = match input {
        GamepadInput::Left => IconName::ChevronLeft,
        GamepadInput::Right => IconName::ChevronRight,
        GamepadInput::Up => IconName::ChevronUp,
        _ => IconName::ChevronDown,
    };
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .size(rems(1.5))
        .rounded(c.radius)
        .bg(c.foreground.opacity(0.14))
        .text_color(c.foreground)
        .child(Icon::new(icon).small())
        .into_any_element()
}

/// A keyboard key for `input` (the keys bound in [`crate::bind_keys`]).
fn keycap(input: GamepadInput, c: Colors) -> AnyElement {
    let label = match input {
        GamepadInput::Confirm => "Enter",
        GamepadInput::Back => "Esc",
        GamepadInput::Alt => "Space",
        GamepadInput::Search => "/",
        GamepadInput::Menu => "M",
        GamepadInput::PrevPage => "PgUp",
        GamepadInput::NextPage => "PgDn",
        GamepadInput::PrevTrigger => "[",
        GamepadInput::NextTrigger => "]",
        GamepadInput::Guide => "Guide",
        _ => return arrow(input, c),
    };
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .h(rems(1.5))
        .min_w(rems(1.75))
        .px_1p5()
        .rounded(c.radius)
        .border_1()
        .border_color(c.foreground.opacity(0.3))
        .bg(c.foreground.opacity(0.1))
        .text_xs()
        .font_bold()
        .text_color(c.foreground)
        .child(label)
        .into_any_element()
}
