//! File operations run on workers. Opening a file never activates a profile.
//! Adding the reviewed copy stages a new name in the same cancellable dialog.
use super::*;
use anyhow::Result;
use gpui_kit::PathPromptOptions;
use irori_packs::share::profile::Review;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

impl Dialog {
    pub(super) fn exchange(&self, cx: &Context<Self>) -> AnyElement {
        let export = cx.entity();
        let import = cx.entity();
        h_flex()
            .w_full()
            .gap_1()
            .flex_wrap()
            .child(div().text_sm().child(t("addons.mix.copy")))
            .child(
                CapsuleBtn::outline("mix-export", t("settings.mods_quick.export"))
                    .md()
                    .debug("mix-export")
                    .off(self.busy)
                    .on_press(move |_, w, cx| export.update(cx, |d, cx| d.inspect(None, w, cx))),
            )
            .child(
                CapsuleBtn::outline("mix-import", t("settings.mods_quick.import"))
                    .md()
                    .debug("mix-import")
                    .off(self.busy || self.list.entries.len() >= MAX_THEME_PROFILES)
                    .on_press(move |_, w, cx| import.update(cx, |d, cx| d.pick_copy(w, cx))),
            )
            .into_any_element()
    }

    pub(super) fn transfer<T: Send + 'static>(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
        job: impl FnOnce() -> Result<T> + Send + 'static,
        accept: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) {
        self.busy = true;
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.spawn_blocking(job).await? });
        cx.spawn_in(w, async move |this, cx| {
            let result = task.await;
            if let Err(err) = this.update_in(cx, move |d, w, cx| {
                d.busy = false;
                match result {
                    Ok(value) => accept(d, value, w, cx),
                    Err(err) => notify_error(t("addons.mix.copy"), &err, w, cx),
                }
                cx.notify();
            }) {
                tracing::debug!("profile transfer closed: {err:#}");
            }
        })
        .detach();
    }

    fn pick_copy(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        cx.notify();
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t("addons.mix.copy")),
        });
        cx.spawn_in(w, async move |this, cx| {
            let result = rx.await;
            if let Err(err) = this.update_in(cx, move |d, w, cx| {
                d.busy = false;
                cx.notify();
                if let Ok(Ok(Some(paths))) = result
                    && let Some(path) = paths.into_iter().next()
                {
                    d.inspect(Some(path), w, cx);
                }
            }) {
                tracing::debug!("profile picker closed: {err:#}");
            }
        })
        .detach();
    }

    pub(super) fn inspect(
        &mut self,
        path: Option<PathBuf>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy {
            return;
        }
        let selected = self.list.selected().clone();
        let packs = backend(cx).packs.clone();
        let screens = irori_ui::theme_registry::screens(cx)
            .into_iter()
            .flat_map(|r| r.editable())
            .map(|s| s.id)
            .collect::<Vec<_>>();
        self.transfer(
            w,
            cx,
            move || match path {
                None => Review::export(&packs, &selected, &screens),
                Some(path) => Review::open(&packs, &path, &screens),
            },
            |d, review, w, cx| {
                if !review.can_save() {
                    let prefix = t("addons.mix.copy");
                    let value = (1..=MAX_THEME_PROFILES + 1)
                        .map(|n| format!("{prefix} {n}"))
                        .find(|s| d.list.can_name(s, None))
                        .unwrap_or_default();
                    d.name.update(cx, |n, cx| n.set_value(value, w, cx));
                }
                d.review = Some(Arc::new(review));
            },
        );
    }

    fn accept_copy(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(review) = self.review.clone() else {
            return;
        };
        if self.busy {
            return;
        }
        if review.inventory != backend(cx).packs.inventory_revision() {
            notify_error(
                t("addons.mix.copy"),
                &anyhow::anyhow!("{}", t("addons.mix.conflict")),
                w,
                cx,
            );
            return;
        }
        if review.can_save() {
            self.save_copy(review, w, cx);
            return;
        }
        let value = self.name.read(cx).value().to_string();
        let name = value.trim();
        if !self.list.can_name(name, None) || self.list.entries.len() >= MAX_THEME_PROFILES {
            return;
        }
        let mut profile = review.profile.clone();
        profile.name = name.into();
        self.list.alternate = None;
        self.list.selected = Some(self.list.entries.len());
        self.list.entries.push(profile);
        self.imported = Some(review.inventory);
        self.expanded = None;
        self.autosave = false;
        self.name
            .update(cx, |n, cx| n.set_value(String::new(), w, cx));
        self.review = None;
        cx.notify();
    }

    fn save_copy(&mut self, review: Arc<Review>, w: &mut Window, cx: &mut Context<Self>) {
        self.busy = true;
        cx.notify();
        let rx = cx.prompt_for_new_path(Path::new("."), Some("Irori.irori-profile.json"));
        cx.spawn_in(w, async move |this, cx| {
            let result = rx.await;
            if let Err(err) = this.update_in(cx, move |d, w, cx| {
                d.busy = false;
                cx.notify();
                if let Ok(Ok(Some(path))) = result {
                    d.transfer(
                        w,
                        cx,
                        move || review.save_new(&path),
                        |d, _, w, cx| {
                            d.review = None;
                            notify_success(t("addons.mix.copy"), w, cx);
                        },
                    );
                }
            }) {
                tracing::debug!("profile export closed: {err:#}");
            }
        })
        .detach();
    }

    pub(super) fn review_copy(&self, file: &Review, cx: &Context<Self>) -> AnyElement {
        let export = file.can_save();
        let mut body = v_flex()
            .w_full()
            .gap_2()
            .child(format!("{} · {} B", t("addons.mix.copy"), file.bytes))
            .child(
                div()
                    .text_sm()
                    .whitespace_normal()
                    .child(t("addons.mix.content")),
            )
            .child(format!(
                "{} {} · {} {}",
                t("addons.mix.references"),
                file.sources.len(),
                t("addons.mix.excluded"),
                file.excluded
            ));
        for slot in &file.excluded_slots {
            body = body.child(div().text_sm().child(format!(
                "{} → {}",
                slot_label(*slot),
                t("settings.addons.slots.default_option")
            )));
        }
        for item in &file.sources {
            let mut line = format!(
                "{} {} · {} B · {}",
                item.id,
                item.version,
                item.bytes,
                item.license.as_deref().unwrap_or("—")
            );
            if !item.available {
                line.push_str(&format!(
                    " · {} → {}",
                    t("addons.mix.missing"),
                    t("settings.addons.slots.default_option")
                ));
            }
            body = body.child(div().text_sm().whitespace_normal().child(line));
        }
        if !export {
            body = body.child(Input::new(&self.name).disabled(self.busy));
        }
        let accept = cx.entity();
        let back = cx.entity();
        let invalid = !export && !self.list.can_name(self.name.read(cx).value().trim(), None);
        body.child(
            h_flex()
                .gap_1()
                .flex_wrap()
                .child(
                    CapsuleBtn::outline("mix-back", t("ui.settings_transfer.back"))
                        .md()
                        .debug("mix-back")
                        .off(self.busy)
                        .on_press(move |_, _, cx| {
                            back.update(cx, |d, cx| {
                                d.review = None;
                                cx.notify();
                            })
                        }),
                )
                .child(
                    CapsuleBtn::primary(
                        "mix-accept",
                        t(if export {
                            "settings.common.save"
                        } else {
                            "settings.common.add"
                        }),
                    )
                    .md()
                    .debug("mix-accept")
                    .off(self.busy || invalid)
                    .on_press(move |_, w, cx| accept.update(cx, |d, cx| d.accept_copy(w, cx))),
                ),
        )
        .into_any_element()
    }
}
