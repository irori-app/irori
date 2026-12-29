//! Prepare a local submission, never POST or approve a catalog entry here.
use super::*;
use irori_packs::submission::Packet;

pub(super) struct Release {
    name: Entity<InputState>,
    license: Entity<InputState>,
    notes: Entity<InputState>,
    packet: Option<(Arc<Packet>, String)>,
}
fn minimum() -> String {
    format!(">={}", env!("CARGO_PKG_VERSION"))
}

impl Sheet {
    fn release(&self) -> Option<&Release> {
        self.studio.as_ref()?.release.as_ref()
    }

    pub(in crate::appearance) fn release_button(&self, cx: &Context<Self>) -> AnyElement {
        let v = cx.entity();
        CapsuleBtn::outline("studio-release", t("addons.studio.prepare"))
            .debug("studio-release")
            .off(self.busy || !self.ready.as_ref().is_some_and(|r| r.passed))
            .on_press(move |_, w, cx| {
                v.update(cx, |ed, cx| {
                    if let Some(s) = &mut ed.studio {
                        let name = cx.new(|cx| {
                            InputState::new(w, cx).placeholder(t("addons.studio.creator"))
                        });
                        name.focus_handle(cx).focus(w, cx);
                        s.release = Some(Release {
                            name,
                            license: cx.new(|cx| InputState::new(w, cx).placeholder("CC0-1.0")),
                            notes: cx.new(|cx| {
                                InputState::new(w, cx).placeholder(t("addons.studio.notes"))
                            }),
                            packet: None,
                        });
                        cx.notify();
                    }
                })
            })
            .into_any_element()
    }

    fn prepare(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.release() else { return };
        let Some(r) = self.ready.as_ref().filter(|r| r.passed) else {
            return;
        };
        for (field, input) in [
            ("author", &form.name),
            ("license", &form.license),
            ("changes", &form.notes),
        ] {
            if let Err(error) = irori_packs::public_text::field(field, &input.read(cx).value()) {
                input.focus_handle(cx).focus(w, cx);
                notify_error(t("addons.share.private_text"), &error, w, cx);
                return;
            }
        }
        let file = r.file.clone();
        let author = form.name.read(cx).value().to_string();
        let license = form.license.read(cx).value().to_string();
        let notes = form.notes.read(cx).value().to_string();
        self.work(
            w,
            cx,
            move || {
                let p = file.prepare_submission(author, license, minimum(), notes)?;
                let confirm = p.confirmation()?;
                Ok((Arc::new(p), confirm))
            },
            |ed, pair, _, _| {
                if let Some(form) = ed.studio.as_mut().and_then(|s| s.release.as_mut()) {
                    form.packet = Some(pair);
                }
            },
        );
    }

    pub(in crate::appearance) fn release_footer(
        view: &Entity<Self>,
        cx: &App,
    ) -> Option<AnyElement> {
        let ed = view.read(cx);
        let form = ed.release()?;
        let back = view.clone();
        let action = view.clone();
        let edit = CapsuleBtn::ghost("release-back", t("settings.common.cancel"))
            .debug("release-back")
            .off(ed.busy)
            .on_press(move |_, _, cx| {
                back.update(cx, |ed, cx| {
                    if let Some(s) = &mut ed.studio
                        && let Some(form) = &mut s.release
                        && form.packet.take().is_none()
                    {
                        s.release = None;
                    }
                    cx.notify();
                })
            });
        let next = if let Some((packet, digest)) = &form.packet {
            let p = packet.clone();
            let hash = digest.clone();
            CapsuleBtn::primary("release-save", t("settings.common.save"))
                .debug("release-save")
                .on_press(move |_, w, cx| {
                    let p = p.clone();
                    let hash = hash.clone();
                    action.update(cx, |ed, cx| {
                        ed.save_file(
                            "theme.review.zip",
                            move |path| p.save_new(path, &hash),
                            w,
                            cx,
                        )
                    });
                })
        } else {
            CapsuleBtn::primary("release-review", t("addons.studio.prepare"))
                .debug("release-review")
                .on_press(move |_, w, cx| action.update(cx, |ed, cx| ed.prepare(w, cx)))
        };
        Some(modal_footer(
            None,
            vec![
                edit.into_any_element(),
                next.busy(ed.busy).into_any_element(),
            ],
            cx,
        ))
    }

    pub(in crate::appearance) fn release_page(&self, cx: &App) -> Option<AnyElement> {
        let form = self.release()?;
        let mut body = v_flex()
            .gap_2()
            .w_full()
            .min_w_0()
            .child(t("addons.studio.prepare"))
            .child(muted(cx, t("addons.studio.offline")))
            .child(muted(cx, format!("Irori {}", minimum())));
        if let Some((p, _)) = &form.packet {
            // Wrap hashes and long unbroken filenames without cutting the digest.
            if let Some(review) = p.review().as_object() {
                for (key, value) in review {
                    let text = value
                        .as_str()
                        .map(str::to_owned)
                        .unwrap_or_else(|| value.to_string());
                    let mut wrapped = String::new();
                    for (i, c) in text.chars().enumerate() {
                        if i > 0 && i % 24 == 0 {
                            wrapped.push('\u{200b}');
                        }
                        wrapped.push(c);
                    }
                    body = body.child(
                        v_flex()
                            .w_full()
                            .child(muted(cx, key.clone()))
                            .child(div().text_sm().whitespace_normal().child(wrapped)),
                    );
                }
            }
        } else {
            for (name, input) in [
                ("addons.studio.creator", &form.name),
                ("manage.mod_store.detail.license", &form.license),
                ("addons.studio.notes", &form.notes),
            ] {
                body = body
                    .child(muted(cx, t(name)))
                    .child(Input::new(input).disabled(self.busy));
            }
        }
        Some(body.into_any_element())
    }
}

#[cfg(test)]
impl Sheet {
    pub(in crate::appearance) fn fill_release(&self, w: &mut Window, cx: &mut Context<Self>) {
        let form = self.release().unwrap();
        for (input, label) in [
            (&form.name, "Studio"),
            (&form.license, "MIT"),
            (&form.notes, "First release"),
        ] {
            input.update(cx, |v, cx| v.set_value(label, w, cx));
        }
    }
    pub(in crate::appearance) fn packet_matches(&self) -> bool {
        let (p, digest) = self.release().unwrap().packet.as_ref().unwrap();
        p.review()["sha256"] == self.ready.as_ref().unwrap().file.digest()
            && p.review()["version"] == self.ready.as_ref().unwrap().file.manifest().version
            && digest == &p.confirmation().unwrap()
    }
}
