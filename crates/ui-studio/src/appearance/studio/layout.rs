//! Drag, keyboard and controller inputs all perform the same bounded edit.
mod inspector;
use super::*;
use gpui_kit::StatefulInteractiveElement as _;
use inspector::{Field, Preset};
use irori_packs::regions::{Block, Header, example_regions};
use irori_ui::components::DraggedItem;

pub(super) type Pages = [std::cell::OnceCell<Option<irori_packs::regions::Page>>; 3];

type Drag = DraggedItem<Sheet>;

#[derive(Clone, Copy)]
enum Edit {
    Template(Preset),
    Adjust(Field, bool),
    Move(usize, usize),
    Toggle(usize),
    Clear,
    Restore,
}

fn rows(d: &Draft) -> Vec<(&'static str, bool, bool)> {
    d.desktop
        .game_page
        .into_iter()
        .flat_map(|v| v.regions)
        .map(|r| {
            let label = match r.block {
                Block::Information => "settings.detail_rows.group_details",
                Block::Media => "bigpicture.activity.tab.media",
                Block::Achievements => "bigpicture.activity.tab.achievements",
                Block::Extensions => "settings.addons.extensions",
            };
            (label, r.hidden, r.block != Block::Information)
        })
        .collect()
}

impl Sheet {
    pub(super) fn tab(&mut self, next: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(s) = &self.studio else { return };
        let pages = [
            Page::Looks,
            Page::Layout,
            Page::Start,
            Page::Desktop,
            Page::Options,
            Page::Compare,
        ];
        let from = pages.iter().position(|p| *p == s.pane).unwrap_or(0);
        if let Some(page) = pages.get((from + if next { 1 } else { pages.len() - 1 }) % pages.len())
        {
            self.change_page(*page, w, cx);
        }
        cx.stop_propagation();
    }

    pub(super) fn pad(&mut self, key: &str, w: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = &mut self.studio else { return };
        if self.busy {
            return;
        }
        let n = s.fields(self.session.current().draft.scope).len();
        match key {
            _ if s.pane == Page::Looks => {
                if !self.welcome_key(key, w, cx) && !self.look_key(key, w, cx) {
                    cx.propagate();
                    return;
                }
            }
            _ if matches!(s.pane, Page::Start | Page::Compare) => {
                let handled = if s.pane == Page::Compare {
                    self.compare_key(key, w, cx)
                } else {
                    self.project_key(key, w, cx)
                };
                if !handled {
                    cx.propagate();
                    return;
                }
            }
            _ if s.pane == Page::Layout => {
                self.arrange_key(key, w, cx);
            }
            _ if n == 0 => {
                cx.propagate();
                return;
            }
            "up" | "down" => {
                s.index = (s.index + if key == "up" { n - 1 } else { 1 }) % n;
                s.focus.focus(w, cx);
                cx.notify();
            }
            "pageup" | "pagedown" => self.page(key == "pagedown", w, cx),
            _ => self.adjust(
                match key {
                    "left" => -1,
                    "right" => 1,
                    "backspace" => 2,
                    _ => 0,
                },
                w,
                cx,
            ),
        }
        cx.stop_propagation();
    }

    pub(super) fn arrange_key(
        &mut self,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(s) = &mut self.studio else {
            return false;
        };
        if !s.work.legacy {
            return self.work_key(key, w, cx);
        }
        if key == "pageup" && s.work.surface.is_some() {
            s.work.legacy = false;
            self.sync_layout(cx);
            cx.notify();
            return true;
        }
        let from = s.region;
        let d = &self.session.current().draft;
        let n = rows(d).len();
        match key {
            "i" if n > 0 => {
                s.inspector = !s.inspector;
                cx.notify();
            }
            "pageup" | "pagedown" => {
                s.focus.focus(w, cx);
                cx.notify();
            }
            "up" | "down" if n > 0 => {
                s.region = (from + if key == "up" { n - 1 } else { 1 }) % n;
                s.focus.focus(w, cx);
                cx.notify();
            }
            "backspace" | "delete" => self.region(Edit::Restore, w, cx),
            "left" | "right" | "space" | "enter" if n == 0 => self.region(
                Edit::Template(if key == "right" {
                    Preset::Compact
                } else {
                    Preset::Cinema
                }),
                w,
                cx,
            ),
            "left" => self.region(Edit::Move(from, from.saturating_sub(1)), w, cx),
            "right" => self.region(Edit::Move(from, from + 1), w, cx),
            "space" | "enter" => self.region(Edit::Toggle(from), w, cx),
            _ => return false,
        }
        true
    }

    fn region(&mut self, edit: Edit, w: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = &mut self.studio else { return };
        if self.busy || s.pane != Page::Layout {
            return;
        }
        s.focus.focus(w, cx);
        let mut d = self.session.current().draft.clone();
        match edit {
            Edit::Clear | Edit::Restore => {
                let o = &self.session.original().draft;
                d.desktop.game_page = if matches!(edit, Edit::Clear) {
                    None
                } else {
                    o.desktop.game_page
                };
                s.region = 0;
            }
            Edit::Adjust(field, forward) => field.apply(&mut d, forward),
            Edit::Template(preset) => {
                match preset.build() {
                    Ok(p) => d.desktop.game_page = Some(p),
                    Err(err) => {
                        notify_error(t("bigpicture.editor.layout"), &err, w, cx);
                        return;
                    }
                }
                s.region = 0;
            }
            Edit::Toggle(ix) => {
                if !rows(&d).get(ix).is_some_and(|r| r.2) {
                    return;
                }
                if let Some(r) = d
                    .desktop
                    .game_page
                    .as_mut()
                    .and_then(|p| p.regions.get_mut(ix))
                {
                    r.hidden = !r.hidden;
                }
                s.region = ix;
            }
            Edit::Move(from, to) => {
                let changed = d
                    .desktop
                    .game_page
                    .as_mut()
                    .is_some_and(|p| p.reorder(from, to));
                if !changed {
                    return;
                }
                s.region = to;
            }
        }
        self.session.change(|current| current.draft = d);
        cx.notify();
    }

