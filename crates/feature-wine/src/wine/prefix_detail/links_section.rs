//! Linked folders (external symlinks) section of [`super::PrefixDetailView`].

use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex, v_virtual_list,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement as _, PathPromptOptions, SharedString,
    Styled as _, Window, div, px, rems, size,
};
use irori_runtime::LinkedFolderInfo;
use irori_services_prefixes::{PrefixDetail, PrefixServiceExt as _};
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::surface_box;
use irori_ui::theme::UiColors;

use super::PrefixDetailView;
use crate::common::{notify_error, notify_success};
use crate::wine::installed::shorten_home;
use crate::wine::modals::{WineConfirmSpec, open_wine_confirm_dialog};
use crate::wine::ui::{PillTone, eid, muted_xs, pill, pill_btn};

const INLINE_LINKS_LIMIT: usize = 8;
const VIRTUAL_LINKS_VISIBLE_ROWS: usize = 8;
const LINK_ROW_REMS: f32 = 3.5;

impl PrefixDetailView {
    fn browse_link_target(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t("manage.wine.prefixes.detail.pick_link_target")),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Some(dir) = rx
                .await
                .ok()
                .and_then(Result::ok)
                .flatten()
                .and_then(|mut v| v.pop())
            else {
                return;
            };
            if let Err(e) = this.update_in(cx, |this, window, cx| {
                let leaf = dir
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "Linked".into());
                this.link_target_input.update(cx, |s, cx| {
                    s.set_value(dir.display().to_string(), window, cx)
                });
                if this.link_rel_input.read(cx).value().trim().is_empty() {
                    this.link_rel_input.update(cx, |s, cx| {
                        s.set_value(format!("drive_c/{leaf}"), window, cx)
                    });
                }
                cx.notify();
            }) {
                tracing::debug!("prefix detail closed before link target picked: {e:#}");
            }
        })
        .detach();
    }

    fn submit_add_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rel = self.link_rel_input.read(cx).value().trim().to_string();
        let target = PathBuf::from(self.link_target_input.read(cx).value().trim());
        if rel.is_empty() || target.as_os_str().is_empty() {
            return;
        }
        let (b, p) = (backend(cx), self.path.clone());
        let task = irori_ui::run(cx, async move {
            b.add_linked_folder(&p, rel, target).await.map(|_| ())
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(e) = this.update_in(cx, |this, window, cx| {
                match res {
                    Ok(()) => {
                        this.adding_link = false;
                        this.link_rel_input
                            .update(cx, |s, cx| s.set_value("", window, cx));
                        this.link_target_input
                            .update(cx, |s, cx| s.set_value("", window, cx));
                        notify_success(t("manage.wine.prefixes.detail.link_added"), window, cx);
                    }
                    Err(e) => {
                        notify_error(t("manage.wine.prefixes.detail.link_failed"), &e, window, cx)
                    }
                }
                this.reload(window, cx);
            }) {
                tracing::debug!("prefix detail closed after adding link: {e:#}");
            }
        })
        .detach();
    }

    fn confirm_remove_link(
        &self,
        rel_path: String,
        target_display: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let spec = WineConfirmSpec {
            id_prefix: "pfx-unlink",
            icon: IconName::Unlink,
            title: t("manage.wine.prefixes.detail.unlink_title"),
            description: t_args(
                "manage.wine.prefixes.detail.unlink_description",
                &[("target", &target_display)],
            ),
            detail: Some(SharedString::from(rel_path.clone())),
            confirm_label: t("manage.wine.prefixes.detail.unlink_cta"),
            danger: false,
        };
        let view = cx.entity().downgrade();
        open_wine_confirm_dialog(
            spec,
            move |window, cx| {
                let rel = rel_path.clone();
                if let Err(e) = view.update(cx, |this, cx| {
                    let (b, p) = (backend(cx), this.path.clone());
                    let task =
                        irori_ui::run(cx, async move { b.remove_linked_folder(&p, rel).await });
                    cx.spawn_in(window, async move |this, cx| {
                        let res = task.await;
                        if let Err(ue) = this.update_in(cx, |this, window, cx| {
                            match res {
                                Ok(()) => notify_success(
                                    t("manage.wine.prefixes.detail.link_removed"),
                                    window,
                                    cx,
                                ),
                                Err(e) => notify_error(
                                    t("manage.wine.prefixes.detail.link_failed"),
                                    &e,
                                    window,
                                    cx,
                                ),
                            }
                            this.reload(window, cx);
                        }) {
                            tracing::debug!("prefix detail closed after unlink: {ue:#}");
                        }
                    })
                    .detach();
                }) {
                    tracing::debug!("prefix detail dropped before unlink: {e:#}");
                }
            },
            window,
            cx,
        );
    }

    fn render_link_row(
        &self,
        ix: usize,
        link: &LinkedFolderInfo,
        mono: &SharedString,
        fixed_height: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let open_target = link.target.clone();
        let rel_rm = link.rel_path.clone();
        let target_disp = shorten_home(&link.target);
        let target_rm = target_disp.clone();
        h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .when(fixed_height, |r| r.h(rems(LINK_ROW_REMS)))
            .when(!fixed_height, |r| r.py_2())
            .when(ix > 0, |r| r.border_t_1().border_color(c.hairline))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .font_family(mono.clone())
                                    .truncate()
                                    .child(link.rel_path.clone()),
                            )
                            .when(link.broken, |r| {
                                r.child(pill(
                                    t("manage.wine.prefixes.detail.link_broken"),
                                    PillTone::Warning,
                                    true,
                                    cx,
                                ))
                            }),
                    )
                    .child(muted_xs(target_disp, cx).font_family(mono.clone())),
            )
            .child(
                h_flex()
                    .gap_1()
                    .flex_shrink_0()
                    .when(!link.broken, |r| {
                        r.child(
                            Button::new(eid("pfx-link-open", ix))
                                .ghost()
                                .xsmall()
                                .rounded_full()
                                .icon(IconName::FolderOpen)
                                .tooltip(t("manage.wine.prefixes.open_folder"))
                                .on_click(move |_, _, cx| {
                                    cx.open_with_system(&open_target);
                                }),
                        )
                    })
                    .child(
                        Button::new(eid("pfx-link-rm", ix))
                            .ghost()
                            .xsmall()
                            .rounded_full()
                            .icon(IconName::Unlink)
                            .tooltip(t("manage.wine.prefixes.detail.unlink_cta"))
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.confirm_remove_link(rel_rm.clone(), target_rm.clone(), w, cx);
                            })),
                    ),
            )
            .into_any_element()
    }

    fn render_virtual_link_rows(
        &self,
        range: Range<usize>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(links) = self.detail.as_ref().map(|d| d.linked_folders.as_slice()) else {
            return Vec::new();
        };
        let mono = cx.theme().mono_font_family.clone();
        range
            .filter_map(|ix| {
                let link = links.get(ix)?;
                Some(self.render_link_row(ix, link, &mono, true, cx))
            })
            .collect()
    }

    pub(super) fn render_links_section(
        &mut self,
        detail: &PrefixDetail,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let mono = cx.theme().mono_font_family.clone();
        let shell = |input: &gpui_kit::Entity<gpui_kit::component::input::InputState>| {
            h_flex()
                .flex_1()
                .min_w_0()
                .px_2p5()
                .rounded_full()
                .bg(c.secondary.opacity(0.6))
                .border_1()
                .border_color(c.hairline)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Input::new(input).appearance(false)),
                )
        };

        let link_count = detail.linked_folders.len();
        let list_body = if link_count == 0 {
            div()
                .text_xs()
                .text_color(c.muted)
                .child(t("manage.wine.prefixes.detail.links_empty"))
                .into_any_element()
        } else if link_count <= INLINE_LINKS_LIMIT {
            v_flex()
                .w_full()
                .children(
                    detail
                        .linked_folders
                        .iter()
                        .enumerate()
                        .map(|(ix, link)| self.render_link_row(ix, link, &mono, false, cx)),
                )
                .into_any_element()
        } else {
            let row_h = window.rem_size() * LINK_ROW_REMS;
            if self.link_sizes_key != (link_count, row_h) {
                self.link_sizes = Rc::new(vec![size(px(0.), row_h); link_count]);
                self.link_sizes_key = (link_count, row_h);
            }
            v_virtual_list(
                cx.entity(),
                "pfx-linked-folders",
                self.link_sizes.clone(),
                |this, range, _, cx| this.render_virtual_link_rows(range, cx),
            )
            .h(rems(VIRTUAL_LINKS_VISIBLE_ROWS as f32 * LINK_ROW_REMS))
            .w_full()
            .into_any_element()
        };

        surface_box(cx)
            .w_full()
            .p_4()
            .child(
                v_flex()
                    .w_full()
                    .gap_3()
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_semibold()
                                            .child(t("manage.wine.prefixes.detail.links_title")),
                                    )
                                    .when(link_count > 0, |r| {
                                        r.child(pill(
                                            link_count.to_string().into(),
                                            PillTone::Neutral,
                                            false,
                                            cx,
                                        ))
                                    }),
                            )
                            .child(
                                pill_btn(
                                    "pfx-add-link-toggle",
                                    t("manage.wine.prefixes.detail.add_link"),
                                )
                                .outline()
                                .icon(IconName::Link)
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.adding_link = !this.adding_link;
                                        cx.notify();
                                    },
                                )),
                            ),
                    )
                    .when(self.adding_link, |col| {
                        col.child(
                            v_flex()
                                .gap_2()
                                .p_3()
                                .rounded(cx.theme().radius)
                                .bg(c.secondary.opacity(0.35))
                                .border_1()
                                .border_color(c.hairline)
                                .child(
                                    h_flex()
                                        .gap_1p5()
                                        .items_center()
                                        .child(shell(&self.link_target_input))
                                        .child(
                                            pill_btn("pfx-link-browse", t("ui.wine.browse"))
                                                .outline()
                                                .icon(IconName::FolderOpen)
                                                .on_click(cx.listener(|this, _, w, cx| {
                                                    this.browse_link_target(w, cx);
                                                })),
                                        ),
                                )
                                .child(
                                    h_flex()
                                        .gap_1p5()
                                        .items_center()
                                        .child(shell(&self.link_rel_input))
                                        .child(
                                            pill_btn(
                                                "pfx-link-save",
                                                t("manage.wine.prefixes.detail.add"),
                                            )
                                            .primary()
                                            .on_click(
                                                cx.listener(|this, _, w, cx| {
                                                    this.submit_add_link(w, cx);
                                                }),
                                            ),
                                        ),
                                ),
                        )
                    })
                    .child(list_body),
            )
            .into_any_element()
    }
}

#[cfg(test)]
#[path = "links_section_tests.rs"]
mod tests;
