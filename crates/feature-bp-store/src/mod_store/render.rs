//! Frosted-glass two-column Mod Hub renderer for Big Picture (`Overlay::ModStore`).

use gpui_kit::assets::IconName;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, StyledImage as _, div, rems,
};
use irori_ui::components::{StoreLogo, art_img};
use irori_ui::i18n::{t, t_args};
use irori_ui::motion::rise_in;

use super::rail::store_meta_row;
use super::types::{ModOverlaySheet, is_ultrawide};
use super::{InstalledModEntry, ModSourceTab, ModStoreFocus, ModStoreState, sort_label};
use crate::BpStoreView;
use irori_ui::gamepad::GamepadInput;
use irori_ui_bigpicture::Colors;
use irori_ui_bigpicture::glyphs::{active_kind, glyph};
use irori_ui_bigpicture::layout::Metrics;
use irori_ui_bigpicture::nav_sound::Cue;
use irori_ui_bigpicture::row_helpers::{
    bp_centered_overlay, bp_dialog_btn, bp_empty_state, bp_h_box, bp_muted, bp_muted_xs, bp_tint,
    bp_title, bp_v_box,
};
use irori_ui_bigpicture::tab_rail::{
    TabRailItem, bp_modal_surface, bp_progress_bar, bp_status_banner, bp_toolbar_chip,
    render_tab_rail,
};
use irori_ui_bigpicture::theme::CoverShape;

impl BpStoreView {
    pub(crate) fn render_mod_store(
        &self,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(ms) = &self.mod_store else {
            return div().into_any_element();
        };
        if let Some(detail) = &ms.detail {
            let busy = ms.busy_id.as_deref() == Some(detail.entry.id().as_str());
            return self.render_mod_detail(detail, busy, c, m, cx);
        }

        let games_pane = (!m.compact || ms.focus == ModStoreFocus::Games)
            .then(|| self.render_mod_games_rail(ms, c, m, cx));
        let mods_pane = (!m.compact
            || matches!(
                ms.focus,
                ModStoreFocus::Mods | ModStoreFocus::InstalledBar(_)
            ))
        .then(|| self.render_mod_browser_pane(ms, c, m, cx));
        let confirm_el = ms
            .confirm_remove
            .as_ref()
            .map(|entry| self.render_mod_remove_confirm(entry, ms.confirm_remove_ix, c, cx));
        let sheet_el = ms.sheet.as_ref().map(|sheet| match sheet {
            ModOverlaySheet::Advanced { ix } => self.render_advanced_sheet(ms, *ix, c, m, cx),
            ModOverlaySheet::Tools { .. } => self.render_tools_sheet(ms, c, m, cx),
            ModOverlaySheet::CollectionAction { .. } => self.render_collection_sheet(ms, c, m, cx),
        });
        let osk_el = ms
            .osk
            .is_some()
            .then(|| self.render_osk(c, m, cx))
            .flatten();

        let dialog_w = if m.compact {
            (m.width - 2.0 * m.gutter).max(24.0)
        } else if is_ultrawide(m) {
            116.0_f32.min((m.width - 2.0 * m.gutter).max(40.0))
        } else {
            78.0_f32.min((m.width - 2.0 * m.gutter).max(40.0))
        };

        let dialog = bp_h_box(
            1.25,
            bp_modal_surface(c, 0.93, 0.96, cx),
            bp_tint(c.foreground, c, 0.11, 0.14),
        )
        .id("bp-mod-store")
        .debug_selector(|| "bp-mod-store".into())
        .role(Role::Dialog)
        .aria_label(t("bigpicture.drawer.mods"))
        .relative()
        .w(rems(dialog_w))
        .h(rems((m.height - 4.8).max(24.0)))
        .overflow_hidden()
        .shadow_2xl()
        .on_click(|_, _, cx| cx.stop_propagation())
        .when_some(games_pane, |d, rail| d.child(rail))
        .when_some(mods_pane, |d, pane| d.child(pane))
        .when_some(confirm_el, |d, modal| d.child(modal))
        .when_some(sheet_el, |d, modal| d.child(modal));

        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .child(rise_in("bp-mod-store-in", dialog, 12.0))
            .when_some(osk_el, |d, osk| d.child(osk))
            .into_any_element()
    }

