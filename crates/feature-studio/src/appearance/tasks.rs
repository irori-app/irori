use super::*;

impl Sheet {
    /// One pending operation. Detached work can only update this dialog,
    /// never a later instance in the same window.
    pub(super) fn work<T: Send + 'static>(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
        job: impl FnOnce() -> Result<T> + Send + 'static,
        accept: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if self.busy {
            return;
        }
        self.stop_preview();
        self.busy = true;
        cx.notify();
        let b = backend(cx);
        let task = crate::host::run(cx, async move { b.spawn_blocking(job).await? });
        cx.spawn_in(w, async move |this, cx| {
            let result = task.await;
            if let Err(err) = this.update_in(cx, move |sheet, w, cx| {
                sheet.busy = false;
                match result {
                    Ok(value) => accept(sheet, value, w, cx),
                    Err(err) => notify_error(t("addons.share.wrong"), &err, w, cx),
                }
                cx.notify();
            }) {
                tracing::debug!("share closed: {err:#}");
            }
        })
        .detach();
    }

    pub(super) fn pick(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(kind) = self.adding else {
            return;
        };
        let credit = self.credit.read(cx).value().to_string();
        let license = self.license.read(cx).value().to_string();
        let rights = self.rights;
        if self.busy || !rights {
            return;
        }
        self.stop_preview();
        self.pick_path(
            t("addons.share.added"),
            false,
            w,
            cx,
            move |sheet, path, w, cx| {
                sheet.work(
                    w,
                    cx,
                    move || Attachment::read(kind, &path, &credit, &license, rights),
                    move |sheet, file, _, cx| {
                        sheet.session.change(|d| {
                            d.files.retain(|f| f.kind() != kind);
                            d.files.push(file);
                        });
                        sheet.edit(cx);
                    },
                );
            },
        );
    }

    /// Busy covers both the system picker and any work started by its callback.
    /// Closing the sheet before selection must never update a later dialog.
    pub(super) fn pick_path(
        &mut self,
        prompt: SharedString,
        folder: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
        accept: impl FnOnce(&mut Self, std::path::PathBuf, &mut Window, &mut Context<Self>) + 'static,
    ) {
        self.busy = true;
        cx.notify();
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: !folder,
            directories: folder,
            multiple: false,
            prompt: Some(prompt),
        });
        cx.spawn_in(w, async move |this, cx| {
            let result = rx.await;
            if let Err(err) = this.update_in(cx, move |sheet, w, cx| {
                sheet.busy = false;
                cx.notify();
                if let Ok(Ok(Some(paths))) = result
                    && let Some(path) = paths.into_iter().next()
                {
                    accept(sheet, path, w, cx);
                }
            }) {
                tracing::debug!("file picker closed: {err:#}");
            }
        })
        .detach();
    }

    pub(super) fn save(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(file) = self.ready.as_ref().map(|r| r.file.clone()) else {
            return;
        };
        if self.busy {
            return;
        }
        self.stop_preview();
        self.busy = true;
        cx.notify();
        let rx = cx.prompt_for_new_path(Path::new("."), Some(&file.filename()));
        cx.spawn_in(w, async move |this, cx| {
            let result = rx.await;
            if let Err(err) = this.update_in(cx, move |sheet, w, cx| {
                sheet.busy = false;
                cx.notify();
                let Ok(Ok(Some(path))) = result else {
                    return;
                };
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                sheet.work(
                    w,
                    cx,
                    move || file.save_new(&path),
                    move |_, (), w, cx| {
                        w.close_dialog(cx);
                        notify_success(name, w, cx);
                    },
                );
            }) {
                tracing::debug!("save picker closed: {err:#}");
            }
        })
        .detach();
    }
}
