//! Catalog and installed mod card renderers for Big Picture's Mod Hub.

use gpui_kit::assets::IconName;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, StyledImage as _, div, rems,
};
use irori_ui::components::{art_img, art_img_path};
use irori_ui::i18n::t;

use super::{InstalledModEntry, ModCardEntry, ModStoreFocus, ModStoreState};
use crate::gamepad::GamepadInput;
use crate::nav_sound::Cue;
use crate::view::glyphs::{active_kind, glyph};
use crate::view::{BigPictureView, Colors};

impl BigPictureView {
    pub(super) fn render_catalog_card(
        &self,
        entry: &ModCardEntry,
        item_ix: usize,
        focused: bool,
        ms: &ModStoreState,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_dark = c.background.l < 0.5;
        let kind = active_kind(cx);
        let loading = ms.busy_id.as_deref() == Some(entry.id().as_str());
        let art = entry
            .thumb_url()
            .and_then(|url| art_img(url, 320, false, cx));
        let has_art = art.is_some();
        let detail_entry = entry.clone();
        let quick_entry = entry.clone();

        let quick_label = if entry.has_update() {
            t("bigpicture.action.update")
        } else if entry.is_nexus_browser() {
            t("bigpicture.mods.download_nexus")
        } else if matches!(entry, ModCardEntry::Workshop(_)) && entry.installed() {
            t("bigpicture.mods.unsubscribe")
        } else {
            t("bigpicture.action.install")
        };

        v_flex()
            .id(SharedString::from(entry.id()))
            .role(Role::MenuItem)
            .flex_1()
            .w_0()
            .rounded(rems(0.85))
            .overflow_hidden()
            .border_2()
            .border_color(if focused {
                c.primary
            } else {
                c.foreground.opacity(if is_dark { 0.08 } else { 0.10 })
            })
            .bg(if focused {
                c.primary.opacity(if is_dark { 0.16 } else { 0.11 })
            } else {
                c.foreground.opacity(if is_dark { 0.035 } else { 0.03 })
            })
            .cursor_pointer()
            .hover(|s| s.bg(c.foreground.opacity(0.08)))
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(rems(7.2))
                    .bg(c.foreground.opacity(0.06))
                    .flex()
                    .items_center()
                    .justify_center()
                    .overflow_hidden()
                    .when_some(art, |d, img| {
                        d.child(img.size_full().object_fit(ObjectFit::Cover))
                    })
                    .when(!has_art, |d| {
                        d.child(
                            Icon::new(IconName::Layers)
                                .large()
                                .text_color(c.muted_foreground),
                        )
                    })
                    .child(
                        div()
                            .absolute()
                            .bottom_2()
                            .left_2()
                            .px_2()
                            .py_0p5()
                            .rounded(rems(0.4))
                            .bg(c.background.opacity(0.82))
                            .text_xs()
                            .font_semibold()
                            .text_color(c.foreground)
                            .child(entry.provider_label()),
                    )
                    .when(loading || entry.has_update() || entry.installed(), |d| {
                        d.child(
                            h_flex()
                                .absolute()
                                .top_2()
                                .right_2()
                                .px_2()
                                .py_0p5()
                                .gap_1()
                                .items_center()
                                .rounded(rems(0.4))
                                .bg(if entry.has_update() {
                                    c.primary
                                } else {
                                    c.background.opacity(0.85)
                                })
                                .text_xs()
                                .font_semibold()
                                .text_color(if entry.has_update() {
                                    c.primary_foreground
                                } else {
                                    c.foreground
                                })
                                .when(loading, |h| h.child(Spinner::new()))
                                .when(!loading && entry.has_update(), |h| {
                                    h.child(t("bigpicture.action.update"))
                                })
                                .when(!loading && !entry.has_update() && entry.installed(), |h| {
                                    h.child(Icon::new(IconName::Check).xsmall())
                                        .child(t("bigpicture.state.installed"))
                                }),
                        )
                    }),
            )
            .child(
                v_flex()
                    .w_full()
                    .p_3()
                    .gap_1()
                    .child(
                        div()
                            .text_base()
                            .font_semibold()
                            .text_color(c.foreground)
                            .min_w_0()
                            .truncate()
                            .child(entry.title().to_string()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(c.muted_foreground)
                            .min_w_0()
                            .truncate()
                            .child(entry.meta_line()),
                    )
                    .when(focused, |d| {
                        d.child(
                            h_flex()
                                .pt_1()
                                .w_full()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .text_xs()
                                .text_color(c.foreground.opacity(0.88))
                                .child(
                                    h_flex()
                                        .gap_1()
                                        .items_center()
                                        .child(glyph(GamepadInput::Confirm, kind, c, cx))
                                        .child(t("bigpicture.hint.details")),
                                )
                                .child(
                                    h_flex()
                                        .id(SharedString::from(format!("{}-quick", entry.id())))
                                        .role(Role::Button)
                                        .px_2()
                                        .py_0p5()
                                        .gap_1()
                                        .items_center()
                                        .rounded(rems(0.45))
                                        .bg(c.primary.opacity(0.24))
                                        .border_1()
                                        .border_color(c.primary.opacity(0.6))
                                        .font_semibold()
                                        .child(glyph(GamepadInput::Alt, kind, c, cx))
                                        .child(quick_label)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            cx.stop_propagation();
                                            this.emit_cue(Cue::Confirm, cx);
                                            this.install_mod_store_entry(
                                                quick_entry.clone(),
                                                window,
                                                cx,
                                            );
                                            this.focus.focus(window, cx);
                                        })),
                                ),
                        )
                    }),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                if let Some(ms) = &mut this.mod_store {
                    ms.focus = ModStoreFocus::Mods;
                    ms.ix = item_ix;
                }
                this.emit_cue(Cue::Confirm, cx);
                this.open_mod_detail(detail_entry.clone(), cx);
                this.focus.focus(window, cx);
            }))
            .into_any_element()
    }

    pub(super) fn render_installed_card(
        &self,
        entry: &InstalledModEntry,
        item_ix: usize,
        focused: bool,
        ms: &ModStoreState,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_dark = c.background.l < 0.5;
        let kind = active_kind(cx);
        let loading = ms.busy_id.as_deref() == Some(entry.id().as_str());
        let enabled = entry.enabled();
        let art = match entry {
            InstalledModEntry::Local { icon, .. } => icon
                .as_deref()
                .and_then(|p| art_img_path(p, 160, false, cx)),
            InstalledModEntry::Workshop(card) => card
                .preview_url
                .as_deref()
                .filter(|s| !s.is_empty())
                .and_then(|url| art_img(url, 160, false, cx)),
        };
        let has_art = art.is_some();
        let toggle_entry = entry.clone();
        let remove_entry = entry.clone();

        v_flex()
            .id(SharedString::from(entry.id()))
            .role(Role::MenuItem)
            .flex_1()
            .w_0()
            .p_3()
            .gap_2()
            .rounded(rems(0.85))
            .border_2()
            .border_color(if focused {
                c.primary
            } else {
                c.foreground.opacity(if is_dark { 0.08 } else { 0.10 })
            })
            .bg(if focused {
                c.primary.opacity(if is_dark { 0.16 } else { 0.11 })
            } else {
                c.foreground.opacity(if is_dark { 0.035 } else { 0.03 })
            })
            .cursor_pointer()
            .hover(|s| s.bg(c.foreground.opacity(0.08)))
            .child(
                h_flex()
                    .w_full()
                    .gap_3()
                    .items_center()
                    .child(
                        div()
                            .w(rems(3.8))
                            .h(rems(3.8))
                            .flex_shrink_0()
                            .rounded(rems(0.5))
                            .overflow_hidden()
                            .bg(c.foreground.opacity(0.07))
                            .flex()
                            .items_center()
                            .justify_center()
                            .when_some(art, |d, img| {
                                d.child(img.size_full().object_fit(ObjectFit::Cover))
                            })
                            .when(!has_art, |d| {
                                d.child(Icon::new(IconName::Layers).text_color(c.muted_foreground))
                            }),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_base()
                                    .font_semibold()
                                    .text_color(if enabled {
                                        c.foreground
                                    } else {
                                        c.muted_foreground
                                    })
                                    .min_w_0()
                                    .truncate()
                                    .child(entry.title().to_string()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(c.muted_foreground)
                                    .min_w_0()
                                    .truncate()
                                    .child(entry.meta_line()),
                            )
                            .child(
                                h_flex()
                                    .gap_1p5()
                                    .items_center()
                                    .pt_0p5()
                                    .child(
                                        div()
                                            .px_2()
                                            .py_0p5()
                                            .rounded(rems(0.4))
                                            .bg(c.foreground.opacity(0.08))
                                            .text_xs()
                                            .text_color(c.muted_foreground)
                                            .child(entry.provider_label()),
                                    )
                                    .child(
                                        div()
                                            .px_2()
                                            .py_0p5()
                                            .rounded(rems(0.4))
                                            .bg(if enabled {
                                                c.primary.opacity(0.24)
                                            } else {
                                                c.foreground.opacity(0.08)
                                            })
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(if enabled {
                                                c.foreground
                                            } else {
                                                c.muted_foreground
                                            })
                                            .child(if enabled {
                                                t("bigpicture.mods.enabled")
                                            } else {
                                                t("bigpicture.mods.disabled")
                                            }),
                                    )
                                    .when(loading, |d| d.child(Spinner::new())),
                            ),
                    ),
            )
            .when(focused, |d| {
                d.child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .pt_1()
                        .border_t_1()
                        .border_color(c.foreground.opacity(0.08))
                        .text_xs()
                        .child(
                            h_flex()
                                .gap_1()
                                .items_center()
                                .text_color(c.foreground.opacity(0.9))
                                .child(glyph(GamepadInput::Confirm, kind, c, cx))
                                .child(if matches!(entry, InstalledModEntry::Workshop(_)) {
                                    t("bigpicture.hint.details")
                                } else if enabled {
                                    t("bigpicture.mods.disable")
                                } else {
                                    t("bigpicture.mods.enable")
                                }),
                        )
                        .child(
                            h_flex()
                                .id(SharedString::from(format!("{}-rm", entry.id())))
                                .role(Role::Button)
                                .px_2()
                                .py_0p5()
                                .gap_1()
                                .items_center()
                                .rounded(rems(0.45))
                                .bg(c.danger.opacity(0.16))
                                .border_1()
                                .border_color(c.danger.opacity(0.45))
                                .font_semibold()
                                .text_color(c.danger)
                                .child(glyph(GamepadInput::Alt, kind, c, cx))
                                .child(t("bigpicture.mods.remove"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    if let Some(ms) = &mut this.mod_store {
                                        ms.confirm_remove = Some(remove_entry.clone());
                                        ms.confirm_remove_ix = 0;
                                    }
                                    this.emit_cue(Cue::MenuOpen, cx);
                                    this.focus.focus(window, cx);
                                    cx.notify();
                                })),
                        ),
                )
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                if let Some(ms) = &mut this.mod_store {
                    ms.focus = ModStoreFocus::Mods;
                    ms.ix = item_ix;
                }
                this.emit_cue(Cue::Toggle, cx);
                this.toggle_installed_mod(toggle_entry.clone(), window, cx);
                this.focus.focus(window, cx);
            }))
            .into_any_element()
    }
}
