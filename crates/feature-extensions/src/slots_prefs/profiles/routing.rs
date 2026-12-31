//! Rules are edited in the same private copy as names and appearance.
use super::*;
use crate::slots_prefs::routing::Mode;
use irori_settings_schema::settings::Density;

impl Dialog {
    pub(super) fn manage(&mut self, action: &str, value: &str) {
        let old = self.list.selected().name.clone();
        self.list.change(action, value);
        if action == "rename" {
            let new = &self.list.selected().name;
            for name in self.routes.values_mut().filter(|name| **name == old) {
                name.clone_from(new);
            }
        } else if action == "delete" {
            self.routes.retain(|_, name| *name != old);
        }
        self.expanded = None;
    }

    pub(super) fn profile_actions(&self, cx: &Context<Self>) -> AnyElement {
        let mut line = h_flex().w_full().gap_1().flex_wrap();
        let selected = self
            .list
            .selected
            .map(|_| self.list.selected().name.clone());
        if selected.is_some() {
            line = line.child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(t("addons.mix.automatic")),
            );
        }
        for mode in Mode::ALL {
            let key = mode.route_id();
            let title = t(mode.label_key());
            let target = self.routes.get(key);
            let active = target.is_some() && target == selected.as_ref();
            let label = if selected.is_some() {
                target
                    .filter(|_| !active)
                    .map_or_else(|| title.clone(), |p| format!("{title} → {p}").into())
            } else {
                if mode == Mode::Dock
                    || self.list.entries.len() >= MAX_THEME_PROFILES
                    || !self.list.can_name(&title, None)
                {
                    continue;
                }
                format!("+ {title}").into()
            };
            let id = format!("mix-mode-{key}");
            let mut btn = CapsuleBtn::new(
                ElementId::Name(id.clone().into()),
                if active {
                    CapsuleBtnVariant::Primary
                } else {
                    CapsuleBtnVariant::Outline
                },
            );
            btn.label = Some(label);
            btn.toggled = Some(active);
            let owner = cx.entity();
            line = line.child(btn.md().debug(id).off(self.busy).on_press(move |_, _, cx| {
                owner.update(cx, |ed, cx| {
                    if let Some(i) = ed.list.selected {
                        let name = ed.list.entries[i].name.clone();
                        if ed.routes.get(key) == Some(&name) {
                            ed.routes.remove(key);
                        } else {
                            ed.routes.insert(key.into(), name);
                        }
                    } else {
                        ed.manage("new", &title);
                        if let Some(i) = ed.list.selected {
                            ed.list.entries[i].density = match mode {
                                Mode::Desk => Density::Comfortable,
                                Mode::Portable => Density::Compact,
                                Mode::Couch | Mode::Dock => Density::Spacious,
                            };
                        }
                    }
                    cx.notify();
                });
            }));
        }
        line.into_any_element()
    }
}
