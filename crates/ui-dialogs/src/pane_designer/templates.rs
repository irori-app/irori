//! Starter compositions are ordinary, editable widget documents.
use super::*;
type Template = &'static str;
const ALL: [(Template, &str); 10] = [
    ("Soft Console", include_str!("templates/soft-console.json")),
    ("Aurora", include_str!("templates/aurora.json")),
    ("Mono", include_str!("templates/mono.json")),
    ("Neon", include_str!("templates/neon.json")),
    ("Panorama", include_str!("templates/panorama.json")),
    ("Pulse", include_str!("templates/pulse.json")),
    ("Bento", include_str!("templates/bento.json")),
    ("Pocket", include_str!("templates/pocket.json")),
    ("Galeria", include_str!("templates/galeria.json")),
    ("Orbit", include_str!("templates/orbit.json")),
];

fn recipe(name: Template) -> Option<&'static str> {
    ALL.iter()
        .find(|(key, _)| *key == name)
        .map(|(_, doc)| *doc)
}

#[derive(Default)]
pub struct Templates {
    backup: Option<Snapshot>,
    chosen: Option<Template>,
}
impl Templates {
    pub fn select(&mut self, choice: Option<Template>, p: &mut Panel) {
        if let Some(t) = choice {
            let Some(panel) = recipe(t)
                .and_then(|doc| serde_json::from_str::<Panel>(doc).ok())
                .filter(Panel::valid)
            else {
                return;
            };
            self.backup.get_or_insert_with(|| p.snapshot());
            p.restore(panel.snapshot());
        } else if let Some(s) = self.backup.take() {
            p.restore(s);
        }
        self.chosen = choice;
    }
    pub fn chooser(
        &self,
        send: impl Fn(Option<Template>, &mut Window, &mut App) + Clone + 'static,
        cx: &App,
    ) -> Div {
        let mut bar = row();
        for (choice, _) in ALL {
            bar = bar.child(chip(
                format!("recipe-{choice:?}"),
                choice,
                self.chosen == Some(choice),
                Some(choice),
                send.clone(),
                cx,
            ));
        }
        if self.backup.is_some() {
            bar = bar.child(chip("restore-template", "↶", false, None, send, cx));
        }
        let selected = self.chosen.unwrap_or(ALL[0].0);
        bar.child(chip("copy-recipe", t("addons.shelf.prompt"), false, selected, |name, _, cx| {
            if let Some(doc) = recipe(name) {
                let prompt = format!("Edit this Irori Library panel. Return only JSON, without markdown. Preserve version, sources and unrequested properties. Cells use a six-column grid (0–17), spans 1–3. For console use columns 2–6 and banner_span 0–columns. Do not add paths, scripts, IDs or personal data.\n{doc}");
                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(prompt));
            }
        },cx))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn library_templates_are_portable_unique_and_reversible() {
        let mut p = Panel::default();
        p.tiles.push(Tile::new(Source::Text));
        p.tiles[0].parts[0].value = "Private".into();
        let start = p.clone();
        let mut state = Templates::default();
        let mut docs = BTreeSet::new();
        for (choice, _) in ALL {
            state.select(Some(choice), &mut p);
            assert!(p.valid());
            let doc = serde_json::to_string(&p).unwrap();
            assert!(!doc.contains("Private"));
            assert_eq!(serde_json::from_str::<Panel>(&doc).unwrap(), p);
            assert_eq!(state.chosen, Some(choice));
            assert!(docs.insert(doc));
        }
        state.select(None, &mut p);
        assert_eq!(p, start);
    }
}
