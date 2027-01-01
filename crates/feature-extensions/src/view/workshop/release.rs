//! Offline handoff. An author confirms the exact checked archive, public details and re-encoded PNG.
use super::*;
use gpui_kit::{
    Image, ImageFormat, ObjectFit, StyledImage as _,
    component::{input::Input, switch::Switch},
    img,
};
use irori_packs::submission::{Packet, extension_review};
use std::sync::Arc;

const LABELS: [&str; 6] = [
    "settings.addons.workshop.credits",
    "addons.label.license",
    "game.compat.title",
    "settings.addons.workshop.changes",
    "settings.addons.action.permissions",
    "settings.addons.studio.dependencies",
];
struct Draft {
    access: bool,
    saved: Option<String>,
    feedback: Option<String>,
    archive: Arc<Vec<u8>>,
    fields: Vec<Entity<InputState>>,
    busy: bool,
    approved: bool,
    review: Option<Checked>,
    error: Option<String>,
}
struct Checked {
    packet: Arc<Packet>,
    image: Arc<Image>,
    details: String,
    digest: String,
}

pub(super) fn open_review(archive: Arc<Vec<u8>>, w: &mut Window, cx: &mut App) {
    let draft = cx.new(|cx| {
        let fields = LABELS
            .iter()
            .map(|label| cx.new(|cx| InputState::new(w, cx).placeholder(t(label))))
            .collect();
        Draft {
            access: false,
            saved: None,
            feedback: None,
            archive,
            fields,
            busy: false,
            approved: false,
            review: None,
            error: None,
        }
    });
    open_modal_shell(
        ModalShellSpec {
            title: t("settings.addons.workshop.review_zip"),
            width_rems: 40.,
            scroll: Some(("review-editor".into(), 29.)),
            ..Default::default()
        },
        Rc::new(move |_, _| draft.clone().into_any_element()),
        None,
        w,
        cx,
    );
}

fn metadata(values: &[String]) -> Result<serde_json::Value> {
    let [
        author,
        license,
        compatibility,
        changes,
        permission_purpose,
        deps,
    ] = values
    else {
        anyhow::bail!("incomplete metadata")
    };
    ensure!(
        values.iter().take(5).all(|v| !v.trim().is_empty()),
        "missing release details"
    );
    let dependencies: Vec<_> = deps
        .split(';')
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .collect();
    Ok(
        serde_json::json!({"author":author.trim(),"license":license.trim(),"compatibility":compatibility.trim(),
        "changes":changes.trim(),"permission_purpose":permission_purpose.trim(),"dependencies":dependencies}),
    )
}

// A local unsigned reply is informational. It never becomes part of a grant or the catalog.
fn receipt(bytes: &[u8], digest: &str, review: &serde_json::Value) -> Result<String> {
    let reply: serde_json::Value = serde_json::from_slice(bytes)?;
    ensure!(
        reply["schema"] == 1
            && reply["packet_sha256"] == digest
            && ["id", "version", "sha256"]
                .iter()
                .all(|k| review[k].is_string() && reply[k] == review[k])
            && review["author"].is_string()
            && reply["owner"] == review["author"],
        "review packet mismatch"
    );
    let field = |name: &str, max: usize| -> Result<&str> {
        reply[name]
            .as_str()
            .map(str::trim)
            .filter(|s| {
                !s.is_empty()
                    && s.chars().count() <= max
                    && !s.chars().any(|c| {
                        c.is_control()
                            || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
                    })
            })
            .context("invalid review text")
    };
    let who = field("reviewer", 128)?;
    let reason = field("reason", 512)?;
    let decision = field("decision", 32)?;
    ensure!(
        matches!(decision, "approved" | "changes-requested")
            && !who.eq_ignore_ascii_case(field("owner", 128)?),
        "invalid decision"
    );
    Ok(format!("{who} · {decision}\n{reason}"))
}