    fn render_mod_tab_rail(
        &self,
        ms: &ModStoreState,
        is_steam: bool,
        installed_count: usize,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let kind = active_kind(cx);
        let tab_items: Vec<TabRailItem> = ModSourceTab::visible_for_game(is_steam)
            .iter()
            .copied()
            .map(|tab| TabRailItem {
                id: SharedString::from(format!("bp-mod-tab-{tab:?}")),
                label: tab.label(),
                icon: match tab {
                    ModSourceTab::Workshop => Some(StoreLogo::Steam.icon()),
                    ModSourceTab::Thunderstore => Some(StoreLogo::Thunderstore.icon()),
                    ModSourceTab::GameBanana => Some(StoreLogo::GameBanana.icon()),
                    ModSourceTab::Nexus => Some(StoreLogo::NexusMods.icon()),
                    ModSourceTab::All | ModSourceTab::Installed | ModSourceTab::Collections => None,
                },
                badge: (tab == ModSourceTab::Installed && installed_count > 0)
                    .then(|| SharedString::from(installed_count.to_string())),
                active: ms.tab == tab,
                on_click: Box::new(cx.listener(move |this, _, window, cx| {
                    this.with_mod_store(|ms| {
                        ms.tab = tab;
                        ms.focus = ModStoreFocus::Mods;
                    });
                    this.emit_cue(Cue::Tab, cx);
                    this.reload_mod_store(cx);
                    this.refocus(window, cx);
                    cx.notify();
                })),
            })
            .collect();
        render_tab_rail(
            "bp-mods-tabs",
            tab_items,
            2.05,
            bp_tint(c.foreground, c, 0.055, 0.045),
            kind,
            c,
            cx,
        )
        .into_any_element()
    }

