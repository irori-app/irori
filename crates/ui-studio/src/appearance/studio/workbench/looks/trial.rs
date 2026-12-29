//! The preview has no side effects. Only the explicit install action may
//! materialize the immutable local archive and enter the profile mixer.
use super::*;
use irori_packs::PacksService;

fn install(mut design: Design, service: &PacksService) -> Result<String> {
    let base = design.draft.name.trim().to_owned();
    let inventory = service.inventory();
    for index in 1..=100 {
        design.draft.name = if index == 1 && !base.is_empty() {
            base.clone()
        } else {
            let stem = if base.is_empty() { "Studio" } else { &base };
            format!("{} {index}", stem.chars().take(53).collect::<String>())
        };
        let review = design.review()?;
        if inventory.get(&review.manifest().id).is_some() {
            continue;
        }
        let file = review.build()?;
        return Ok(file.import_copy(service)?.manifest.id);
    }
    anyhow::bail!("no free Studio copy name")
}

impl Sheet {
    pub(in crate::appearance) fn try_now(
        &mut self,
        show: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(s) = &mut self.studio else {
            return;
        };
        if self.busy || s.trying == show || s.work.form.is_some() {
            return;
        }
        if show {
            s.look.previous_original = s.work.original;
            s.look.opt_in = [false; 2];
            if s.pane == Page::Desktop {
                s.work.surface = available(self.session.current().draft.scope, cx)
                    .into_iter()
                    .find(|v| v.id == "desktop.game");
            }
            s.work.original = false;
        } else {
            s.work.original = s.look.previous_original;
        }
        s.work.local = Default::default();
        s.trying = show;
        s.focus.focus(w, cx);
        self.sync_layout(cx);
        cx.notify();
    }

    fn try_compare(&mut self, original: bool, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(s) = &mut self.studio
            && !self.busy
            && s.trying
            && s.focus.is_focused(w)
        {
            s.work.original = original;
            cx.stop_propagation();
            cx.notify();
        } else {
            cx.propagate();
        }
    }
    fn install_look(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(StudioMixer(open)) = cx.try_global::<StudioMixer>().copied() else {
            return;
        };
        let b = backend(cx);
        if self.busy
            || !self
                .studio
                .as_ref()
                .is_some_and(|s| s.trying && !s.work.original)
            || b.boot_guard.is_suppressed()
            || irori_ui::models::viewer_mode(cx)
        {
            return;
        }
        let mut design = self.session.current().clone();
        design.draft.name = self.name.read(cx).value().to_string();
        let Some(s) = &self.studio else {
            return;
        };
        let screen = s.work.surface.map(|v| v.id);
        let [layout, motion] = s.look.opt_in;
        let service = b.packs.clone();
        self.work(
            w,
            cx,
            move || install(design, &service),
            move |ed, id, w, cx| {
                ed.try_now(false, w, cx);
                open(
                    Some(StudioCopy {
                        id,
                        screen,
                        layout,
                        motion,
                    }),
                    w,
                    cx,
                );
            },
        );
    }

