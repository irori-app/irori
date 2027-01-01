//! Choosing a package or a resource changes only a private copy. Even a
//! complete set keeps the two per-screen opt-ins under the user's control.
use super::*;
use irori_packs::composition::PackSlotKind as Slot;
use irori_settings_schema::settings::PackSlotsPrefs;

pub(super) fn set(look: &mut ThemeProfile, id: &str, flags: &PackAssetFlags, one: Option<Slot>) {
    let builtin = id == PackSlotsPrefs::BUILTIN;
    if let Some(slot) = one {
        if builtin || flags.supports_slot(slot) {
            slot.set(&mut look.slots, Some(id.into()));
            if !builtin {
                match slot {
                    Slot::Font => look.layout.font = true,
                    Slot::Artwork => look.layout.wallpaper = true,
                    _ => {}
                }
            }
        }
        return;
    }
    // A stand-alone font, background or animation is not a palette.
    // Only the literal Desktop button should replace that entire source.
    if !builtin && flags.parts_only && look.slots.effective_desktop_pack().is_some() {
        for slot in Slot::PARTS
            .into_iter()
            .chain([Slot::Icon, Slot::Glyph, Slot::Sound])
        {
            if flags.supports_slot(slot) {
                set(look, id, flags, Some(slot));
            }
        }
        return;
    }
    // Pin existing inherited resources when the new pack cannot replace them.
    let entry = look.slots.clone();
    for slot in Slot::ALL.into_iter().skip(1) {
        if builtin || flags.supports_slot(slot) {
            slot.set(&mut look.slots, None);
        } else if slot.explicit(&look.slots).is_none() {
            if slot.part_index().is_some()
                && (entry.effective_desktop_pack().is_none() || !flags.has_desktop_theme)
            {
                continue;
            }
            let previous = slot
                .effective(&entry)
                .unwrap_or(PackSlotsPrefs::BUILTIN)
                .to_owned();
            slot.set(&mut look.slots, Some(previous));
        }
    }
    look.slots.primary_pack = (!builtin).then(|| id.into());
    if flags.has_fonts {
        look.layout.font = true;
    }
    if flags.has_wallpaper {
        look.layout.wallpaper = true;
    }
}

impl Dialog {
    pub(super) fn mix(&mut self) {
        if self.list.alternate.is_none() {
            let mut copy = self.list.selected().clone();
            copy.name = t("settings.preview.show").to_string();
            self.list.try_on(copy);
        }
        self.mixing = Some(
            self.packs
                .keys()
                .next()
                .cloned()
                .unwrap_or_else(|| PackSlotsPrefs::BUILTIN.into()),
        );
        self.expanded = None;
    }

