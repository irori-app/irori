//! IDs are persisted in the existing image map. UI labels are descriptive only.
use super::*;
use irori_packs::scenes::templates::{Slot, Templates};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default, Clone)]
pub enum Destination {
    #[default]
    Gallery,
    Image(String),
    Part(usize, usize),
}
#[derive(Default)]
pub struct Catalog {
    pub entry: Destination,
    pub art: Option<fn(Arc<gpui_kit::Image>) -> gpui_kit::ImageSource>,
    recipes: BTreeMap<String, Card>,
}
#[derive(Default)]
struct Card {
    names: BTreeSet<String>,
    slots: BTreeSet<&'static str>,
}
impl Catalog {
    pub fn add(&mut self, book: &Templates) {
        for (id, definition) in &book.definitions {
            let card = self.recipes.entry(id.clone()).or_default();
            if !definition.name.is_empty() && definition.name != *id {
                card.names.insert(definition.name.clone());
            }
            for (slot, binding) in &book.bindings {
                if &binding.use_id == id {
                    card.slots.insert(match slot {
                        Slot::Grid => "grid",
                        Slot::List => "list",
                        Slot::Shelf => "shelf",
                        Slot::Feature => "feature",
                        Slot::Details => "details",
                        Slot::Game => "game",
                    });
                }
            }
        }
    }
    pub(super) fn active(cx: &App) -> Self {
        let mut out = Self::default();
        for id in [LIB, "desktop.game"] {
            if let Some((doc, choice)) = crate::host::pack_theme::scene::desktop(id, cx)
                && choice.layout
                && let Some(book) = doc.cards.as_deref()
            {
                out.add(book);
            }
        }
        out
    }
    fn inherited(&self, id: &str) -> &'static str {
        self.recipes
            .get(id)
            .and_then(|card| card.slots.first().copied())
            .unwrap_or("")
    }
}
impl Editor {
    pub(super) fn image_spec(&self) -> irori_packs::desktop::ImageSpec {
        let images = &self.panel.desk.images;
        let key = &self.image_slot;
        if self.catalog.recipes.contains_key(key) {
            irori_packs::desktop::ImageSpec::for_slot(
                images,
                self.catalog.inherited(key),
                Some(key),
                None,
            )
        } else {
            irori_packs::desktop::ImageSpec::for_slot(images, key, None, None)
        }
    }
    pub(super) fn recipes(&self, cx: &Context<Self>) -> Div {
        let images = &self.panel.desk.images;
        let known = |id: &str| pictures::TARGETS.iter().any(|(k, _)| *k == id);
        let mut options = row();
        let keys = self.catalog.recipes.keys().chain(
            images
                .slots
                .keys()
                .filter(|id| !known(id) && !self.catalog.recipes.contains_key(*id)),
        );
        let mut any = false;
        for id in keys {
            any = true;
            let mut title = match self.catalog.recipes.get(id) {
                Some(card) => card
                    .names
                    .first()
                    .map_or_else(|| id.clone(), |n| format!("{n} · {id}")),
                None => format!("{} · {id}", t("addons.studio.unlinked")),
            };
            if images.slots.contains_key(id) {
                title.push_str(" •");
            }
            options = options.child(button(
                format!("recipe-{id}"),
                title,
                self.image_slot == *id,
                Edit::Slot(id.clone()),
                cx,
            ));
        }
        if !any {
            return div().h_0();
        }
        let mut group = v_flex()
            .gap_1()
            .child(label(t("addons.studio.recipes")))
            .child(options);
        if let Some(card) = self.catalog.recipes.get(&self.image_slot) {
            let names: Vec<_> = card
                .slots
                .iter()
                .filter_map(|slot| {
                    pictures::TARGETS
                        .iter()
                        .find(|(id, _)| slot == id)
                        .map(|(_, key)| t(key).to_string())
                })
                .collect();
            if !names.is_empty() {
                group = group.child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(names.join(" · ")),
                );
            }
        }
        group
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sample_catalog_has_descriptive_names_and_slot_bindings() {
        let data: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../packs/examples/community.irori-icones/manifest.json"
        ))
        .unwrap();
        let book: Templates = serde_json::from_value(data["scenes"][LIB]["cards"].clone()).unwrap();
        let mut c = Catalog::default();
        c.add(&book);
        c.add(&book);
        assert_eq!(c.recipes.len(), book.definitions.len());
        assert!(c.recipes.contains_key("cinema"));
        assert!(c.recipes.values().any(|v| !v.slots.is_empty()));
    }
}
