//! IDs are persisted in the existing image map. UI labels are descriptive only.
use super::*;
use irori_packs::scenes::templates::Templates;
use irori_packs::share::studio::widgets_edit::CatalogData;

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
    data: CatalogData,
}
impl Catalog {
    pub fn add(&mut self, book: &Templates) {
        self.data.add(book);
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
}
impl Editor {
    pub(super) fn image_spec(&self) -> irori_packs::desktop::ImageSpec {
        self.catalog
            .data
            .image_spec(&self.panel.desk.images, &self.image_slot)
    }
    pub(super) fn recipes(&self, cx: &Context<Self>) -> Div {
        let images = &self.panel.desk.images;
        let known = |id: &str| pictures::TARGETS.iter().any(|(k, _)| *k == id);
        let mut options = row();
        let keys = self.catalog.data.keys().chain(
            images
                .slots
                .keys()
                .filter(|id| !known(id) && !self.catalog.data.contains_key(id)),
        );
        let mut any = false;
        for id in keys {
            any = true;
            let mut title = if self.catalog.data.contains_key(id) {
                self.catalog
                    .data
                    .first_name(id)
                    .map_or_else(|| id.clone(), |n| format!("{n} · {id}"))
            } else {
                format!("{} · {id}", t("addons.studio.unlinked"))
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
        if let Some(slots) = self.catalog.data.slots(&self.image_slot) {
            let names: Vec<_> = slots
                .filter_map(|slot| {
                    pictures::TARGETS
                        .iter()
                        .find(|(id, _)| slot == *id)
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
            "../../../packs/examples/community.irori-icones/manifest.json"
        ))
        .unwrap();
        let book: Templates = serde_json::from_value(data["scenes"][LIB]["cards"].clone()).unwrap();
        let mut c = Catalog::default();
        c.add(&book);
        c.add(&book);
        assert_eq!(c.data.len(), book.definitions.len());
        assert!(c.data.contains_key("cinema"));
        assert!(c.data.has_any_slots());
    }
}
