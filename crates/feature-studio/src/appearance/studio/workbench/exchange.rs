//! Offline exchange. Import adds a definition for review. Only picking a
//! definition changes its binding. Never overwrite another author's source.
use super::*;
pub(super) use irori_packs::share::studio::card_exchange::{extract, merge};
use irori_packs::share::{load_card as load, save_card};

impl Sheet {
    pub(super) fn export_card(
        &mut self,
        surface: Surface,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(book) = self
            .session
            .current()
            .scenes
            .get(surface.id)
            .and_then(|s| s.cards.clone())
        else {
            return;
        };
        let file = format!("{key}.irori-card");
        let key = key.to_owned();
        self.save_file(
            &file,
            move |path| save_card(path, &extract(&book, &key)?),
            w,
            cx,
        );
    }
    pub(super) fn import_card(&mut self, surface: Surface, w: &mut Window, cx: &mut Context<Self>) {
        self.busy = true;
        cx.notify();
        let rx = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t("addons.studio.open")),
        });
        cx.spawn_in(w, async move |this, cx| {
            let result = rx.await;
            if let Err(err) = this.update_in(cx, move |ed, w, cx| {
                ed.busy = false;
                cx.notify();
                if let Ok(Ok(Some(paths))) = result
                    && let Some(path) = paths.into_iter().next()
                {
                    let Some(snapshot) = ed.session.current().scenes.get(surface.id).cloned()
                    else {
                        return;
                    };
                    let current = snapshot.cards.as_deref().cloned().unwrap_or_default();
                    ed.work(
                        w,
                        cx,
                        move || merge(current, load(&path)?, surface.id),
                        move |ed, (book, key), w, cx| {
                            if ed.session.current().scenes.get(surface.id) == Some(&snapshot)
                                && ed.studio.as_ref().is_some_and(|s| {
                                    s.work.surface.is_some_and(|f| f.id == surface.id)
                                })
                            {
                                ed.invoke(Action::Change(Edit::Cards(Some(Arc::new(book)))), w, cx);
                                notify_success(key, w, cx);
                            }
                        },
                    );
                }
            }) {
                tracing::debug!("studio closed: {err:#}")
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests;