    pub(super) fn arrange(&self, s: &State, window: &Window, cx: &Context<Self>) -> AnyElement {
        let d = &self.session.current().draft;
        let mut tabs = h_flex().gap_1().flex_wrap();
        tabs = tabs.child(muted(cx, t("settings.group.game_page")));
        let list = rows(d);
        let owner = cx.entity();
        tabs = tabs.child(
            button("arrange-preview", t("addons.studio.inspector"), s.inspector)
                .off(self.busy || list.is_empty())
                .on_press(move |_, w, cx| {
                    owner.update(cx, |ed, cx| {
                        if let Some(s) = &mut ed.studio {
                            s.inspector = !s.inspector;
                            s.focus.focus(w, cx);
                            cx.notify();
                        }
                    })
                }),
        );
        let mut presets = h_flex().gap_1().flex_wrap();
        for (id, label, edit) in [
            (
                "arrange-cinema",
                "bigpicture.layout.cinema",
                Edit::Template(Preset::Cinema),
            ),
            (
                "arrange-compact",
                "bigpicture.layout.compact",
                Edit::Template(Preset::Compact),
            ),
            (
                "arrange-showcase",
                "addons.studio.split",
                Edit::Template(Preset::Showcase),
            ),
            (
                "arrange-clear",
                "settings.addons.slots.default_option",
                Edit::Clear,
            ),
            (
                "arrange-restore",
                "settings.addons.action.reset",
                Edit::Restore,
            ),
        ] {
            let selected = match edit {
                Edit::Clear => list.is_empty(),
                Edit::Template(preset) => preset.matches(d, &s.pages),
                _ => false,
            };
            let v = cx.entity();
            presets = presets.child(
                button(id, t(label), selected)
                    .off(self.busy)
                    .on_press(move |_, w, cx| v.update(cx, |ed, cx| ed.region(edit, w, cx))),
            );
        }
        let mut body = v_flex().gap_2().w_full().child(tabs).child(presets);
        if s.inspector && !list.is_empty() {
            body = body.child(self.inspector(s, window, cx));
        }
        body = body.child(muted(
            cx,
            format!(
                "{} · ↑ ↓  ·  ← {}  ·  → {}",
                t("settings.tag.experimental"),
                t("settings.media.move_up"),
                t("settings.media.move_down")
            ),
        ));
        for (i, (key, hidden, optional)) in list.iter().copied().enumerate() {
            let label = t(key);
            let drag = Drag::new(format!("desktop-{i}"), label.clone());
            let mut line = h_flex()
                .id(("arrange-row", i))
                .debug_selector(move || format!("arrange-row-{i}"))
                .w_full()
                .flex_wrap()
                .gap_1()
                .rounded_md()
                .border_1()
                .px_2()
                .py_1()
                .border_color(if i == s.region {
                    cx.theme().primary
                } else {
                    cx.theme().border
                })
                .child(muted(cx, (i + 1).to_string()))
                .child(div().min_w_0().flex_1().child(label.clone()))
                .on_drag(drag, |d, _, _, cx| cx.new(|_| d.clone()))
                .drag_over::<Drag>(|style, _, _, cx| style.bg(cx.theme().drop_target))
                .on_drop(cx.listener(move |ed, drag: &Drag, w, cx| {
                    if let Some(from) = drag
                        .id
                        .strip_prefix("desktop-")
                        .and_then(|v| v.parse().ok())
                    {
                        ed.region(Edit::Move(from, i), w, cx);
                    }
                }));
            for (tag, title, icon, edit, off) in [
                (
                    "show",
                    if hidden {
                        "settings.option.tray_icon.show"
                    } else {
                        "settings.art.media_hide"
                    },
                    None,
                    Edit::Toggle(i),
                    !optional,
                ),
                (
                    "up",
                    "settings.media.move_up",
                    Some(I::ChevronUp),
                    Edit::Move(i, i.saturating_sub(1)),
                    i == 0,
                ),
                (
                    "down",
                    "settings.media.move_down",
                    Some(I::ChevronDown),
                    Edit::Move(i, i + 1),
                    i + 1 == list.len(),
                ),
            ] {
                let id = format!("arrange-{tag}-{i}");
                let v = cx.entity();
                let mut btn = CapsuleBtn::new(
                    ElementId::Name(id.clone().into()),
                    CapsuleBtnVariant::Outline,
                );
                if let Some(icon) = icon {
                    btn = btn.btn_icon(icon);
                } else if optional {
                    btn.label = Some(t(title));
                } else {
                    continue;
                }
                line = line.child(
                    btn.debug(id)
                        .tip_a11y(format!("{label} · {}", t(title)).into())
                        .off(self.busy || off)
                        .on_press(move |_, w, cx| v.update(cx, |ed, cx| ed.region(edit, w, cx))),
                );
            }
            body = body.child(line);
        }
        body.into_any_element()
    }
}
