//! Temporary text input for a component, caption or exact preview width.
//! The draft changes atomically when the entire edit validates.
use super::*;
use irori_packs::public_text::Finding;
use irori_ui::gamepad;

pub(super) struct Details {
    name: Entity<InputState>,
    fields: Fields,
}

pub(super) struct Number {
    pub field: &'static str,
    pub label: SharedString,
    pub current: f32,
    pub bounds: (f32, f32),
    pub template: Edit,
    pub write: fn(&mut Style, f32) -> bool,
}
impl PartialEq for Number {
    fn eq(&self, other: &Self) -> bool {
        self.field == other.field
            && self.current == other.current
            && self.bounds == other.bounds
            && self.template == other.template
            && self.label == other.label
    }
}
impl Number {
    fn parse(&self, text: &str) -> Result<Action, SharedString> {
        let mut change = self.template.clone();
        let (Edit::Appearance { style, .. } | Edit::Variant { style, .. }) = &mut change else {
            return Err(self.label.clone());
        };
        if let Ok(n) = text.trim().replace(',', ".").parse::<f32>()
            && (self.bounds.0..=self.bounds.1).contains(&n)
            && (self.write)(style, n)
        {
            Ok(Action::Change(change))
        } else {
            Err(self.label.clone())
        }
    }
}
enum Fields {
    Number(Rc<Number>),
    Width,
    Caption,
    Correction(Box<Finding>),
    Component(Entity<InputState>, Entity<InputState>),
}
impl Details {
    pub(super) fn open(
        doc: &scenes::Composition,
        id: &str,
        w: &mut Window,
        cx: &mut Context<Sheet>,
    ) -> Option<Self> {
        let n = doc.root.find(id)?;
        let mut input = |value: &str| {
            let entity = cx.new(|cx| InputState::new(w, cx));
            entity.update(cx, |s, cx| s.set_value(value.to_owned(), w, cx));
            entity
        };
        let form = if let Some(c) = n.component.as_ref().and_then(|key| doc.components.get(key)) {
            Self {
                name: input(&c.name),
                fields: Fields::Component(input(&c.license), input(&c.credits)),
            }
        } else if n.kind == Kind::Layer {
            Self {
                name: input(n.caption.as_deref().unwrap_or("")),
                fields: Fields::Caption,
            }
        } else {
            return None;
        };
        form.name.focus_handle(cx).focus(w, cx);
        Some(form)
    }

    pub(super) fn width(width: u16, w: &mut Window, cx: &mut Context<Sheet>) -> Self {
        let name = cx.new(|cx| InputState::new(w, cx));
        name.focus_handle(cx).focus(w, cx);
        name.update(cx, |input, cx| {
            input.set_value(width.to_string(), w, cx);
            input.select_all(w, cx);
        });
        Self {
            name,
            fields: Fields::Width,
        }
    }

    pub(super) fn number(n: Rc<Number>, w: &mut Window, cx: &mut Context<Sheet>) -> Self {
        let name = cx.new(|cx| InputState::new(w, cx));
        name.focus_handle(cx).focus(w, cx);
        name.update(cx, |input, cx| {
            input.set_value(n.current.to_string(), w, cx);
            input.select_all(w, cx);
        });
        Self {
            name,
            fields: Fields::Number(n),
        }
    }

    fn correction(&self) -> Option<&Finding> {
        if let Fields::Correction(issue) = &self.fields {
            Some(issue)
        } else {
            None
        }
    }

    fn action(&self, cx: &App) -> Result<Action, SharedString> {
        let value = |e: &Entity<InputState>| e.read(cx).value().trim().to_owned();
        let name = value(&self.name);
        Ok(match &self.fields {
            Fields::Number(n) => return n.parse(&name),
            Fields::Width => {
                let n = name
                    .parse::<u16>()
                    .ok()
                    .filter(|n| (width::MIN..=width::MAX).contains(n))
                    .ok_or_else(width::range_hint)?;
                Action::AdjustWidth(n)
            }
            Fields::Component(license, credits) => Action::Change(Edit::Describe {
                name,
                license: value(license),
                credits: value(credits),
            }),
            Fields::Caption => Action::Change(Edit::Caption(name)),
            Fields::Correction(issue) => {
                if name.is_empty() || irori_packs::public_text::field(issue.field, &name).is_err() {
                    return Err(t("addons.share.private_text"));
                }
                Action::Change(Edit::ReplacePublicText(issue.clone(), name))
            }
        })
    }

    fn move_focus(&self, next: bool, w: &mut Window, cx: &mut App) {
        let Fields::Component(license, credits) = &self.fields else {
            return;
        };
        let fields = [&self.name, license, credits];
        let current = fields
            .iter()
            .position(|e| e.focus_handle(cx).is_focused(w))
            .unwrap_or(0);
        let delta = if next { 1 } else { fields.len() - 1 };
        fields[(current + delta) % fields.len()]
            .focus_handle(cx)
            .focus(w, cx);
    }

