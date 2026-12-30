//! Compare the saved copy to the unchanged appearance at dialog entry.
use super::*;
use crate::scene_controls::density;
use irori_settings_schema::settings::PackSlotsPrefs;

impl Dialog {
    fn source(&self, slot: PackSlotKind, s: &PackSlotsPrefs) -> String {
        let fallback = t("settings.addons.slots.default_option");
        match slot.effective(s) {
            None => fallback.to_string(),
            Some(id) => match self.packs.get(id) {
                Some((title, flags)) if flags.supports_slot(slot) => {
                    if slot.is_inherited(s) {
                        let owner = if slot.part_index().is_some() {
                            PackSlotKind::Desktop
                        } else {
                            PackSlotKind::Primary
                        };
                        format!("{} · {title}", slot_label(owner))
                    } else {
                        title.clone()
                    }
                }
                _ if slot.is_inherited(s) => fallback.to_string(),
                _ => format!("{id} · {} → {fallback}", t("addons.mix.missing")),
            },
        }
    }

    pub(super) fn selection(&self, cx: &App) -> AnyElement {
        let current = &self.list.current;
        let selected = self.list.selected();
        let mut summary = v_flex()
            .gap_1()
            .w_full()
            .rounded_lg()
            .p_3()
            .bg(cx.theme().secondary);
        let mut rows = Vec::new();
        if current.density != selected.density {
            rows.push((
                t("settings.field.ui_density.label"),
                format!(
                    "{} → {}",
                    density(current.density),
                    density(selected.density)
                ),
            ));
        }
        let changes = [
            (
                current.theme != selected.theme || current.theme_name != selected.theme_name,
                "settings.field.ui_theme.label",
            ),
            (
                current.accent != selected.accent,
                "settings.field.ui_accent_color.label",
            ),
            (
                current.corners != selected.corners
                    || current.fit != selected.fit
                    || current.shape != selected.shape
                    || current.hover != selected.hover,
                "settings.media.covers",
            ),
            (
                current.layout != selected.layout || current.scenes != selected.scenes,
                "settings.hud.tab.layout",
            ),
            (
                current.screen_layout != selected.screen_layout
                    || current.screen_theme != selected.screen_theme
                    || current.screen_accent != selected.screen_accent
                    || current.screen_shelves != selected.screen_shelves,
                "settings.addons.slot.bigpicture",
            ),
            (
                current.slots.theme_overrides != selected.slots.theme_overrides,
                "bigpicture.page.options",
            ),
        ];
        let changed = changes
            .into_iter()
            .filter(|(diff, _)| *diff)
            .map(|(_, key)| t(key).to_string())
            .collect::<Vec<_>>();
        if !changed.is_empty() {
            summary = summary.child(div().text_sm().child(format!(
                "{} → {} · {}",
                current.name,
                selected.name,
                changed.join(" · ")
            )));
        }
        for slot in PackSlotKind::ALL {
            let from = self.source(slot, &current.slots);
            let to = self.source(slot, &selected.slots);
            let label = if from == to {
                to
            } else {
                format!("{from} → {to}")
            };
            rows.push((slot_label(slot), label));
        }
        for (title, label) in rows {
            summary = summary.child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(title),
                    )
                    .child(div().min_w_0().text_sm().whitespace_normal().child(label)),
            );
        }
        summary.into_any_element()
    }
}