impl Draft {
    fn complete(&mut self, range: std::ops::Range<usize>, cx: &mut Context<Self>) -> bool {
        for ix in range {
            if self.fields[ix].read(cx).value().trim().is_empty() {
                self.error = Some(format!(
                    "{} · {}",
                    t("settings.addons.studio.required"),
                    t(LABELS[ix])
                ));
                cx.notify();
                return false;
            }
        }
        self.error = None;
        true
    }
    fn reply(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some((digest, review)) = self
            .saved
            .clone()
            .zip(self.review.as_ref().map(|r| r.packet.clone()))
        else {
            return;
        };
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t("settings.addons.studio.reply")),
        });
        self.busy = true;
        self.error = None;
        self.feedback = None;
        cx.notify();
        let b = backend(cx);
        cx.spawn_in(w, async move |this, cx| {
            let result = if let Ok(Ok(Some(files))) = rx.await
                && let Some(path) = files.into_iter().next()
            {
                Some(
                    b.spawn_blocking(move || {
                        let data =
                            irori_packs::validate::read_bounded_no_symlink(&path, 16 * 1024)?;
                        receipt(&data, &digest, review.review())
                    })
                    .await
                    .context("review response")
                    .and_then(|r| r),
                )
            } else {
                None
            };
            if let Err(err) = this.update(cx, move |s, cx| {
                s.busy = false;
                match result {
                    Some(Ok(text)) => s.feedback = Some(text),
                    Some(Err(e)) => s.error = Some(format!("{e:#}")),
                    None => {}
                }
                cx.notify();
            }) {
                tracing::debug!("Review closed: {err}");
            }
        })
        .detach();
    }
    fn choose_preview(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.complete(0..5, cx) {
            return;
        }
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t("settings.addons.workshop.preview")),
        });
        let zip = self.archive.clone();
        let values: Vec<_> = self
            .fields
            .iter()
            .map(|x| x.read(cx).value().to_string())
            .collect();
        self.busy = true;
        self.error = None;
        cx.notify();
        let b = backend(cx);
        cx.spawn_in(w, async move |this, cx| {
            let result = if let Ok(Ok(Some(files))) = rx.await
                && let Some(path) = files.into_iter().next()
            {
                Some(
                    b.spawn_blocking(move || -> Result<Checked> {
                        let meta = metadata(&values)?;
                        let packet = extension_review(
                            zip.as_ref().clone(),
                            meta,
                            &path,
                            dx::check_submission,
                        )?;
                        let digest = packet.confirmation()?;
                        let details = serde_json::to_string_pretty(packet.review())?;
                        let image = Arc::new(Image::from_bytes(
                            ImageFormat::Png,
                            packet.preview_png().context("missing preview")?.to_owned(),
                        ));
                        Ok(Checked {
                            packet: Arc::new(packet),
                            image,
                            details,
                            digest,
                        })
                    })
                    .await
                    .context("review")
                    .and_then(|r| r),
                )
            } else {
                None
            };
            if let Err(err) = this.update(cx, move |s, cx| {
                s.busy = false;
                match result {
                    Some(Ok(r)) => s.review = Some(r),
                    Some(Err(e)) => s.error = Some(format!("{e:#}")),
                    None => {}
                }
                cx.notify();
            }) {
                tracing::debug!("Review closed: {err}");
            }
        })
        .detach();
    }
    fn save_packet(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(review) = self.review.as_ref().filter(|_| self.approved && !self.busy) else {
            return;
        };
        let (packet, digest) = (review.packet.clone(), review.digest.clone());
        let rx = cx.prompt_for_new_path(Path::new("."), Some("extension.review.zip"));
        self.busy = true;
        self.error = None;
        cx.notify();
        let b = backend(cx);
        cx.spawn_in(w, async move |this, cx| {
            let result = if let Ok(Ok(Some(dest))) = rx.await {
                Some(
                    b.spawn_blocking(move || -> Result<String> {
                        packet.save_new(&dest, &digest)?;
                        let bytes =
                            irori_packs::validate::read_bounded_no_symlink(&dest, 9 * 1024 * 1024)?;
                        Ok(irori_extensions::sha256_hex(&bytes))
                    })
                    .await
                    .context("save review")
                    .and_then(|r| r),
                )
            } else {
                None
            };
            if let Err(err) = this.update_in(cx, move |s, w, cx| {
                s.busy = false;
                match result {
                    Some(Ok(digest)) => {
                        s.saved = Some(digest);
                        irori_ui::toast::notify_success(t("addons.label.export"), w, cx);
                    }
                    Some(Err(e)) => s.error = Some(format!("{e:#}")),
                    None => {}
                }
                cx.notify();
            }) {
                tracing::debug!("Review closed: {err}");
            }
        })
        .detach();
    }
}
impl Render for Draft {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut body = v_flex().gap_2().w_full();
        if self.busy {
            return body.child(t("shell.addons.slot.loading"));
        }
        if let Some(err) = self.error.clone() {
            body = body.child(
                div()
                    .text_sm()
                    .whitespace_normal()
                    .text_color(UiColors::of(cx).danger)
                    .child(err),
            );
        }
        let step = if self.saved.is_some() {
            4
        } else if self.review.is_some() {
            3
        } else if self.access {
            2
        } else {
            1
        };
        let title = [
            "settings.addons.workshop.metadata",
            "settings.addons.action.permissions",
            "settings.addons.workshop.review",
            "settings.addons.workshop.finish",
        ][step - 1];
        body = body.child(
            div()
                .text_sm()
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .child(format!("{step} / 4    {}", t(title))),
        );
        if let Some(digest) = &self.saved {
            body = body
                .child(
                    div()
                        .text_sm()
                        .whitespace_normal()
                        .child(t("settings.addons.studio.saved")),
                )
                .child(
                    div()
                        .text_xs()
                        .whitespace_normal()
                        .child(format!("SHA-256 · {digest}")),
                );
            if let Some(text) = &self.feedback {
                body = body.child(div().text_sm().whitespace_normal().child(text.clone()));
            }
            return body.child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        CapsuleBtn::outline("review-reply", t("settings.addons.studio.reply"))
                            .on_press(cx.listener(|s, _, w, cx| s.reply(w, cx))),
                    )
                    .child(
                        CapsuleBtn::primary("finish-review", t("settings.addons.action.close"))
                            .on_press(|_, w, cx| w.close_dialog(cx)),
                    ),
            );
        }
        if let Some(rev) = &self.review {
            body = body
                .child(
                    img(rev.image.clone())
                        .w_full()
                        .h(rems(7.))
                        .object_fit(ObjectFit::Contain),
                )
                .child(irori_ui::style::max_h_scroll(
                    "public-details",
                    rems(11.),
                    div()
                        .w_full()
                        .text_sm()
                        .whitespace_normal()
                        .child(rev.details.clone()),
                ))
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            Switch::new("rights-confirm")
                                .checked(self.approved)
                                .on_click(cx.listener(|s, value, _, cx| {
                                    s.approved = *value;
                                    cx.notify();
                                })),
                        )
                        .child(t("settings.addons.workshop.rights")),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            CapsuleBtn::ghost("correct", t("settings.addons.action.reset"))
                                .on_press(cx.listener(|s, _, _, cx| {
                                    s.approved = false;
                                    s.review = None;
                                    s.error = None;
                                    cx.notify();
                                })),
                        )
                        .child(
                            CapsuleBtn::primary("export-review", t("addons.label.export"))
                                .off(!self.approved)
                                .on_press(cx.listener(|s, _, w, cx| s.save_packet(w, cx))),
                        ),
                );
        } else {
            body = body.child(
                div()
                    .text_sm()
                    .whitespace_normal()
                    .child(t("settings.addons.workshop.private_text")),
            );
            for (ix, x) in self
                .fields
                .iter()
                .enumerate()
                .skip(if self.access { 3 } else { 0 })
                .take(3)
            {
                let label = if ix == 2 {
                    format!("{} (>=1.7.1)", t(LABELS[ix]))
                } else if ix == 5 {
                    format!("{} · community.demo@^1.0.0", t(LABELS[ix]))
                } else {
                    t(LABELS[ix]).to_string()
                };
                body = body
                    .child(div().text_xs().child(label))
                    .child(Input::new(x));
            }
            body = if self.access {
                body.child(
                    h_flex()
                        .gap_2()
                        .child(
                            CapsuleBtn::ghost("back-metadata", t("ui.tour.back")).on_press(
                                cx.listener(|s, _, _, cx| {
                                    s.access = false;
                                    s.error = None;
                                    cx.notify();
                                }),
                            ),
                        )
                        .child(
                            CapsuleBtn::primary(
                                "preview-screenshot",
                                t("settings.addons.workshop.preview"),
                            )
                            .on_press(cx.listener(|s, _, w, cx| s.choose_preview(w, cx))),
                        ),
                )
            } else {
                body.child(
                    CapsuleBtn::primary("to-access", t("settings.addons.workshop.next")).on_press(
                        cx.listener(|s, _, _, cx| {
                            if s.complete(0..3, cx) {
                                s.access = true;
                                cx.notify();
                            }
                        }),
                    ),
                )
            };
        }
        body
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn receipt_matches_exact_packet_and_is_plain_text() {
        let review = json!({"id":"demo","version":"1.0.0","author":"D","sha256":"zip"});
        let reply = json!({"schema":1,"id":"demo","version":"1.0.0","owner":"D","sha256":"zip","packet_sha256":"packet",
            "reviewer":"R","decision":"changes-requested","reason":"Revise credits"});
        let parse = |v: &serde_json::Value, d: &str| receipt(v.to_string().as_bytes(), d, &review);
        assert!(parse(&reply, "packet").is_ok());
        assert!(parse(&reply, "other").is_err());
        for (field, value) in [
            ("version", "1.1.0"),
            ("sha256", "bad"),
            ("reviewer", "d"),
            ("reason", "\u{202e}"),
            ("decision", "install"),
        ] {
            let mut v = reply.clone();
            v[field] = json!(value);
            assert!(parse(&v, "packet").is_err());
        }
    }
    #[test]
    fn dependency_ranges_and_required_release_fields() {
        let mut values =
            ["D", "MIT", ">=1", "Changes", "Access", "a@>=1, <2; b@^3"].map(String::from);
        assert_eq!(
            metadata(&values).unwrap()["dependencies"],
            json!(["a@>=1, <2", "b@^3"])
        );
        values[2] = " ".into();
        assert!(metadata(&values).is_err());
    }
}