    pub(super) fn draw(&self, cx: &Context<Sheet>) -> AnyElement {
        let title = if let Fields::Number(n) = &self.fields {
            n.label.clone()
        } else {
            t(match self.fields {
                Fields::Number(_) => unreachable!(),
                Fields::Width => "addons.scene.preview_width",
                Fields::Caption => "addons.scene.layer",
                Fields::Correction(ref issue) => match issue.field {
                    "credits" => "addons.share.credits",
                    "license" => "manage.mod_store.detail.license",
                    "name" => "manage.addons.catalog.sort_name",
                    _ => "addons.scene.layer",
                },
                Fields::Component(..) => "manage.addons.catalog.sort_name",
            })
        };
        let label = if matches!(self.fields, Fields::Width) {
            format!("{title} · {}–{} px", width::MIN, width::MAX).into()
        } else {
            title
        };
        let mut form = v_flex()
            .gap_2()
            .w_full()
            .when_some(self.correction(), |el, issue| {
                let path = [&issue.screen, &issue.component, &issue.block]
                    .into_iter()
                    .flatten()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(" · ");
                el.child(muted(cx, t("addons.share.private_text")))
                    .child(muted(cx, path))
            })
            .child(muted(cx, label))
            .child(Input::new(&self.name));
        if let Fields::Component(license, credits) = &self.fields {
            for (key, e) in [
                ("manage.mod_store.detail.license", license),
                ("addons.share.credits", credits),
            ] {
                form = form.child(muted(cx, t(key))).child(Input::new(e));
            }
        }
        let mut row = h_flex().flex_wrap().gap_1();
        for (id, key, accept) in [
            ("scene-cancel", "settings.common.cancel", false),
            ("scene-save", "settings.common.save", true),
        ] {
            let view = cx.entity();
            row = row.child(
                button(id, t(key), accept)
                    .debug(id)
                    .on_press(move |_, w, cx| {
                        view.update(cx, |ed, cx| ed.invoke(Action::Finish(accept), w, cx))
                    }),
            );
        }
        form.child(row)
            .on_action(cx.listener(|ed, _: &gamepad::Up, w, cx| ed.detail_field(false, w, cx)))
            .on_action(cx.listener(|ed, _: &gamepad::Down, w, cx| ed.detail_field(true, w, cx)))
            .on_action(
                cx.listener(|ed, _: &gamepad::Confirm, w, cx| ed.finish_details(true, w, cx)),
            )
            .on_action(cx.listener(|ed, _: &gamepad::Back, w, cx| ed.finish_details(false, w, cx)))
            .on_action(
                cx.listener(|ed, _: &gpui_kit::component::dialog::Confirm, w, cx| {
                    ed.finish_details(true, w, cx)
                }),
            )
            .capture_action(
                cx.listener(|ed, _: &gpui_kit::component::input::Escape, w, cx| {
                    ed.finish_details(false, w, cx)
                }),
            )
            .capture_key_down(cx.listener(|ed, key: &KeyDownEvent, w, cx| {
                if key.keystroke.key == "escape" && !key.keystroke.modifiers.modified() {
                    w.prevent_default();
                    ed.finish_details(false, w, cx);
                }
            }))
            .into_any_element()
    }
}

impl Sheet {
    pub(in crate::appearance) fn review_finding(
        &mut self,
        issue: &Finding,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(screen) = issue.screen.as_deref() else {
            if issue.field == "name" {
                self.name.focus_handle(cx).focus(w, cx);
            }
            return false;
        };
        let Some(surface) =
            screens(cx).and_then(|registry| registry.editable().find(|s| s.id == screen))
        else {
            return false;
        };
        let Some(doc) = self
            .session
            .current()
            .scenes
            .get(screen)
            .and_then(|s| s.composition.as_ref())
        else {
            return false;
        };
        let id = issue.anchor(doc);
        self.change_page(Page::Layout, w, cx);
        self.invoke(Action::Screen(surface), w, cx);
        self.invoke(Action::Pick(id), w, cx);
        let Some(s) = self.studio.as_mut() else {
            return false;
        };
        if s.work.surface.map(|v| v.id) != Some(screen) {
            return false;
        }
        // Never copy a suspected secret to the new input, a toast or the log.
        let name = cx.new(|cx| InputState::new(w, cx));
        name.focus_handle(cx).focus(w, cx);
        s.work.form = Some(Details {
            name,
            fields: Fields::Correction(Box::new(issue.clone())),
        });
        cx.notify();
        true
    }

    pub(super) fn accept_details(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(ws) = self.studio.as_mut().map(|s| &mut s.work) else {
            return;
        };
        let (Some(form), Some(surface)) = (&ws.form, ws.surface) else {
            return;
        };
        let action = match form.action(cx) {
            Ok(a) => a,
            Err(message) => {
                ws.problem = Some(message);
                cx.notify();
                return;
            }
        };
        if let Action::Change(edit) = &action
            && let Some(scene) = self.session.current().scenes.get(surface.id)
            && scene
                .edited(surface.id, &ws.selected, edit.clone())
                .is_err()
        {
            ws.problem = Some(t("addons.scene.invalid_text"));
            cx.notify();
            return;
        }
        ws.form = None;
        self.invoke(action, w, cx);
    }

    fn detail_field(&self, next: bool, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(form) = self.studio.as_ref().and_then(|s| s.work.form.as_ref()) {
            form.move_focus(next, w, cx);
        }
        cx.stop_propagation();
    }

    fn finish_details(&mut self, save: bool, w: &mut Window, cx: &mut Context<Self>) {
        self.invoke(Action::Finish(save), w, cx);
        cx.stop_propagation();
    }
}
