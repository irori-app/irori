use super::*;
use irori_packs::share::{load_widget, save_widget};
use irori_ui::toast::{notify_error, notify_success};

impl Editor {
    fn file(
        &mut self,
        path: std::path::PathBuf,
        tile: Option<Tile>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.busy = true;
        let backend = irori_ui::backend(cx);
        let job = irori_ui::run(cx, async move {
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
