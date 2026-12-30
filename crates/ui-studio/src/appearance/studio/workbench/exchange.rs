//! Offline exchange. Import adds a definition for review. Only picking a
//! definition changes its binding. Never overwrite another author's source.
use super::*;
use anyhow::{Context as _, ensure};
use irori_packs::share::{load_card as load, save_card};
use scenes::templates::{Templates, validate};

pub(super) fn extract(book: &Templates, key: &str) -> anyhow::Result<Templates> {
    let recipe = book.definitions.get(key).context("missing component")?;
    let mut card = Templates::default();
    for id in recipe.on.values() {
        card.sequences.insert(
            id.clone(),
            book.sequences.get(id).context("missing sequence")?.clone(),
        );
    }
    card.definitions.insert(key.to_owned(), recipe.clone());
    Ok(card)
}

fn free_key<T: PartialEq>(
    map: &std::collections::BTreeMap<String, T>,
    key: &str,
    item: &T,
) -> String {
    if map.get(key).is_none_or(|v| v == item) {
        return key.to_owned();
    }
    let mut n = 2;
    loop {
        let candidate = format!("{}-{n}", key.chars().take(40).collect::<String>());
        if map.get(&candidate).is_none_or(|v| v == item) {
            return candidate;
        }
        n += 1;
    }
}

pub(super) fn merge(
    mut book: Templates,
    card: Templates,
    id: &str,
) -> anyhow::Result<(Templates, String)> {
    validate(&card, id)?;
    ensure!(
        card.layouts.is_empty()
            && card.definitions.len() == 1
            && card.sections.is_empty()
            && card.bindings.is_empty(),
        "expected one .irori-card"
    );
    let (key, mut r) = card
        .definitions
        .into_iter()
        .next()
        .context("missing definition")?;
    for name in Arc::make_mut(&mut r).on.values_mut() {
        let rule = &card.sequences[name.as_str()];
        *name = free_key(&book.sequences, name, rule);
        book.sequences.insert(name.clone(), rule.clone());
    }
    let key = free_key(&book.definitions, &key, &r);
    book.definitions.insert(key.clone(), r);
    validate(&book, id)?;
    Ok((book, key))
}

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
