use super::*;

impl Sheet {
    fn propose(&mut self, name: SharedString, d: Design, w: &mut Window, cx: &mut Context<Self>) {
        let label = self.name.read(cx).value();
        if self.session.current() != self.session.original()
            || (!label.is_empty() && label.as_ref() != self.session.current().draft.name)
        {
            if let Some(s) = &mut self.studio {
                s.pending = Some((name, d));
            }
            cx.notify();
        } else {
            self.begin(name, d, w, cx);
        }
    }
    fn begin(&mut self, name: SharedString, d: Design, w: &mut Window, cx: &mut Context<Self>) {
        self.has_screen = true;
        self.name
            .update(cx, |v, cx| v.set_value(d.draft.name.clone(), w, cx));
        self.session = Session::new(d);
        if let Some(s) = &mut self.studio {
            s.source = name;
            s.restore_media = false;
            s.pending = None;
            s.choices = None;
        }
        self.edit(cx);
    }
    fn copies(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        self.work(
            w,
            cx,
            move || {
                Ok(b.packs
                    .inventory()
                    .entries()
                    .iter()
                    .filter_map(|entry| {
                        let m = &entry.manifest;
                        Some((format!("{} · {}", m.name, m.id), Design::copy(m).ok()?))
                    })
                    .collect())
            },
            |ed, items, _, _| {
                if let Some(s) = &mut ed.studio {
                    s.choices = Some(items);
                }
            },
        );
    }

    pub(super) fn projects(&self, s: &State, cx: &mut Context<Self>) -> AnyElement {
        let mut body = v_flex().w_full().gap_2();
        let a = cx.entity();
        let b = a.clone();
        let c = b.clone();
        if let Some((name, _)) = &s.pending {
            return body
                .child(muted(
                    cx,
                    format!("{} · {}", t("addons.studio.replace"), name),
                ))
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            CapsuleBtn::outline("studio-no", t("settings.common.cancel"))
                                .debug("studio-no")
                                .on_press(move |_, _, cx| {
                                    a.update(cx, |ed, cx| {
                                        if let Some(s) = &mut ed.studio {
                                            s.pending = None;
                                        }
                                        cx.notify();
                                    })
                                }),
                        )
                        .child(
                            CapsuleBtn::primary("studio-yes", t("settings.addons.action.apply"))
                                .debug("studio-yes")
                                .on_press(move |_, w, cx| {
                                    b.update(cx, |ed, cx| {
                                        if let Some((name, d)) =
                                            ed.studio.as_mut().and_then(|s| s.pending.take())
                                        {
                                            ed.begin(name, d, w, cx);
                                        }
                                    })
                                }),
                        ),
                )
                .into_any_element();
        }
        let current = s.current.clone();
        body = body.child(
            h_flex()
                .flex_wrap()
                .gap_1()
                .child(
                    CapsuleBtn::outline("studio-current", t("ui.exe_picker.badge_current"))
                        .debug("studio-current")
                        .off(self.busy)
                        .on_press(move |_, w, cx| {
                            a.update(cx, |ed, cx| {
                                ed.propose(t("ui.exe_picker.badge_current"), current.clone(), w, cx)
                            })
                        }),
                )
                .child(
                    CapsuleBtn::outline("studio-template", "Aurora".into())
                        .debug("studio-template")
                        .off(self.busy)
                        .on_press(move |_, w, cx| {
                            b.update(cx, |ed, cx| {
                                ed.work(w, cx, Design::template, |ed, d, w, cx| {
                                    ed.propose("Aurora".into(), d, w, cx)
                                })
                            })
                        }),
                )
                .child(
                    button("studio-copy", t("addons.studio.copy"), s.choices.is_some())
                        .off(self.busy)
                        .on_press(move |_, w, cx| {
                            c.update(cx, |ed, cx| {
                                if ed.studio.as_mut().and_then(|s| s.choices.take()).is_some() {
                                    cx.notify();
                                } else {
                                    ed.copies(w, cx);
                                }
                            })
                        }),
                ),
        );
        if let Some(items) = &s.choices {
            let mut list = h_flex().gap_1().flex_wrap();
            if items.is_empty() {
                list = list.child(muted(cx, t("addons.studio.no_copy")));
            }
            for (i, (name, d)) in items.iter().enumerate() {
                let v = cx.entity();
                let id = format!("studio-copy-{i}");
                let label = SharedString::from(name.clone());
                let design = d.clone();
                let mut button = CapsuleBtn::new(
                    ElementId::Name(id.clone().into()),
                    CapsuleBtnVariant::Outline,
                );
                button.label = Some(label.clone());
                list = list.child(button.debug(id).off(self.busy).on_press(move |_, w, cx| {
                    v.update(cx, |ed, cx| {
                        ed.propose(label.clone(), design.clone(), w, cx)
                    })
                }));
            }
            body = body.child(list);
        }
        let open = cx.entity();
        let include = open.clone();
        body.child(
            h_flex()
                .flex_wrap()
                .gap_1()
                .child(
                    CapsuleBtn::outline("studio-load", t("addons.studio.open"))
                        .debug("studio-load")
                        .off(self.busy)
                        .on_press(move |_, w, cx| open.update(cx, |ed, cx| ed.load_draft(w, cx))),
                )
                .child(
                    button(
                        "studio-files",
                        format!(
                            "{} {}",
                            if s.restore_media { "✓" } else { "○" },
                            t("addons.studio.restore")
                        )
                        .into(),
                        s.restore_media,
                    )
                    .off(self.busy)
                    .on_press(move |_, _, cx| {
                        include.update(cx, |ed, cx| {
                            if let Some(s) = &mut ed.studio {
                                s.restore_media = !s.restore_media;
                            }
                            cx.notify();
                        })
                    }),
                ),
        )
        .child(self.choose(cx))
        .into_any_element()
    }
    fn load_draft(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let files = self
            .studio
            .as_mut()
            .is_some_and(|s| std::mem::take(&mut s.restore_media));
        self.busy = true;
        cx.notify();
        let rx = cx.prompt_for_paths(PathPromptOptions {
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
                    ed.work(
                        w,
                        cx,
                        move || Design::load(&path, files),
                        |ed, d, w, cx| ed.propose(t("addons.studio.project"), d, w, cx),
                    );
                }
            }) {
                tracing::debug!("studio closed: {err:#}");
            }
        })
        .detach();
    }
    pub(in crate::appearance) fn save_draft(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let mut d = self.session.current().clone();
        d.draft.name = self.name.read(cx).value().to_string();
        self.save_file("theme.irori-draft", move |p| d.save_new(p), w, cx);
    }
    pub(super) fn save_file(
        &mut self,
        suggested: &str,
        save: impl FnOnce(&Path) -> Result<()> + Send + 'static,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy {
            return;
        }
        self.busy = true;
        cx.notify();
        let rx = cx.prompt_for_new_path(Path::new("."), Some(suggested));
        cx.spawn_in(w, async move |this, cx| {
            let result = rx.await;
            if let Err(err) = this.update_in(cx, move |ed, w, cx| {
                ed.busy = false;
                cx.notify();
                if let Ok(Ok(Some(path))) = result {
                    let name = path
                        .file_name()
                        .map(|f| f.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    ed.work(
                        w,
                        cx,
                        move || save(&path),
                        move |_, (), w, cx| notify_success(name, w, cx),
                    );
                }
            }) {
                tracing::debug!("studio closed: {err:#}");
            }
        })
        .detach();
    }
}
