//! Catalog and installed mod card renderers for Big Picture's Mod Hub.

use gpui_kit::assets::IconName;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_ui::components::{RowClickFn, art_img, art_img_path};
use irori_ui::i18n::t;

use super::{InstalledModEntry, ModCardEntry, ModStoreFocus, ModStoreState};
use crate::BpStoreView;
use irori_ui::gamepad::GamepadInput;
use irori_ui_bigpicture::Colors;
use irori_ui_bigpicture::glyphs::{active_kind, glyph};
use irori_ui_bigpicture::nav_sound::Cue;
use irori_ui_bigpicture::row_helpers::{bp_art_box, bp_card_shell, bp_h_box, bp_subtext, bp_tag};

fn card_title(title: &str, color: Hsla) -> gpui_kit::Div {
    div()
        .text_base()
        .font_semibold()
        .text_color(color)
        .min_w_0()
        .truncate()
        .child(title.to_string())
}

fn card_action_chip(
    id: SharedString,
    glyph_el: AnyElement,
    label: SharedString,
    danger: bool,
    c: Colors,
    on_click: RowClickFn,
) -> AnyElement {
    let tone = if danger { c.danger } else { c.primary };
    let (bg_a, bd_a) = if danger { (0.16, 0.45) } else { (0.24, 0.6) };
    bp_h_box(0.45, tone.opacity(bg_a), tone.opacity(bd_a))
        .id(id)
        .role(Role::Button)
        .w_auto()
        .px_2()
        .py_0p5()
        .gap_1()
        .font_semibold()
        .when(danger, |d| d.text_color(c.danger))
        .child(glyph_el)
        .child(label)
        .on_click(move |ev, window, cx| on_click(ev, window, cx))
        .into_any_element()
}

fn card_focus_footer(
    confirm_glyph: AnyElement,
    confirm_label: SharedString,
    action_chip: AnyElement,
    bordered: bool,
    c: Colors,
) -> gpui_kit::Div {
    h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .gap_2()
        .pt_1()
        .when(bordered, |d| {
            d.border_t_1().border_color(c.foreground.opacity(0.08))
        })
        .text_xs()
        .text_color(c.foreground.opacity(0.88))
        .child(
            h_flex()
                .gap_1()
                .items_center()
                .child(confirm_glyph)
                .child(confirm_label),
        )
        .child(action_chip)
}

impl BpStoreView {
    fn select_mod_card(
        &mut self,
        item_ix: usize,
        cue: Cue,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.with_mod_store(|ms| {
            ms.focus = ModStoreFocus::Mods;
            ms.ix = item_ix;
        });
        self.emit_cue(cue, cx);
        self.refocus(window, cx);
    }