    pub(in super::super::super) fn try_view(
        &self,
        s: &State,
        w: &mut Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let mut row = h_flex().gap_2().flex_wrap();
        for (old, id, key) in [
            (true, "look-original", "ui.exe_picker.badge_current"),
            (false, "look-new", "addons.look.try"),
        ] {
            let view = cx.entity();
            row = row.child(
                button(id, t(key), s.work.original == old)
                    .md()
                    .off(self.busy)
                    .on_press(move |_, w, cx| {
                        view.update(cx, |ed, cx| {
                            if let Some(s) = &mut ed.studio {
                                s.work.original = old;
                                s.focus.focus(w, cx);
                                cx.notify();
                            }
                        })
                    }),
            );
        }
        if let Some(surface) = s.work.surface {
            row = row.child(muted(cx, crate::labels::label(surface)));
        }
        if let Some(scene) = s
            .work
            .surface
            .and_then(|v| self.session.current().scenes.get(v.id))
        {
            for (index, id, key, enabled) in [
                (
                    0,
                    "look-layout",
                    "bigpicture.editor.layout",
                    scene.composition.is_some(),
                ),
                (
                    1,
                    "look-motion",
                    "addons.scene.motion",
                    scene.motion.as_ref().is_some_and(|m| !m.rules.is_empty()),
                ),
            ] {
                if !enabled {
                    continue;
                }
                let v = cx.entity();
                let active = s.look.opt_in.get(index).copied().unwrap_or_default();
                let label = if active {
                    format!("✓ {}", t(key)).into()
                } else {
                    format!("+ {}", t(key)).into()
                };
                row = row.child(
                    button(id, label, active)
                        .off(s.work.original || self.busy)
                        .on_press(move |_, _, cx| {
                            v.update(cx, |ed, cx| {
                                if let Some(value) = ed
                                    .studio
                                    .as_mut()
                                    .and_then(|s| s.look.opt_in.get_mut(index))
                                {
                                    *value = !*value;
                                    cx.notify();
                                }
                            })
                        }),
                );
            }
        }
        v_flex()
            .w_full()
            .id("look-try")
            .track_focus(&s.focus)
            .gap_2()
            .capture_action(
                cx.listener(|ed, _: &gpui_kit::component::dialog::Cancel, w, cx| {
                    w.prevent_default();
                    cx.stop_propagation();
                    ed.try_now(false, w, cx);
                }),
            )
            .on_action(cx.listener(|ed, _: &irori_ui::gamepad::Back, w, cx| {
                cx.stop_propagation();
                ed.try_now(false, w, cx);
            }))
            .on_action(
                cx.listener(|ed, _: &irori_ui::gamepad::Left, w, cx| ed.try_compare(true, w, cx)),
            )
            .on_action(
                cx.listener(|ed, _: &irori_ui::gamepad::Right, w, cx| ed.try_compare(false, w, cx)),
            )
            .on_key_down(cx.listener(|ed, e: &KeyDownEvent, w, cx| {
                if let Some(state) = &mut ed.studio
                    && state.focus.is_focused(w)
                    && !e.keystroke.modifiers.modified()
                {
                    match e.keystroke.key.as_str() {
                        "left" | "right" => {
                            state.work.original = e.keystroke.key == "left";
                            cx.notify();
                        }
                        "escape" | "backspace" => ed.try_now(false, w, cx),
                        _ => return,
                    }
                    cx.stop_propagation();
                    w.prevent_default();
                }
            }))
            .child(row.child(self.library_controls(s, cx)))
            .child(self.look_sample(s, w, cx))
            .child(muted(cx, t("addons.look.notice")))
            .child(Input::new(&self.name).disabled(self.busy))
            .into_any_element()
    }

    pub(in crate::appearance) fn try_footer(view: &Entity<Self>, cx: &mut App) -> AnyElement {
        let sheet = view.read(cx);
        let owner = view.clone();
        let mut buttons = vec![
            CapsuleBtn::outline("look-back", t("settings.common.edit"))
                .md()
                .debug("look-back")
                .off(sheet.busy)
                .on_press(move |_, w, cx| owner.update(cx, |ed, cx| ed.try_now(false, w, cx)))
                .into_any_element(),
        ];
        if cx.try_global::<StudioMixer>().is_some() {
            let owner = view.clone();
            buttons.push(
                CapsuleBtn::primary("look-install", t("addons.look.install"))
                    .md()
                    .debug("look-install")
                    .off(sheet.busy || sheet.studio.as_ref().is_none_or(|s| s.work.original))
                    .busy(sheet.busy)
                    .on_press(move |_, w, cx| owner.update(cx, |ed, cx| ed.install_look(w, cx)))
                    .into_any_element(),
            );
        }
        modal_footer(None, buttons, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bundled_editions_install_every_desktop_surface_and_keep_the_originals() {
        let tmp = tempfile::tempdir().unwrap();
        let service = PacksService::new(tmp.path().join("packs"));
        for n in 0..3 {
            let d = market::edition(n).unwrap();
            let expected: Vec<_> = irori_packs::surfaces::EDITABLE
                .iter()
                .map(|&(id, _)| id)
                .filter(|id| id.starts_with("desktop."))
                .collect();
            assert_eq!(
                d.scenes.keys().map(String::as_str).collect::<Vec<_>>(),
                expected
            );
            assert_eq!(d.draft.scope, Scope::Desktop);
            assert!(d.allow_remix);
            assert_ne!(
                install(d.clone(), &service).unwrap(),
                install(d, &service).unwrap()
            );
        }
        assert_eq!(service.inventory().entries().len(), 6);
    }

    #[test]
    fn repeated_studio_install_preserves_the_first_copy() {
        let tmp = tempfile::tempdir().unwrap();
        let service = PacksService::new(tmp.path().join("packs"));
        let mut design = Design::starter(Preset::Cinema).unwrap();
        let first = install(design.clone(), &service).unwrap();
        design.draft.desktop.seed = palette(2).unwrap();
        let second = install(design, &service).unwrap();
        assert_ne!(first, second);
        assert_eq!(service.inventory().entries().len(), 2);
    }
}
