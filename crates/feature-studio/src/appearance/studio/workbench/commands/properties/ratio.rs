use super::{Action, OptionButton};
pub(super) use irori_packs::share::studio::preview_math::aspect_label;

pub(in super::super) fn limit_button(upper: bool, limit: f32, unit: &str) -> OptionButton {
    let (key, sign) = if upper { ("+", "≤") } else { ("−", "≥") };
    let mut b = OptionButton::new(key, Action::ReadOnly, false);
    b.error = Some(format!("{sign} {limit}{unit}").into());
    b
}
