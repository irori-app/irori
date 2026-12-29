//! Manage declarative packs and inspect the local extension supervisor.
use super::*;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{PathPromptOptions, component::button::ButtonVariants as _};
use irori_packs::{
    PackInventory,
    local::{LocalReview, ReviewedPack, review_local_source},
};
use irori_ui::components::{CapsuleTab, CapsuleTabs};
use irori_ui::surface::{hairline, icon_halo, surface};
use std::path::PathBuf;
use std::sync::Arc;

enum Operation {
    Read,
    Inspect(PathBuf),
    Install(Arc<ReviewedPack>),
    Remove(String),
}

#[derive(Default)]
pub(super) struct Addons {
    filter: usize,
    installed: Option<Arc<PackInventory>>,
    busy: bool,
    failed: bool,
    review: Option<(PathBuf, Arc<ReviewedPack>)>,
    removing: Option<String>,
}

impl Addons {
    pub(super) fn refresh(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.busy && self.review.is_none() && self.removing.is_none() {
            self.perform(Operation::Read, w, cx);
        }
    }

    fn pick(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t("settings.addons.packs.import_zip_prompt")),
        });
        cx.spawn_in(w, async move |this, cx| {
            let picked = rx.await;
            if let Err(error) = this.update_in(cx, |this, w, cx| match picked {
                Ok(Ok(paths)) => {
                    if let Some(p) = paths.into_iter().flatten().next() {
                        this.perform(Operation::Inspect(p), w, cx);
                    }
                }
                _ => {
                    this.failed = true;
                    cx.notify();
                }
            }) {
                tracing::debug!(%error,"file picker closed with add-ons panel");
            }
        })
        .detach();
    }

    fn perform(&mut self, op: Operation, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.failed = false;
        self.removing = None;
        let packs = backend(cx).packs.clone();
        let task = irori_ui::state::run_infallible(cx, async move {
            tokio::task::spawn_blocking(move || -> anyhow::Result<_> {
                let mut review = None;
                match op {
                    Operation::Read => {}
                    Operation::Inspect(p) => {
                        let LocalReview::Pack(candidate) = review_local_source(&p)? else {
                            anyhow::bail!("expected a valid pack");
                        };
                        candidate.ensure_available(&packs)?;
                        review = Some((p, candidate));
                    }
                    Operation::Install(candidate) => {
                        candidate.install(&packs)?;
                    }
                    Operation::Remove(id) => packs.uninstall(&id)?,
                }
                Ok((packs.inventory(), review))
            })
            .await
        });
        cx.spawn_in(w, async move |this, cx| {
            let result = task.await;
            if let Err(error) = this.update(cx, |this, cx| {
                this.busy = false;
                if let Some(Ok(Ok((installed, review)))) = result {
                    this.installed = Some(installed);
                    this.review = review;
                } else {
                    this.failed = true;
                }
                cx.notify();
            }) {
                tracing::debug!(%error,"add-ons panel closed");
            }
        })
        .detach();
        cx.notify();
    }

    fn packs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut card = surface(cx).child(
            h_flex()
                .gap_2()
                .child(icon_halo(
                    IconName::Package,
                    cx.theme().primary,
                    rems(2.),
                    cx,
                ))
                .child(t("settings.addons.packs")),
        );
        let installed = self.installed.as_ref().map_or(&[][..], |i| i.entries());
        if installed.is_empty() && !self.busy {
            card = card.child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(t("settings.addons.empty")),
            );
        }
        for (i, pack) in installed.iter().enumerate() {
            let m = &pack.manifest;
            let id = m.id.clone();
            let mut row = h_flex().gap_2().flex_wrap().child(
                v_flex().flex_1().min_w_0().child(m.name.clone()).child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(format!("{} · {}", m.id, m.version)),
                ),
            );
            if self.removing.as_ref() == Some(&id) {
                row = row
                    .child(
                        Button::new("addons-keep")
                            .label(t("settings.common.cancel"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.removing = None;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("addons-delete")
                            .danger()
                            .label(t("settings.addons.delete"))
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.perform(Operation::Remove(id.clone()), w, cx)
                            })),
                    );
            } else {
                row = row.child(
                    Button::new(("addons-remove", i))
                        .small()
                        .disabled(self.busy || self.review.is_some())
                        .label(t("settings.common.remove"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.removing = Some(id.clone());
                            cx.notify();
                        })),
                );
            }
            card = card.child(hairline(cx)).child(row);
        }
        card
    }

    fn extensions(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let b = backend(cx);
        let mut card = surface(cx).child(
            h_flex()
                .gap_2()
                .child(icon_halo(
                    IconName::Puzzle,
                    cx.theme().primary,
                    rems(2.),
                    cx,
                ))
                .child(t("settings.addons.extensions")),
        );
        let blocked = b.ext_host.auto_disabled_extensions();
        if blocked.is_empty() {
            card = card.child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(t("settings.addons.no_blocks")),
            );
        }
        for (i, id) in blocked.into_iter().enumerate() {
            card = card.child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .child(div().flex_1().child(id.clone()))
                    .child(
                        Button::new(("addons-reset", i))
                            .label(t("settings.addons.reset"))
                            .disabled(b.ext_host.is_suppressed())
                            .on_click(cx.listener(move |_, _, _, cx| {
                                backend(cx).ext_host.reset_kill_switch(&id);
                                cx.notify();
                            })),
                    ),
            );
        }
        card
    }
}

