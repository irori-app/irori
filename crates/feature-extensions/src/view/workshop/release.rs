//! Offline handoff. An author confirms the exact checked archive, public details and re-encoded PNG.
use super::*;
use gpui_kit::{
    Image, ImageFormat, ObjectFit, StyledImage as _,
    component::{input::Input, switch::Switch},
    img,
};
use irori_packs::submission::{Packet, extension_review};
use std::sync::Arc;

const LABELS: [&str; 5] = [
    "addons.share.credits",
    "addons.label.license",
    "game.compat.title",
    "addons.share.changes",
    "settings.addons.action.permissions",
];
struct Draft {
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
            title: t("addons.share.review"),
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

impl Draft {
    fn choose_preview(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t("addons.label.preview")),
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
        cx.spawn_in(w,async move|this,cx|{
            let result=if let Ok(Ok(Some(files)))=rx.await && let Some(path)=files.into_iter().next(){
                Some(b.spawn_blocking(move||->Result<Checked>{
                    let meta=serde_json::json!({"author":values[0],"license":values[1],"compatibility":values[2],
                        "changes":values[3],"permission_purpose":values[4],"dependencies":[]});
                    let packet=extension_review(zip.as_ref().clone(),meta,&path,dx::check_submission)?;
                    let digest=packet.confirmation()?;
                    let details=serde_json::to_string_pretty(packet.review())?;
                    let image=Arc::new(Image::from_bytes(ImageFormat::Png,packet.preview_png().context("missing preview")?.to_owned()));
                    Ok(Checked{packet:Arc::new(packet),image,details,digest})
                }).await.context("review").and_then(|r|r))
            }else{None};
            if let Err(err)=this.update(cx,move|s,cx|{
                s.busy=false;
                match result{
                    Some(Ok(r))=>s.review=Some(r),
                    Some(Err(e))=>s.error=Some(format!("{e:#}")),
                    None=>{}
                }
                cx.notify();
            }){tracing::debug!("Review closed: {err}");}
        }).detach();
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
                    b.spawn_blocking(move || packet.save_new(&dest, &digest))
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
                    Some(Ok(())) => {
                        w.close_dialog(cx);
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
                        .child(t("addons.share.rights")),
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
                    .child(t("addons.share.private_text")),
            );
            for (ix, x) in self.fields.iter().enumerate() {
                let label = if ix == 2 {
                    format!("{} (>=1.7.1)", t(LABELS[ix]))
                } else {
                    t(LABELS[ix]).to_string()
                };
                body = body
                    .child(div().text_xs().child(label))
                    .child(Input::new(x));
            }
            body = body.child(
                CapsuleBtn::outline("preview-screenshot", t("addons.label.preview"))
                    .on_press(cx.listener(|s, _, w, cx| s.choose_preview(w, cx))),
            );
        }
        body
    }
}