    fn render_mod_browser_pane(
        &self,
        ms: &ModStoreState,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let kind = active_kind(cx);
        let is_steam = ms.is_current_game_steam();
        let mods_focused = ms.focus == ModStoreFocus::Mods;
        let cur_game = ms.current_game();
        let installed_count = cur_game
            .and_then(|g| ms.mod_counts.get(&g.id()).copied())
            .unwrap_or(0);
        let game_cover = cur_game
            .and_then(|g| CoverShape::Portrait.art(g))
            .and_then(|url| art_img(url, 120, false, cx));

        let header = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_2p5()
                    .when(m.compact, |d| {
                        d.child(bp_toolbar_chip(
                            "bp-mods-change-game-btn",
                            IconName::ArrowLeft,
                            t("bigpicture.mods.change_game"),
                            false,
                            None,
                            c,
                            Box::new(cx.listener(|this, _, window, cx| {
                                this.with_mod_store(|ms| ms.focus = ModStoreFocus::Games);
                                this.emit_cue(Cue::Back, cx);
                                this.refocus(window, cx);
                                cx.notify();
                            })),
                        ))
                    })
                    .when_some(game_cover, |d, img| {
                        d.child(
                            div()
                                .w(rems(2.0))
                                .h(rems(2.75))
                                .flex_shrink_0()
                                .rounded(rems(0.35))
                                .overflow_hidden()
                                .child(img.size_full().object_fit(ObjectFit::Cover)),
                        )
                    })
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                bp_title(
                                    cur_game.map_or_else(
                                        || t("bigpicture.drawer.mods"),
                                        |g| SharedString::from(g.title.clone()),
                                    ),
                                    c,
                                )
                                .font_bold()
                                .min_w_0()
                                .truncate(),
                            )
                            .when_some(cur_game, |d, g| {
                                d.child(store_meta_row(g.runner(), c.muted_foreground).gap_1p5())
                            }),
                    ),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .gap_2()
                    .items_center()
                    .when(
                        !matches!(ms.tab, ModSourceTab::Installed | ModSourceTab::Collections),
                        |d| {
                            d.child(bp_toolbar_chip(
                                "bp-mods-sort-btn",
                                IconName::ArrowDownUp,
                                sort_label(ms.sort),
                                false,
                                None,
                                c,
                                Box::new(cx.listener(|this, _, window, cx| {
                                    this.cycle_mod_store_sort(cx);
                                    this.refocus(window, cx);
                                })),
                            ))
                        },
                    )
                    .child(bp_toolbar_chip(
                        "bp-mods-search-btn",
                        IconName::Search,
                        if ms.query.is_empty() {
                            t("bigpicture.hint.search")
                        } else {
                            SharedString::from(format!("\"{}\"", ms.query))
                        },
                        !ms.query.is_empty(),
                        mods_focused.then(|| glyph(GamepadInput::Search, kind, c, cx)),
                        c,
                        Box::new(cx.listener(|this, _, window, cx| {
                            this.open_mod_store_osk(false, cx);
                            this.refocus(window, cx);
                            cx.notify();
                        })),
                    ))
                    .when(ms.loading, |d| d.child(Spinner::new())),
            );

        let tab_rail = self.render_mod_tab_rail(ms, is_steam, installed_count, c, cx);

        let installed_bar = (ms.tab == ModSourceTab::Installed)
            .then(|| self.render_installed_action_bar(ms, c, cx));

        v_flex()
            .id("bp-mods-browser-pane")
            .flex_1()
            .min_w_0()
            .h_full()
            .p_5()
            .gap_3()
            .child(header)
            .child(tab_rail)
            .when_some(installed_bar, |d, bar| d.child(bar))
            .when_some(ms.nexus_download.clone(), |d, (name, pct)| {
                let clamped = pct.min(100);
                d.child(
                    bp_v_box(0.7, c.primary.opacity(0.14), c.primary.opacity(0.5))
                        .px_3p5()
                        .py_2p5()
                        .gap_1p5()
                        .child(
                            h_flex()
                                .w_full()
                                .justify_between()
                                .text_sm()
                                .font_semibold()
                                .child(div().min_w_0().truncate().child(name))
                                .child(format!("{clamped}%")),
                        )
                        .child(bp_progress_bar(
                            f32::from(clamped) / 100.0,
                            0.32,
                            c.primary,
                            c,
                        ))
                        .child(bp_muted_xs(t("bigpicture.mods.nexus_pointer_hint"), c)),
                )
            })
            .when_some(ms.error.clone(), |d, err| {
                d.child(bp_status_banner(
                    IconName::CircleAlert,
                    c.danger,
                    err,
                    None,
                    c,
                ))
            })
            .child(self.render_mod_grid_content(ms, c, m, cx))
            .into_any_element()
    }

    fn render_mod_grid_content(
        &self,
        ms: &ModStoreState,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let cols = if m.compact { 1 } else { 2 };
        let mods_focused = ms.focus == ModStoreFocus::Mods;

        if ms.current_game().is_none() {
            return bp_empty_state(IconName::Gamepad2, t("bigpicture.mods.no_games"), c);
        }

        let is_installed = ms.tab == ModSourceTab::Installed;
        let is_collections = ms.tab == ModSourceTab::Collections;
        let installed_indices =
            is_installed.then(|| std::rc::Rc::new(ms.filtered_installed_indices()));
        let item_count = if let Some(indices) = installed_indices.as_ref() {
            indices.len()
        } else if is_collections {
            ms.collections.len()
        } else {
            ms.items.len()
        };
        if ms.aurelia_unavailable && ms.tab == ModSourceTab::Workshop {
            return v_flex()
                .flex_1()
                .w_full()
                .items_center()
                .justify_center()
                .gap_3()
                .px_6()
                .child(Icon::new(IconName::Puzzle).large().text_color(c.primary))
                .child(
                    div()
                        .text_base()
                        .font_semibold()
                        .text_color(c.foreground)
                        .child(t("bigpicture.mods.workshop.aurelia_title")),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(c.muted_foreground)
                        .text_center()
                        .max_w(rems(28.0))
                        .child(t("bigpicture.mods.workshop.aurelia_desc")),
                )
                .child(
                    h_flex()
                        .id("bp-mods-enable-aurelia")
                        .role(Role::Button)
                        .mt_1()
                        .h(rems(2.5))
                        .px_4()
                        .gap_2()
                        .items_center()
                        .rounded(rems(0.75))
                        .bg(if mods_focused {
                            c.primary
                        } else {
                            c.foreground.opacity(0.08)
                        })
                        .border_1()
                        .border_color(if mods_focused {
                            c.primary
                        } else {
                            c.foreground.opacity(0.14)
                        })
                        .text_sm()
                        .font_semibold()
                        .text_color(if mods_focused {
                            c.primary_foreground
                        } else {
                            c.foreground
                        })
                        .cursor_pointer()
                        .hover(|s| s.bg(c.primary))
                        .child(Icon::new(IconName::Settings).xsmall())
                        .child(t("bigpicture.mods.workshop.enable_aurelia"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.emit_cue(Cue::Confirm, cx);
                            irori_ui_bigpicture::exit_big_picture(cx);
                            irori_ui::hooks::open_steam_store(window, cx);
                        })),
                )
                .into_any_element();
        }

        if item_count == 0 && !ms.loading {
            return bp_empty_state(
                IconName::Layers,
                t(if is_installed {
                    "bigpicture.mods.empty_installed"
                } else if is_collections {
                    "bigpicture.mods.collections.empty"
                } else {
                    "bigpicture.mods.empty_mods"
                }),
                c,
            );
        }

        let grid_rows = item_count.div_ceil(cols);
        let has_load_more = !is_installed && !is_collections && ms.has_more && !ms.items.is_empty();
        let total_rows = grid_rows + usize::from(has_load_more);

        gpui_kit::uniform_list(
            "bp-mod-store-list",
            total_rows,
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                let Some(ms) = this.mod_store.as_ref() else {
                    return Vec::new();
                };
                range
                    .map(|row_idx| {
                        if has_load_more && row_idx == grid_rows {
                            let focused = mods_focused && ms.is_load_more_ix(ms.ix);
                            let (bg, bd, fg) = if focused {
                                (c.primary, c.primary, c.primary_foreground)
                            } else {
                                (
                                    c.foreground.opacity(0.06),
                                    c.foreground.opacity(0.10),
                                    c.foreground,
                                )
                            };
                            return div()
                                .w_full()
                                .pb_3()
                                .child(
                                    bp_h_box(0.75, bg, bd)
                                        .id("bp-mods-load-more")
                                        .role(Role::Button)
                                        .h(rems(2.8))
                                        .gap_2()
                                        .justify_center()
                                        .cursor_pointer()
                                        .text_sm()
                                        .font_semibold()
                                        .text_color(fg)
                                        .when(!focused, |d| {
                                            d.hover(|s| s.bg(c.foreground.opacity(0.10)))
                                        })
                                        .when(ms.loading_more, |d| d.child(Spinner::new()))
                                        .child(t("bigpicture.mods.load_more"))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.emit_cue(Cue::Confirm, cx);
                                            this.load_more_mod_store(cx);
                                            this.refocus(window, cx);
                                        })),
                                )
                                .into_any_element();
                        }
                        let start = row_idx * cols;
                        let end = (start + cols).min(item_count);
                        let mut row = h_flex().w_full().pb_3().gap_3().items_stretch();
                        for item_ix in start..end {
                            let focused = mods_focused && ms.ix == item_ix;
                            if let Some(indices) = installed_indices.as_ref() {
                                if let Some(&real_ix) = indices.get(item_ix)
                                    && let Some(entry) = ms.installed_items.get(real_ix)
                                {
                                    row =
                                        row.child(this.render_installed_card(
                                            entry, item_ix, focused, ms, c, cx,
                                        ));
                                }
                            } else if is_collections {
                                if let Some(summary) = ms.collections.get(item_ix) {
                                    row = row.child(this.render_collection_card(
                                        summary, item_ix, focused, ms, c, cx,
                                    ));
                                }
                            } else if let Some(entry) = ms.items.get(item_ix) {
                                row = row.child(
                                    this.render_catalog_card(entry, item_ix, focused, ms, c, cx),
                                );
                            }
                        }
                        if end - start < cols {
                            row = row.child(div().flex_1().w_0());
                        }
                        row.into_any_element()
                    })
                    .collect()
            }),
        )
        .flex_1()
        .min_h_0()
        .w_full()
        .track_scroll(&ms.mods_scroll.0)
        .into_any_element()
    }

    fn render_mod_remove_confirm(
        &self,
        entry: &InstalledModEntry,
        cur: usize,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let remove_entry = entry.clone();
        let sheet = bp_v_box(
            1.05,
            bp_modal_surface(c, 0.97, 0.98, cx),
            c.foreground.opacity(0.14),
        )
        .id("bp-mod-remove-confirm")
        .role(Role::AlertDialog)
        .w(rems(30.0))
        .p_6()
        .gap_4()
        .shadow_2xl()
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(
            bp_title(
                t_args(
                    "bigpicture.mods.confirm_remove_title",
                    &[("name", entry.title())],
                ),
                c,
            )
            .font_bold(),
        )
        .child(bp_muted(t("bigpicture.mods.confirm_remove_body"), c))
        .child(
            h_flex()
                .w_full()
                .gap_2p5()
                .child(bp_dialog_btn(
                    "bp-mod-remove-cancel",
                    t("bigpicture.overlay.cancel"),
                    cur == 0,
                    false,
                    c,
                    Box::new(cx.listener(|this, _, window, cx| {
                        this.with_mod_store(|ms| ms.confirm_remove = None);
                        this.emit_cue(Cue::Back, cx);
                        this.refocus(window, cx);
                        cx.notify();
                    })),
                ))
                .child(bp_dialog_btn(
                    "bp-mod-remove-confirm-btn",
                    t("bigpicture.mods.remove"),
                    cur == 1,
                    true,
                    c,
                    Box::new(cx.listener(move |this, _, window, cx| {
                        this.emit_cue(Cue::Confirm, cx);
                        this.remove_installed_mod(remove_entry.clone(), window, cx);
                        this.refocus(window, cx);
                    })),
                )),
        );

        div()
            .absolute()
            .inset_0()
            .bg(c.background.opacity(0.62))
            .child(bp_centered_overlay(
                "bp-mod-remove-in",
                sheet.into_any_element(),
            ))
            .into_any_element()
    }
}