impl Render for Addons {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let safe = backend(cx).ext_host.is_suppressed();
        let mut page = v_flex().w_full().gap_3().child(
            surface(cx).child(
                h_flex()
                    .gap_3()
                    .flex_wrap()
                    .child(icon_halo(
                        IconName::PackageOpen,
                        cx.theme().primary,
                        rems(2.5),
                        cx,
                    ))
                    .child(
                        v_flex()
                            .flex_1()
                            .gap_1()
                            .min_w(rems(12.))
                            .child(t("settings.addons.add"))
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(if safe {
                                        t("settings.addons.safe")
                                    } else {
                                        t("settings.addons.hint")
                                    }),
                            ),
                    )
                    .child(
                        Button::new("addons-choose")
                            .primary()
                            .label(t("settings.addons.packs.import_zip"))
                            .disabled(
                                safe || self.busy
                                    || self.review.is_some()
                                    || self.removing.is_some(),
                            )
                            .on_click(cx.listener(|this, _, w, cx| this.pick(w, cx))),
                    ),
            ),
        );
        if self.busy {
            page = page.child(t("settings.common.loading"));
        }
        if self.failed {
            page = page.child(
                div()
                    .text_color(cx.theme().danger)
                    .child(t("settings.addons.error")),
            );
        }
        if let Some((path, candidate)) = &self.review {
            let m = candidate.manifest();
            page = page.child(
                surface(cx)
                    .child(format!("{} · {} · {}", m.name, m.version, m.id))
                    .child(div().text_sm().child(path.display().to_string()))
                    .when(candidate.converted(), |card| {
                        card.child(t("settings.addons.packs.legacy_copy"))
                    })
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap_2()
                            .child(
                                Button::new("addons-cancel")
                                    .label(t("settings.common.cancel"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.review = None;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("addons-install")
                                    .primary()
                                    .label(t("settings.common.install"))
                                    .disabled(safe)
                                    .on_click(cx.listener(|this, _, w, cx| {
                                        if let Some((_, candidate)) = this.review.take() {
                                            this.perform(Operation::Install(candidate), w, cx);
                                        }
                                    })),
                            ),
                    ),
            );
        }
        page = page.child(
            CapsuleTabs::new("addons-tabs")
                .selected_index(self.filter)
                .child(CapsuleTab::new(t("settings.common.all")).debug_selector("addons-all"))
                .child(
                    CapsuleTab::new(t("settings.addons.extensions"))
                        .debug_selector("addons-extensions"),
                )
                .child(CapsuleTab::new(t("settings.addons.packs")).debug_selector("addons-packs"))
                .on_click(cx.listener(|this, i: &usize, _, cx| {
                    this.filter = *i;
                    this.removing = None;
                    cx.notify();
                })),
        );
        if self.filter != 1 {
            page = page.child(self.packs(cx));
        }
        if self.filter != 2 {
            page = page.child(self.extensions(cx));
        }
        page
    }
}
