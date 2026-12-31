//! Copy and paste are explicit actions so Big Screen can transfer layouts
//! without opening a system picker. Never read the clipboard while rendering.
use super::*;
use irori_settings_schema::controller_prefs::universal::MAX_BYTES;

#[derive(Default)]
pub(super) struct Sharing {
    choice: usize,
    pub conflict: Option<(Layout, Layout)>,
}

impl Sharing {
    pub fn transfer_label(&self) -> SharedString {
        match self.choice {
            0 => format!("{} JSON", t("settings.common.copy")).into(),
            1 if self.conflict.is_some() => t("settings.controller_map.games.profile_duplicate"),
            1 => t("settings.controller_map.studio.paste"),
            _ => t("settings.backup.export_json"),
        }
    }

    pub fn compare(
        &self,
        local: &Layout,
        imported: &Layout,
        kind: ControllerKind,
        cx: &App,
    ) -> Div {
        let c = UiColors::of(cx);
        col()
            .gap_2()
            .child(txt_xs(
                format!("{} · r{}", local.name, local.revision),
                c.fg,
            ))
            .child(bindings::preview(local, kind, cx))
            .child(txt_xs(
                format!(
                    "{} · {} · r{}",
                    t("game.import.submit"),
                    imported.name,
                    imported.revision
                ),
                c.fg,
            ))
            .child(bindings::preview(imported, kind, cx))
    }
}

enum Pasted {
    Open(Layout),
    Conflict(Layout, Layout),
    Invalid,
}

impl Studio {
    pub(super) fn share(&mut self, delta: i32, w: &mut Window, cx: &mut Context<ButtonMapPanel>) {
        if delta != 0 {
            self.sharing.choice = step(self.sharing.choice, 3, delta);
            self.sharing.conflict = None;
            return;
        }
        let layout = &self.draft.layout;
        if self.dirty(cx)
            || (self.sharing.choice != 1
                && ButtonMapPanel::prefs(cx)
                    .universal
                    .resolve(&layout.id)
                    .as_ref()
                    != Some(layout))
        {
            self.notice = Some(t("settings.controller_map.studio.save_first"));
            return;
        }
        match self.sharing.choice {
            0 => {
                if let Ok(text) = serde_json::to_string_pretty(layout) {
                    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text));
                    self.notice = Some(t("settings.common.copied"));
                }
            }
            1 => self.paste_layout(w, cx),
            _ => ButtonMapPanel::export_layout(layout.clone(), w, cx),
        }
    }

    fn paste_layout(&mut self, w: &mut Window, cx: &mut Context<ButtonMapPanel>) {
        let duplicate = self.sharing.conflict.take().map(|(_, imported)| imported);
        let text = if duplicate.is_none() {
            cx.read_from_clipboard()
                .and_then(|data| data.text())
                .filter(|text| text.len() <= MAX_BYTES)
        } else {
            None
        };
        let backend = backend(cx).clone();
        self.busy = true;
        let task = irori_ui::run(cx, async move {
            let copying = duplicate.is_some();
            let Some(mut imported) = duplicate.or_else(|| {
                let value = serde_json::from_str(text.as_deref()?).ok()?;
                Layout::decode(&value)
            }) else {
                return Ok(Pasted::Invalid);
            };
            let mut result = Pasted::Invalid;
            backend.settings.update_app(|app| {
                let p = &mut app.controller.universal;
                if copying {
                    imported.id = fresh_id(p);
                    let suffix = format!(" · r{}", imported.revision);
                    imported.name = copy_title(&imported.name, &suffix);
                }
                let current = p.resolve(&imported.id);
                let same = current.as_ref() == Some(&imported);
                let local = current.or_else(|| {
                    p.profiles
                        .iter()
                        .find(|v| v["id"] == imported.id)
                        .and_then(Layout::preview)
                });
                if same || p.insert(serde_json::json!(&imported)) {
                    result = Pasted::Open(imported);
                } else if let Some(local) = local {
                    result = Pasted::Conflict(local, imported);
                }
            });
            Ok(result)
        });
        cx.spawn_in(w, async move |view, cx| {
            let result = task.await;
            view.update_in(cx, |panel, w, cx| {
                let Some(s) = &mut panel.studio else { return };
                s.busy = false;
                match result {
                    Ok(Pasted::Open(layout)) => {
                        s.chose_profile = true;
                        s.draft = Draft::new(layout);
                        s.reset_name(w, cx);
                        s.go(Page::Edit);
                    }
                    Ok(Pasted::Conflict(local, imported)) => {
                        s.sharing.conflict = Some((local, imported));
                        s.notice = Some(t("settings.controller_map.universal.conflict"));
                        s.scroll.scroll_to_bottom();
                    }
                    _ => s.notice = Some(t("settings.controller_map.universal.invalid")),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}
