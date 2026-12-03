//! Choice list and slider serialization helpers for the settings form.

use irori_ui::i18n::{t, t_args};
use serde_json::Value;

use crate::registry::{self, ChoiceOption, CustomKind, FieldKind};

use super::ChoiceItem;

/// Select items of a choice field, labelled in the interface language.
pub(super) fn choice_items(options: &[ChoiceOption]) -> Vec<ChoiceItem> {
    options
        .iter()
        .map(|o| ChoiceItem::new(o.value.key(), o.label.text()))
        .collect()
}

/// "Hide nothing", every card a game may hide (never one showing a display:
/// the same rule the launch keeps, `gpu_hide::plan`), and the chosen card
/// even when it can't be hidden now, so the choice stays visible.
pub(super) fn hide_gpu_items(
    adapters: Option<&[irori_services::gpu_hide::Adapter]>,
    current: &str,
) -> Vec<ChoiceItem> {
    use irori_services::gpu_hide::{Plan, plan};
    let mut items = vec![ChoiceItem::new("", t("settings.hide_gpu.none"))];
    let all = adapters.unwrap_or_default();
    items.extend(
        all.iter()
            .filter(|a| matches!(plan(&a.instance_id, all), Plan::Hide(_)))
            .map(|a| ChoiceItem::new(a.instance_id.clone(), a.name.clone())),
    );
    if !current.is_empty() && !items.iter().any(|i| i.key.as_ref() == current) {
        let name = all
            .iter()
            .find(|a| a.instance_id.eq_ignore_ascii_case(current))
            .map_or(current, |a| a.name.as_str());
        let label = if adapters.is_some() {
            t_args("settings.hide_gpu.unavailable", &[("name", name)])
        } else {
            name.to_string().into()
        };
        items.push(ChoiceItem::new(current.to_string(), label));
    }
    items
}

/// A slider's value as stored: percentages are whole numbers, sizes are not.
pub(super) fn slider_json(path: &str, v: f32) -> Value {
    match registry::find(path).map(|f| f.kind) {
        Some(FieldKind::Custom(CustomKind::Percent)) => {
            Value::from(v.round().clamp(0., 100.) as u64)
        }
        _ => Value::from(v as f64),
    }
}