    pub(super) fn render_catalog_card(
        &self,
        entry: &ModCardEntry,
        item_ix: usize,
        focused: bool,
        ms: &ModStoreState,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let kind = active_kind(cx);
        let loading = ms.busy_id.as_deref() == Some(entry.id().as_str());
        let art = entry
            .thumb_url()
            .and_then(|url| art_img(url, 320, false, cx));
        let (detail_entry, quick_entry) = (entry.clone(), entry.clone());
        let quick_label = t(if entry.has_update() {
            "bigpicture.action.update"
        } else if entry.is_nexus_browser() {
            "bigpicture.mods.download_nexus"
        } else if matches!(entry, ModCardEntry::Workshop(_)) && entry.installed() {
            "bigpicture.mods.unsubscribe"
        } else {
            "bigpicture.action.install"
        });

        bp_card_shell(SharedString::from(entry.id()), focused, c)
            .overflow_hidden()
            .child(
                bp_art_box(
                    art,
                    IconName::Layers,
                    c.muted_foreground,
                    c.foreground.opacity(0.06),
                    rems(0.0),
                )
                .relative()
                .w_full()
                .h(rems(7.2))
                .child(
                    bp_tag(
                        SharedString::new_static(entry.provider_label()),
                        c.background.opacity(0.82),
                        c.foreground,
                    )
                    .absolute()
                    .bottom_2()
                    .left_2(),
                )
                .when(loading || entry.has_update() || entry.installed(), |d| {
                    let upd = entry.has_update();
                    let (bg, fg) = if upd {
                        (c.primary, c.primary_foreground)
                    } else {
                        (c.background.opacity(0.85), c.foreground)
                    };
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
                            .bg(bg)
                            .text_xs()
                            .font_semibold()
                            .text_color(fg)
                            .when(loading, |h| h.child(Spinner::new()))
                            .when(!loading && upd, |h| h.child(t("bigpicture.action.update")))
                            .when(!loading && !upd && entry.installed(), |h| {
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
                    .child(card_title(entry.title(), c.foreground))
                    .child(bp_subtext(entry.meta_line().into(), c.muted_foreground))
                    .when(focused, |d| {
                        d.child(card_focus_footer(
                            glyph(GamepadInput::Confirm, kind, c, cx),
                            t("bigpicture.hint.details"),
                            card_action_chip(
                                SharedString::from(format!("{}-quick", entry.id())),
                                glyph(GamepadInput::Alt, kind, c, cx),
                                quick_label,
                                false,
                                c,
                                Box::new(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.emit_cue(Cue::Confirm, cx);
                                    this.install_mod_store_entry(quick_entry.clone(), window, cx);
                                    this.refocus(window, cx);
                                })),
                            ),
                            false,
                            c,
                        ))
                    }),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.select_mod_card(item_ix, Cue::Confirm, window, cx);
                this.open_mod_detail(detail_entry.clone(), cx);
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
        let (has_update, deploy_root) = match entry {
            InstalledModEntry::Local { entry, .. } => {
                (ms.updates.contains_key(&entry.id), entry.deploy_to_root)
            }
            InstalledModEntry::Workshop(card) => (card.update_available, false),
        };
        let (toggle_entry, remove_entry) = (entry.clone(), entry.clone());
        let (state_key, state_bg, state_fg) = if enabled {
            (
                "bigpicture.mods.enabled",
                c.primary.opacity(0.24),
                c.foreground,
            )
        } else {
            (
                "bigpicture.mods.disabled",
                c.foreground.opacity(0.08),
                c.muted_foreground,
            )
        };

        bp_card_shell(SharedString::from(entry.id()), focused, c)
            .p_3()
            .gap_2()
            .child(
                h_flex()
                    .w_full()
                    .gap_3()
                    .items_center()
                    .child(
                        bp_art_box(
                            art,
                            IconName::Layers,
                            c.muted_foreground,
                            c.foreground.opacity(0.07),
                            rems(0.5),
                        )
                        .size(rems(3.8)),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(card_title(entry.title(), state_fg))
                            .child(bp_subtext(entry.meta_line().into(), c.muted_foreground))
                            .child(
                                h_flex()
                                    .flex_wrap()
                                    .gap_1p5()
                                    .items_center()
                                    .pt_0p5()
                                    .child(bp_tag(
                                        SharedString::new_static(entry.provider_label()),
                                        c.foreground.opacity(0.08),
                                        c.muted_foreground,
                                    ))
                                    .child(bp_tag(t(state_key), state_bg, state_fg))
                                    .when(deploy_root, |d| {
                                        d.child(bp_tag(
                                            t("bigpicture.mods.root_badge"),
                                            c.foreground.opacity(0.10),
                                            c.foreground,
                                        ))
                                    })
                                    .when(has_update, |d| {
                                        d.child(bp_tag(
                                            t("bigpicture.action.update"),
                                            c.primary,
                                            c.primary_foreground,
                                        ))
                                    })
                                    .when(loading, |d| d.child(Spinner::new())),
                            ),
                    ),
            )
            .when(focused, |d| {
                let confirm_key = if matches!(entry, InstalledModEntry::Workshop(_)) {
                    "bigpicture.hint.details"
                } else if enabled {
                    "bigpicture.mods.disable"
                } else {
                    "bigpicture.mods.enable"
                };
                d.child(card_focus_footer(
                    glyph(GamepadInput::Confirm, kind, c, cx),
                    t(confirm_key),
                    card_action_chip(
                        SharedString::from(format!("{}-rm", entry.id())),
                        glyph(GamepadInput::Alt, kind, c, cx),
                        t("bigpicture.mods.remove"),
                        true,
                        c,
                        Box::new(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.with_mod_store(|ms| {
                                ms.confirm_remove = Some(remove_entry.clone());
                                ms.confirm_remove_ix = 0;
                            });
                            this.emit_cue(Cue::MenuOpen, cx);
                            this.refocus(window, cx);
                            cx.notify();
                        })),
                    ),
                    true,
                    c,
                ))
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.select_mod_card(item_ix, Cue::Toggle, window, cx);
                this.toggle_installed_mod(toggle_entry.clone(), window, cx);
            }))
            .into_any_element()
    }
}
