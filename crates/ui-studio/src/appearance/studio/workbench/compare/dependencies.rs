//! A snapshot of the draft's external references. Inspect the live host state
//! only while expanded. No provider invocation, installation or permission change.
use super::*;
use crate::host::hooks::addons;
use crate::host::settings::widgets::{Filter, Source};
use crate::widgets::Destination;
use std::collections::BTreeSet;

#[derive(PartialEq, Eq)]
enum Kind {
    Collection,
    Badge,
    Section,
    Local,
    Recipe,
    Included,
}
struct Entry {
    kind: Kind,
    location: String,
    value: String,
    target: Option<Destination>,
}
#[derive(Default)]
pub(super) struct Report(Vec<Entry>);

impl Report {
    pub(super) fn len(&self) -> usize {
        self.0.len()
    }
    pub(super) fn build(design: &Design) -> Self {
        let mut report = Self::default();
        let mut recipes = BTreeSet::new();
        for (id, scene) in design.scenes.iter() {
            let Some(book) = &scene.cards else { continue };
            for (key, recipe) in &book.definitions {
                recipes.insert(key.as_str());
                if recipe.root.contains(scenes::templates::Field::Badge) {
                    report.0.push(Entry {
                        kind: Kind::Badge,
                        location: format!("{id} / {key}"),
                        value: recipe.provider.clone().unwrap_or_default(),
                        target: Some(Destination::Image(key.clone())),
                    });
                }
            }
            for (position, provider) in &book.sections {
                report.0.push(Entry {
                    kind: Kind::Section,
                    location: format!("{id} / {position}"),
                    value: provider.clone(),
                    target: None,
                });
            }
        }
        if let Some(panel) = design
            .scenes
            .get("desktop.library")
            .and_then(|doc| doc.widgets.as_deref())
        {
            for (i, tile) in panel.tiles.iter().enumerate() {
                for (j, part) in tile.parts.iter().enumerate() {
                    let place = format!(
                        "#{}.{} · {}",
                        i + 1,
                        j + 1,
                        if part.title.is_empty() {
                            tile.id.as_str()
                        } else {
                            &part.title
                        }
                    );
                    let target = Some(Destination::Part(i, j));
                    if part.source == Source::Extension {
                        report.0.push(Entry {
                            kind: Kind::Collection,
                            location: place.clone(),
                            value: part.value.clone(),
                            target: target.clone(),
                        });
                    }
                    if part.filter == Filter::Category
                        || part.source == Source::Media
                        || (matches!(part.source, Source::Picture | Source::Pin)
                            && !part.value.is_empty()
                            && !matches!(part.value.as_str(), "Tide" | "Summit" | "Dawn"))
                    {
                        // Local paths and game keys must never turn into shareable labels.
                        report.0.push(Entry {
                            kind: Kind::Local,
                            location: place.clone(),
                            value: String::new(),
                            target: target.clone(),
                        });
                    }
                    if part.binding.as_ref().is_some_and(|b| !b.png.is_empty()) {
                        report.0.push(Entry {
                            kind: Kind::Included,
                            location: place,
                            value: "PNG".into(),
                            target,
                        });
                    }
                }
            }
            for id in panel.desk.images.slots.keys() {
                if !crate::widgets::is_image_surface(id) {
                    let key = if recipes.contains(id.as_str()) {
                        "addons.studio.recipes"
                    } else {
                        "addons.studio.unlinked"
                    };
                    report.0.push(Entry {
                        kind: Kind::Recipe,
                        location: t(key).to_string(),
                        value: id.clone(),
                        target: Some(Destination::Image(id.clone())),
                    });
                }
            }
            if let Some(kit) = &panel.desk.kit {
                for (node, id) in &kit.components {
                    let location = if recipes.contains(id.as_str()) {
                        node.clone()
                    } else {
                        format!("{} · {node}", t("addons.studio.unlinked"))
                    };
                    report.0.push(Entry {
                        kind: Kind::Recipe,
                        location,
                        value: id.clone(),
                        target: recipes
                            .contains(id.as_str())
                            .then(|| Destination::Image(id.clone())),
                    });
                }
            }
        }
        for f in &design.files {
            report.0.push(Entry {
                kind: Kind::Included,
                location: f.kind().path().into(),
                value: format!("{} · {} · {} B", f.credit(), f.license(), f.size()),
                target: None,
            });
        }
        report
    }

