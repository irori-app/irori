//! Local opt-ins per destination. An empty map preserves the look of an
//! existing profile. Copy-on-write keeps ordinary UiPrefs snapshots small.
use super::*;
use std::collections::BTreeMap;
use std::sync::Arc;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SceneChoice {
    pub layout: bool,
    pub motion: bool,
    pub variant: Option<String>,
    pub cover_right: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filter_label: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub caption: Option<CoverCaption>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub row_size: Option<ListRowSize>,
    pub intensity: Option<u8>,
    pub density: Option<Density>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct SceneChoices(Arc<BTreeMap<String, SceneChoice>>);

fn valid(id: &str) -> bool {
    (1..=80).contains(&id.len())
        && !id.contains("..")
        && id
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'.' | b'-'))
}

impl SceneChoices {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn get(&self, id: &str) -> Option<&SceneChoice> {
        self.0.get(id)
    }

    pub fn update(&mut self, id: &str, edit: impl FnOnce(&mut SceneChoice)) {
        if !valid(id) || (self.0.len() >= 64 && !self.0.contains_key(id)) {
            return;
        }
        let mut choice = self.get(id).cloned().unwrap_or_default();
        edit(&mut choice);
        choice.intensity = choice.intensity.filter(|v| *v <= 100);
        choice.variant = choice.variant.filter(|v| valid(v));
        if choice == SceneChoice::default() {
            Arc::make_mut(&mut self.0).remove(id);
        } else {
            Arc::make_mut(&mut self.0).insert(id.to_owned(), choice);
        }
    }
}

impl<'de> Deserialize<'de> for SceneChoices {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(d)?;
        let mut choices = Self::default();
        if let Some(values) = value.as_object() {
            for (id, value) in values.iter().take(64) {
                if let Ok(choice) = SceneChoice::deserialize(value) {
                    choices.update(id, |c| *c = choice);
                }
            }
        }
        Ok(choices)
    }
}

#[cfg(test)]
mod tests;
