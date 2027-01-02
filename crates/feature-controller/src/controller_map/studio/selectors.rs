//! The same choices drive controller stepping and the mouse menu. Materialize
//! labels only on demand, especially for large libraries.
use super::view::{label, platform};
use super::*;

impl Studio {
    fn choices(&self, item: Item, kind: ControllerKind, cx: &App) -> (usize, Vec<SharedString>) {
        let draft = &self.draft;
        let make = |values: Vec<String>, current: &str| {
            let i = values.iter().position(|v| v == current).unwrap_or(0);
            (i, values.iter().map(|v| label(v, kind)).collect())
        };
        match item {
            Item::Profile => {
                let mut choices = vec![(
                    String::new(),
                    t("settings.controller_map.games.profile_new"),
                )];
                choices.extend(layout_choices(&ButtonMapPanel::prefs(cx).universal, false));
                let index = choices
                    .iter()
                    .position(|(id, _)| id == &draft.base.id)
                    .unwrap_or(0);
                (index, choices.into_iter().map(|(_, s)| s).collect())
            }
            Item::Source => make(self.inputs(), &draft.input),
            Item::Action => make(draft.actions(), draft.selected().map_or("", |b| &b.action)),
            Item::Key(slot) => {
                let Some(binding) = draft.selected() else {
                    return (0, Vec::new());
                };
                let choices = draft::key_choices(binding, slot);
                let value = binding
                    .keys
                    .as_ref()
                    .and_then(|ks| ks.get(slot))
                    .or(binding.key.as_ref());
                let i = choices
                    .iter()
                    .position(|v| Some(*v) == value.map(|s| s.as_str()))
                    .unwrap_or(0);
                (i, choices.iter().map(|k| label(k, kind)).collect())
            }
            Item::Platform => (self.destination, (0..4).map(platform).collect()),
            Item::Device => {
                let targets = &self.devices.targets;
                let mut names = Vec::new();
                if self.device.is_none() {
                    names.push(t("game.common.select"));
                }
                names.extend(
                    targets
                        .iter()
                        .map(|(id, name)| universal::device_name(targets, id, name)),
                );
                (self.device.unwrap_or(0), names)
            }
            Item::Game => {
                let Some(data) = &self.library else {
                    return (0, Vec::new());
                };
                let index = self.game_index();
                let mut rows = Vec::new();
                if index.is_none() {
                    rows.push(t("game.common.select"));
                }
                // Pages keep the menu bounded. Shoulder triggers jump across pages.
                let offset = index.unwrap_or(0).saturating_sub(20);
                rows.extend(
                    data.games
                        .iter()
                        .skip(offset)
                        .take(44)
                        .map(|(id, title)| format!("{title} · {}", id.runner).into()),
                );
                (index.unwrap_or(0) - offset, rows)
            }
            _ => (0, Vec::new()),
        }
    }

    pub(super) fn selector(
        &self,
        item: Item,
        value: SharedString,
        kind: ControllerKind,
        cx: &Context<ButtonMapPanel>,
    ) -> Div {
        let id = format!("studio-{item:?}");
        let arrows = matches!(item, Item::Adjustment | Item::Share);
        let arrow = |delta: i32| {
            let (icon, key) = if delta < 0 {
                (IconName::ChevronLeft, "settings.logs.source.app_previous")
            } else {
                (IconName::ChevronRight, "settings.controller_map.job.next")
            };
            Button::new(ElementId::Name(format!("studio-{item:?}-{delta}").into()))
                .small()
                .ghost()
                .icon(icon)
                .tooltip(t(key))
                .accessibility_label(t(key))
                .on_click(cx.listener(move |panel, _, w, cx| {
                    if let Some(s) = &mut panel.studio {
                        s.apply(item, delta, w, cx);
                    }
                    cx.notify();
                }))
        };
        let center = Button::new(ElementId::Name(id.clone().into()))
            .debug_selector(move || id.clone())
            .small()
            .rounded(CAPSULE_RADIUS)
            .label(value.clone())
            .when(!arrows && !matches!(item, Item::Key(_)), |b| {
                b.icon(IconName::ChevronDown)
            })
            .tooltip(value)
            .min_w_0()
            .max_w(rems(17.))
            .min_h(rems(2.))
            .ghost();
        let center = if matches!(item, Item::Adjustment | Item::Share) {
            center
                .on_click(cx.listener(move |panel, _, w, cx| {
                    if let Some(s) = &mut panel.studio {
                        s.apply(item, i32::from(item == Item::Adjustment), w, cx)
                    }
                    cx.notify();
                }))
                .into_any_element()
        } else {
            let weak = cx.entity().downgrade();
            center
                .dropdown_menu(move |mut menu, _, cx| {
                    let Some(view) = weak.upgrade() else {
                        return menu;
                    };
                    let Some(s) = &view.read(cx).studio else {
                        return menu;
                    };
                    let (current, choices) = s.choices(item, kind, cx);
                    menu = menu.scrollable(true);
                    for (i, name) in choices.into_iter().enumerate() {
                        let target = weak.clone();
                        menu = menu.item(PopupMenuItem::new(name).checked(current == i).on_click(
                            move |_, w, cx| {
                                target
                                    .update(cx, |p, cx| {
                                        if let Some(s) = &mut p.studio
                                            && current != i
                                        {
                                            s.apply(item, i as i32 - current as i32, w, cx);
                                            cx.notify();
                                        }
                                    })
                                    .ok();
                            },
                        ));
                    }
                    menu
                })
                .into_any_element()
        };
        row()
            .min_w_0()
            .rounded_full()
            .bg(UiColors::of(cx).muted_bg.opacity(0.65))
            .when(arrows, |r| r.child(arrow(-1)))
            .child(center)
            .when(arrows, |r| r.child(arrow(1)))
    }
}
