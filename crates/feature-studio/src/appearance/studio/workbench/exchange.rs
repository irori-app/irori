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
        self.pick_path(
            t("addons.studio.open"),
            false,
            w,
            cx,
            move |ed, path, w, cx| {
                let Some(snapshot) = ed.session.current().scenes.get(surface.id).cloned() else {
                    return;
                };
                let current = snapshot.cards.as_deref().cloned().unwrap_or_default();
                ed.work(
                    w,
                    cx,
                    move || merge(current, load(&path)?, surface.id),
                    move |ed, (book, key), w, cx| {
                        if ed.session.current().scenes.get(surface.id) == Some(&snapshot)
                            && ed
                                .studio
                                .as_ref()
                                .is_some_and(|s| s.work.surface.is_some_and(|f| f.id == surface.id))
                        {
                            ed.invoke(Action::Change(Edit::Cards(Some(Arc::new(book)))), w, cx);
                            notify_success(key, w, cx);
                        }
                    },
                );
            },
        );
    }
}

#[cfg(test)]
mod tests;
