//! All edits stay in the profile list until Apply. Current is a read-only
//! snapshot for comparison and for optimistic conflict detection.
use super::*;
use crate::scene_controls::label;
use gpui_kit::assets::IconName;
use irori_ui::theme_registry::screens;

impl Dialog {
    pub(super) fn review_scenes(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let profile = self.list.selected();
        let mut tabs = h_flex().w_full().flex_wrap().gap_1();
        let mut rows = Vec::new();
        let mut any = false;
        for surface in screens(cx)?.editable() {
            let id = surface.id;
            if self.expanded.is_some_and(|expanded| expanded != id) {
                continue;
            }
            let support = self.offers.support(&profile.slots, id);
            let saved = profile.scenes.get(id);
            if !support.show_control(saved) && self.expanded != Some(id) {
                continue;
            }
            any = true;
            let active = match saved.map(|c| (c.layout, c.motion)) {
                Some((true, true)) => {
                    format!("{} + {}", t("addons.studio.flow"), t("addons.scene.motion"))
                }
                Some((true, false)) => t("addons.studio.flow").to_string(),
                Some((false, true)) => t("addons.scene.motion").to_string(),
                _ => t("settings.addons.status.disabled").to_string(),
            };
            let name: SharedString = format!("{} · {active}", label(surface)).into();
            let index = self.list.selected;
            if index.is_none() && self.list.alternate.is_none() {
                tabs = tabs.child(div().text_sm().w_full().child(name));
                continue;
            };
            let expanded = self.expanded == Some(id);
            let selector = format!("mix-scene-{id}");
            let owner = cx.entity().downgrade();
            let toggle = owner.clone();
            let mut tab = CapsuleBtn::new(
                ElementId::Name(selector.clone().into()),
                if expanded {
                    CapsuleBtnVariant::Primary
                } else {
                    CapsuleBtnVariant::Outline
                },
            );
            tab.icon = Some(if expanded {
                IconName::ChevronUp
            } else {
                IconName::ChevronDown
            });
            tab.label = Some(name.clone());
            tab.toggled = Some(expanded);
            tabs = tabs.child(
                tab.md()
                    .debug(selector)
                    .off(self.busy)
                    .tip_a11y(name)
                    .on_press(move |_, _, cx| {
                        let Some(dialog) = toggle.upgrade() else {
                            return;
                        };
                        dialog.update(cx, |d, cx| {
                            if !d.busy && d.list.selected == index {
                                d.expanded = if expanded { None } else { Some(id) };
                                cx.notify();
                            }
                        });
                    }),
            );
            if !expanded || !support.show_control(saved) {
                continue;
            }
            if saved.is_some_and(|v| v.motion)
                && (cx.reduce_motion() || irori_ui::style::reduce_motion(cx))
            {
                rows.push(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(format!(
                            "{} · {}",
                            t("settings.field.ui_reduce_motion.label"),
                            t("settings.common.on")
                        ))
                        .into_any_element(),
                );
            }
            support.rows(
                &mut rows,
                surface,
                saved,
                true,
                Rc::new(move |change, _, cx| {
                    let Some(dialog) = owner.upgrade() else {
                        return;
                    };
                    dialog.update(cx, |d, cx| {
                        if !d.busy
                            && d.list.selected == index
                            && d.expanded == Some(id)
                            && let Some(p) = match index {
                                Some(i) => d.list.entries.get_mut(i),
                                None => d.list.alternate.as_mut(),
                            }
                        {
                            p.scenes.update(id, |v| change.apply_choice(v));
                            cx.notify();
                        }
                    });
                }),
            );
        }
        any.then(|| {
            v_flex()
                .w_full()
                .gap_2()
                .child(tabs)
                .children(rows)
                .into_any_element()
        })
    }
}
