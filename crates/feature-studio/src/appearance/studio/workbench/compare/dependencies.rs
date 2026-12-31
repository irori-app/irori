//! A snapshot of the draft's external references. Inspect the live host state
//! only while expanded. No provider invocation, installation or permission change.
use super::*;
use crate::host::hooks::addons;
use crate::widgets::Destination;
use irori_packs::share::studio::editing::{
    DependencyEntry, DependencyKind as Kind, DependencyTarget, dependency_entries,
};

#[derive(Default)]
pub(super) struct Report(Vec<DependencyEntry>);

impl Report {
    pub(super) fn len(&self) -> usize {
        self.0.len()
    }
    pub(super) fn build(design: &Design) -> Self {
        Self(dependency_entries(design, crate::widgets::is_image_surface))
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
            let loc = match e.location_key {
                Some(key) if e.location.is_empty() => t(key).to_string(),
                Some(key) => format!("{} · {}", t(key), e.location),
                None => e.location.clone(),
            };
            let text = [scope, &e.value, &loc]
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
            if let Some(target) = &e.target {
                let target = match target {
                    DependencyTarget::Image(id) => Destination::Image(id.clone()),
                    DependencyTarget::Part(i, j) => Destination::Part(*i, *j),
                };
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
        assert!(matches!(
            collection.target,
            Some(DependencyTarget::Part(..))
        ));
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