    pub(super) fn view(&self, cx: &Context<Sheet>) -> gpui_kit::Div {
        let mut body = v_flex()
            .gap_1()
            .w_full()
            .p_2()
            .rounded_lg()
            .bg(cx.theme().secondary.opacity(0.35));
        let mut enabled = Vec::new();
        if cx.try_global::<crate::host::state::AppState>().is_some() {
            let b = crate::host::backend(cx);
            if !b.ext_host.is_suppressed() {
                enabled = b
                    .ext_host
                    .enabled_extensions_with(&b.settings.app().enabled_extensions);
                enabled.retain(|id| !b.ext_host.is_auto_disabled(id));
            }
        }
        let collections = addons::ext_collections_with_rev(cx).1;
        if self.0.is_empty() {
            return body.child(muted(cx, t("addons.scene.none")));
        }
        for (index, e) in self.0.iter().enumerate() {
            let status = match e.kind {
                Kind::Collection if collections.iter().any(|c| c.key == e.value) => {
                    "addons.studio.reported"
                }
                Kind::Collection => "addons.studio.unreported",
                Kind::Badge | Kind::Section if e.value.is_empty() => "addons.scene.origin.auto",
                Kind::Badge | Kind::Section if enabled.contains(&e.value) => {
                    "addons.studio.configured"
                }
                Kind::Badge | Kind::Section => "addons.studio.inactive",
                Kind::Local => "addons.studio.profile_data",
                Kind::Included => "addons.studio.bundled",
                Kind::Recipe => "settings.media.images",
            };
            let scope = match e.kind {
                Kind::Badge => "game_card_badge",
                Kind::Section => "game_page_section",
                Kind::Collection => "collection.filter",
                _ => "",
            };
            let text = [scope, &e.value, &e.location]
                .into_iter()
                .filter(|v| !v.is_empty())
                .collect::<Vec<_>>()
                .join(" · ");
            let mut row = h_flex().w_full().gap_2().flex_wrap().child(
                v_flex()
                    .flex_1()
                    .min_w(rems(12.))
                    .child(div().text_sm().whitespace_normal().child(text))
                    .child(muted(cx, t(status))),
            );
            if let Some(target) = e.target.clone() {
                let owner = cx.entity();
                let title = if matches!(target, Destination::Image(_)) {
                    "settings.media.images"
                } else {
                    "ui.studio.widgets"
                };
                let id = SharedString::from(format!("review-link-{index}"));
                let mut btn = CapsuleBtn::outline("review-target", t(title));
                btn.id = id.clone().into();
                btn.debug_id = Some(id);
                row =
                    row.child(btn.on_press(move |_, w, cx| {
                        Sheet::widget_target(&owner, target.clone(), w, cx)
                    }));
            }
            body = body.child(row);
        }
        body.child(muted(cx, t("addons.studio.dependency_note")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reports_provider_and_collection_without_embedding_local_game_data() {
        let mut d = Design::template().unwrap();
        let fixture: serde_json::Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../packs/examples/community.irori-horizonte/manifest.json"
        )))
        .unwrap();
        d.scenes = serde_json::from_value(fixture["scenes"].clone()).unwrap();
        let report = Report::build(&d);
        let collection = report
            .0
            .iter()
            .find(|e| e.kind == Kind::Collection)
            .unwrap();
        assert_eq!(collection.value, "example.pulso:weekly");
        assert!(matches!(collection.target, Some(Destination::Part(..))));
        assert!(
            report
                .0
                .iter()
                .any(|e| e.kind == Kind::Badge && e.value == "example.badge")
        );
        assert!(
            report
                .0
                .iter()
                .filter(|e| e.kind == Kind::Local)
                .all(|e| e.value.is_empty())
        );
    }
}
