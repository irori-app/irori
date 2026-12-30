//! Instance overrides are sparse. Unbinding or resetting an instance leaves
//! the definition and other destinations unchanged.
use super::*;
use scenes::templates::{self, Param, Slot, Templates, Values};
use std::sync::OnceLock;

fn starters() -> &'static [Templates; 3] {
    static DATA: OnceLock<[Templates; 3]> = OnceLock::new();
    DATA.get_or_init(|| {
        [
            include_str!("../../../../cards/arquivo.json"),
            include_str!("../../../../cards/cinema.json"),
            include_str!("../../../../cards/painel.json"),
        ]
        .map(|s| serde_json::from_str(s).unwrap_or_default())
    })
}
impl Inspector<'_> {
    pub(super) fn templates(&self, rows: &mut Vec<Row>, kind: Kind) {
        if !matches!(self.surface.id, "desktop.library" | "desktop.game") {
            return;
        }
        let Some(slot) = templates::slot(kind, self.displayed) else {
            return;
        };
        let current = self.scene.cards.as_deref();
        let empty = Templates::default();
        let book = current.unwrap_or(&empty);
        let active = book.bindings.get(&slot);
        let mut native = book.clone();
        native.bindings.remove(&slot);
        let mut restore = self.op(
            t("settings.addons.slots.default_option"),
            Edit::Cards(current.map(|_| Arc::new(native))),
        );
        restore.active = active.is_none();
        let mut choices = vec![restore];
        for card in starters() {
            let Some((id, def)) = card.definitions.first_key_value() else {
                continue;
            };
            if book.definitions.contains_key(id) {
                continue;
            }
            if let Ok((mut next, key)) =
                exchange::merge(book.clone(), card.clone(), self.surface.id)
            {
                next.bind(slot, &key);
                choices.push(self.op(def.name.clone(), Edit::Cards(Some(Arc::new(next)))));
            }
        }
        for (key, r) in &book.definitions {
            let mut next = book.clone();
            next.bind(slot, key);
            let mut btn = self.op(
                format!("{} · v{} · {}", r.name, r.version, key),
                Edit::Cards(Some(Arc::new(next))),
            );
            btn.active = active.is_some_and(|b| b.use_id == *key);
            if btn.active {
                btn.action = Action::ReadOnly
            }
            choices.push(btn);
        }
        for chunk in choices.chunks(3) {
            rows.push(Section::Finish.row(chunk.to_vec()));
        }
        let mut tools = vec![OptionButton::new(
            format!("{} · .irori-card", t("library.categories.import")),
            Action::ImportCard,
            false,
        )];
        if let Some(binding) = active {
            tools.push(OptionButton::new(
                t("library.categories.export"),
                Action::ExportCard(binding.use_id.clone()),
                false,
            ));
            self.controls_for(book, slot, rows);
        }
        rows.push(Section::Finish.row(tools));
    }

    fn controls_for(&self, book: &Templates, slot: Slot, rows: &mut Vec<Row>) {
        let Some((r, v)) = book.resolve(slot) else {
            return;
        };
        let change = |title: SharedString, values: Values, active: bool| {
            let mut next = book.clone();
            if let Some(binding) = next.bindings.get_mut(&slot) {
                binding.values = values;
            }
            let mut btn = self.op(title, Edit::Cards(Some(Arc::new(next))));
            btn.active = active;
            btn
        };
        let initial = book.bindings[&slot].values;
        let mut controls = Vec::new();
        for param in &r.controls {
            let mut values = initial;
            let (title, on) = match param {
                Param::Badges => {
                    let on = v.badges.unwrap_or(true);
                    values.badges = Some(!on);
                    (label(Kind::Badges), on)
                }
                Param::Accent => {
                    let on = v.accent.unwrap_or(true);
                    values.accent = Some(!on);
                    (t("bigpicture.editor.accent"), on)
                }
                Param::Reverse => {
                    let on = v.reverse.unwrap_or(false);
                    values.reverse = Some(!on);
                    (format!("← {} →", label(Kind::Cover)).into(), on)
                }
                Param::Gap => {
                    let gap = v.gap.unwrap_or(0.25);
                    let step = |delta: f32| {
                        change(
                            format!(
                                "{} {} · {:.2} rem",
                                if delta > 0. { "+" } else { "−" },
                                t("settings.hud.layout.spacing_label"),
                                gap
                            )
                            .into(),
                            Values {
                                gap: Some((gap + delta).clamp(0., 2.)),
                                ..initial
                            },
                            false,
                        )
                    };
                    rows.push(Section::Finish.row(vec![step(-0.125), step(0.125)]));
                    continue;
                }
            };
            controls.push(change(title, values, on));
        }
        if initial != Values::default() {
            controls.push(change(
                t("settings.addons.action.reset"),
                Values::default(),
                false,
            ));
        }
        if !controls.is_empty() {
            rows.push(Section::Finish.row(controls));
        }
    }
}