    pub(super) fn mixer(&self, id: &str, cx: &Context<Self>) -> AnyElement {
        let mut menu = h_flex().w_full().flex_wrap().gap_1();
        let builtin = PackSlotsPrefs::BUILTIN;
        let fallback = t("settings.addons.slots.default_option").to_string();
        for (key, name) in std::iter::once((builtin, &fallback))
            .chain(self.packs.iter().map(|(k, (name, _))| (k.as_str(), name)))
        {
            let button_id = format!("mix-source-{key}");
            let owner = cx.entity();
            let chosen = key.to_owned();
            let mut btn = CapsuleBtn::new(
                ElementId::Name(button_id.clone().into()),
                if key == id {
                    CapsuleBtnVariant::Primary
                } else {
                    CapsuleBtnVariant::Outline
                },
            );
            btn.label = Some(name.clone().into());
            btn.toggled = Some(key == id);
            menu = menu.child(btn.md().debug(button_id).off(self.busy).on_press(
                move |_, _, cx| {
                    owner.update(cx, |d, cx| {
                        d.mixing = Some(chosen.clone());
                        cx.notify();
                    });
                },
            ));
        }
        let flags = self
            .packs
            .get(id)
            .map(|(_, f)| f.clone())
            .unwrap_or_default();
        let mut resources = h_flex().w_full().flex_wrap().gap_1();
        for one in std::iter::once(None).chain(Slot::ALL.into_iter().map(Some)) {
            if one == Some(Slot::Primary) && (id == builtin || flags.parts_only) {
                continue;
            }
            if id != builtin && one.is_some_and(|slot| !flags.supports_slot(slot)) {
                continue;
            }
            let title = one.map_or_else(|| t("settings.common.all"), slot_label);
            let btn_id = format!("mix-part-{}", one.map_or("all", Slot::id_str));
            let owner = cx.entity();
            let mut next = self.list.selected().clone();
            set(&mut next, id, &flags, one);
            let active = next == *self.list.selected();
            let mut btn = CapsuleBtn::new(
                ElementId::Name(btn_id.clone().into()),
                if active {
                    CapsuleBtnVariant::Primary
                } else {
                    CapsuleBtnVariant::Outline
                },
            );
            btn.label = Some(title);
            btn.toggled = Some(active);
            resources = resources.child(btn.md().debug(btn_id).off(active || self.busy).on_press(
                move |_, _, cx| {
                    owner.update(cx, |d, cx| {
                        d.list.try_on(next.clone());
                        d.expanded = None;
                        cx.notify();
                    });
                },
            ));
        }
        // A pin can also be removed without choosing a different package.
        let look = self.list.selected();
        let mut pins = h_flex().w_full().gap_1().flex_wrap();
        for part in Slot::PARTS {
            if part.explicit(&look.slots).is_none() {
                continue;
            }
            let owner = cx.entity();
            let key = format!("mix-follow-{}", part.id_str());
            let origin = part
                .explicit(&look.slots)
                .and_then(|key| self.packs.get(key))
                .map(|(name, _)| name.as_str())
                .unwrap_or_else(|| {
                    if part.uses_builtin(&look.slots) {
                        &fallback
                    } else {
                        "?"
                    }
                });
            let title = format!("{} · {}", slot_label(part), origin);
            let mut follow = CapsuleBtn::new(
                ElementId::Name(key.clone().into()),
                CapsuleBtnVariant::Outline,
            );
            follow.label = Some(title.into());
            follow.icon = Some(gpui_kit::assets::IconName::RotateCcw);
            follow.tooltip =
                Some(format!("{} → {}", slot_label(part), slot_label(Slot::Desktop)).into());
            pins = pins.child(
                follow
                    .md()
                    .debug(key)
                    .off(self.busy)
                    .on_press(move |_, _, cx| {
                        owner.update(cx, |d, cx| {
                            let mut next = d.list.selected().clone();
                            part.set(&mut next.slots, None);
                            d.list.try_on(next);
                            cx.notify();
                        });
                    }),
            );
        }
        let back = cx.entity();
        let mut actions = h_flex().gap_1().flex_wrap().child(
            CapsuleBtn::outline("mix-save-copy", t("addons.mix.save_as"))
                .md()
                .debug("mix-save-copy")
                .off(self.busy)
                .on_press(move |_, w, cx| {
                    back.update(cx, |d, cx| {
                        d.mixing = None;
                        d.name.focus_handle(cx).focus(w, cx);
                        cx.notify();
                    })
                }),
        );
        if self.list.switches_look() {
            actions = actions.child(self.compare_button(cx));
        }
        v_flex()
            .w_full()
            .gap_2()
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(t("addons.mix.choose")),
            )
            .child(menu)
            .child(resources)
            .children(look.slots.desktop_sources.is_some().then_some(pins))
            .child(actions)
            .children(self.review_scenes(cx))
            .child(self.selection(cx))
            .into_any_element()
    }
}

impl Dialog {
    /// Only an explicit choice in Studio can enable a layout or movement.
    /// Keep all per-screen overrides and the other destinations untouched.
    pub(super) fn mix_copy(&mut self, copy: irori_ui::hooks::studio::StudioCopy) {
        let Some((_, flags)) = self.packs.get(&copy.id) else {
            return;
        };
        let mut profile = self.list.selected().clone();
        set(&mut profile, &copy.id, flags, None);
        if let Some(screen) = copy.screen.filter(|id| id.starts_with("desktop.")) {
            let matches = |slot: Slot| slot.effective(&profile.slots) == Some(copy.id.as_str());
            let layout = copy.layout && matches(Slot::Structure);
            let motion = copy.motion && matches(Slot::Motion);
            if layout || motion {
                profile.scenes.update(screen, |choice| {
                    choice.layout |= layout;
                    choice.motion |= motion;
                });
            }
        }
        self.list.try_on(profile);
        self.mixing = Some(copy.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn applying_a_whole_theme_preserves_unsupplied_resources_and_scene_switches() {
        let mut p = ThemeProfile::capture(String::new(), &Default::default());
        p.slots.primary_pack = Some("old".into());
        p.slots.icon_pack = Some("pinned".into());
        let old = p.clone();
        let flags = PackAssetFlags {
            has_desktop_theme: true,
            has_icons: true,
            ..Default::default()
        };
        set(&mut p, "new", &flags, Some(Slot::Desktop));
        assert_eq!(p.slots.effective_icon_pack(), Some("pinned"));
        set(&mut p, "new", &flags, None);
        assert_eq!(p.slots.effective_icon_pack(), Some("new"));
        assert_eq!(p.slots.effective_bigpicture_pack(), Some("old"));
        assert_eq!(p.slots.effective_glyph_pack(), Some("old"));
        assert_eq!(p.scenes, old.scenes);
        set(&mut p, PackSlotsPrefs::BUILTIN, &Default::default(), None);
        assert!(p.slots.is_empty());
    }
}
