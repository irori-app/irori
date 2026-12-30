use super::*;
use crate::host::toast::{notify_error, notify_success};
use irori_packs::share::{load_widget, save_widget};

impl Editor {
    fn file(
        &mut self,
        path: std::path::PathBuf,
        tile: Option<Tile>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.busy = true;
        let backend = crate::host::backend(cx);
        let job = crate::host::run(cx, async move {
            backend
                .spawn_blocking(move || match tile {
                    Some(t) => save_widget(&path, &t).map(|_| None),
                    None => load_widget(&path).map(Some),
                })
                .await?
        });
        cx.spawn_in(w, async move |this, cx| {
            let result = job.await;
            if let Err(err) = this.update_in(cx, |ed, w, cx| {
                ed.busy = false;
                match result {
                    Ok(Some(t)) if ed.panel.tiles.len() < LIMIT => {
                        ed.selection = ed.panel.tiles.len();
                        ed.layer = 0;
                        ed.append = false;
                        ed.reset = false;
                        ed.preview = None;
                        let mut t = t;
                        if ed.panel.tiles.iter().any(|v| v.id == t.id) {
                            t.id.clear();
                        }
                        ed.panel.tiles.push(t);
                        ed.sync(w, cx);
                    }
                    Ok(_) => notify_success(t("addons.widgets.saved"), w, cx),
                    Err(e) => notify_error(t("addons.widgets.file"), &e, w, cx),
                }
                cx.notify();
            }) {
                tracing::debug!("Widget view dropped: {err:#}");
            }
        })
        .detach();
    }
    pub(super) fn import(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.busy = true;
        let rx = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t("addons.studio.open")),
        });
        cx.spawn_in(w, async move |this, cx| {
            let result = rx.await;
            if let Err(err) = this.update_in(cx, |ed, w, cx| {
                ed.busy = false;
                if let Ok(Ok(Some(paths))) = result
                    && let Some(path) = paths.into_iter().next()
                {
                    ed.file(path, None, w, cx);
                }
                cx.notify();
            }) {
                tracing::debug!("Widget view dropped: {err:#}");
            }
        })
        .detach();
    }
    pub(super) fn choose_art(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.busy = true;
        let rx = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t("addons.studio.open")),
        });
        cx.spawn_in(w, async move |this, cx| {
            let result = rx.await;
            if let Err(err) = this.update_in(cx, |ed, w, cx| {
                ed.busy = false;
                if let Ok(Ok(Some(paths))) = result
                    && let Some(path) = paths.into_iter().next()
                {
                    ed.load_art(path, w, cx);
                }
                cx.notify();
            }) {
                tracing::debug!("Widget view dropped: {err:#}");
            }
        })
        .detach();
    }
    fn load_art(&mut self, path: std::path::PathBuf, w: &mut Window, cx: &mut Context<Self>) {
        self.busy = true;
        let b = crate::host::backend(cx);
        let task = crate::host::run(cx, async move {
            b.spawn_blocking(move || media::import(&path)).await?
        });
        cx.spawn_in(w, async move |this, cx| {
            let result = task.await;
            if let Err(err) = this.update_in(cx, |ed, w, cx| {
                ed.busy = false;
                match result {
                    Ok(k) => ed.edit(Edit::Value(k), w, cx),
                    Err(e) => notify_error(t("addons.widgets.file"), &e, w, cx),
                }
                cx.notify();
            }) {
                tracing::debug!("Widget view dropped: {err:#}");
            }
        })
        .detach();
    }
    pub(super) fn export(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.busy = true;
        let tile = self.panel.tiles[self.selection].clone();
        let rx = cx.prompt_for_new_path(std::path::Path::new("."), Some("Irori.irori-widget"));
        cx.spawn_in(w, async move |this, cx| {
            let result = rx.await;
            if let Err(err) = this.update_in(cx, |ed, w, cx| {
                ed.busy = false;
                if let Ok(Ok(Some(path))) = result {
                    ed.file(path, Some(tile), w, cx);
                }
                cx.notify();
            }) {
                tracing::debug!("Widget view dropped: {err:#}");
            }
        })
        .detach();
    }
}

fn encode(panel: &Panel) -> anyhow::Result<String> {
    let mut copy = panel.clone();
    copy.snapshots.clear();
    anyhow::ensure!(copy.valid(), "invalid dashboard");
    for t in &copy.tiles {
        irori_packs::public_text::field("folder", &t.layout.folder)?;
        for p in &t.parts {
            irori_packs::public_text::field("title", &p.title)?;
            irori_packs::public_text::field("value", &p.value)?;
        }
    }
    for label in copy.desk.pages.iter().chain(copy.desk.frames.keys()) {
        irori_packs::public_text::field("label", label)?;
    }
    Ok(serde_json::to_string(&copy)?)
}
fn decode(text: &str) -> Option<Snapshot> {
    if text.len() > 128 * 1024 {
        return None;
    }
    let p: Panel = serde_json::from_str(text).ok()?;
    Some(p.snapshot())
}
impl Editor {
    pub(super) fn projected(&self) -> Panel {
        let mut panel = self.panel.clone();
        panel.expand_links();
        if let Some(active) = self.panel.tiles.get(self.selection) {
            let selected = &active.layout;
            panel.tiles.retain(|t| {
                t.layout.zone == selected.zone
                    && t.layout.page == selected.page
                    && (t.layout.folder.is_empty() || t.layout.folder == selected.folder)
            });
            for t in &mut panel.tiles {
                t.layout.folder.clear();
            }
        }
        panel
    }
    pub(super) fn clipboard(&mut self, copy: bool, w: &mut Window, cx: &mut Context<Self>) {
        if copy {
            match encode(&self.panel) {
                Ok(text) => {
                    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text));
                    notify_success(t("addons.widgets.saved"), w, cx);
                }
                Err(e) => notify_error(t("addons.widgets.file"), &e, w, cx),
            }
        } else if let Some(s) = cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .and_then(|text| decode(&text))
        {
            self.panel.restore(s);
            self.selection = 0;
            self.layer = 0;
            self.append = false;
            self.preview = None;
            self.reset = false;
            self.sync(w, cx);
        } else {
            self.error = Some(t("addons.widgets.file"));
        }
        cx.notify();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clipboard_roundtrip_excludes_history_and_rejects_private_text() {
        let mut p = Panel::default();
        p.tiles.push(Tile::new(Source::Selection));
        p.desk.search.trigger = Trigger::Sidebar;
        p.snapshots.push(p.snapshot());
        let text = encode(&p).unwrap();
        assert_eq!(decode(&text), Some(p.snapshot()));
        assert!(!text.contains("snapshots"));
        assert!(decode(&" ".repeat(131073)).is_none());
        p.tiles[0].layout.folder = "file:///home/demo".into();
        assert!(encode(&p).is_err());
    }
    #[test]
    fn rejects_invalid_nested_layout() {
        let mut p = Panel::default();
        p.tiles.push(Tile::new(Source::Clock));
        p.snapshots.push(p.snapshot());
        p.snapshots[0].tiles[0].layout.cell = Some(36);
        assert!(decode(&serde_json::to_string(&p).unwrap()).is_none());
        p.snapshots.clear();
        p.desk.search.lines = 1;
        assert!(decode(&serde_json::to_string(&p).unwrap()).is_none());
    }
}
