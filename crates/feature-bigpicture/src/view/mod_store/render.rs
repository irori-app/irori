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
use irori_ui::motion::{fade_in, rise_in};

use super::{InstalledModEntry, ModSourceTab, ModStoreFocus, ModStoreState, sort_label};
use crate::gamepad::GamepadInput;
use crate::layout::Metrics;
use crate::nav_sound::Cue;
use crate::osk::OskState;
use crate::text::store_name;
use crate::theme::CoverShape;
use crate::view::glyphs::{active_kind, glyph};
use crate::view::{BigPictureView, Colors};

impl BigPictureView {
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

        let is_dark = c.background.l < 0.5;
        let show_games_pane = !m.compact || ms.focus == ModStoreFocus::Games;
        let show_mods_pane = !m.compact || ms.focus == ModStoreFocus::Mods;

        let games_pane = show_games_pane.then(|| self.render_mod_games_rail(ms, c, m, cx));
        let mods_pane = show_mods_pane.then(|| self.render_mod_browser_pane(ms, c, m, cx));

        let confirm_el = ms
            .confirm_remove
            .as_ref()
            .map(|entry| self.render_mod_remove_confirm(entry, ms.confirm_remove_ix, c, cx));

        let osk_el = ms
            .osk
            .is_some()
            .then(|| self.render_osk(c, m, cx))
            .flatten();

        let dialog_w = if m.compact {
            (m.width - 2.0 * m.gutter).max(24.0)
        } else {
            78.0_f32.min((m.width - 2.0 * m.gutter).max(40.0))
        };
        let dialog_h = (m.height - 4.8).max(24.0);

        let dialog = h_flex()
            .id("bp-mod-store")
            .role(Role::Dialog)
            .aria_label(t("bigpicture.drawer.mods"))
            .relative()
            .w(rems(dialog_w))
            .h(rems(dialog_h))
            .rounded(rems(1.25))
            .overflow_hidden()
            .bg(c.popover.opacity(if is_dark { 0.93 } else { 0.96 }))
            .border_1()
            .border_color(c.foreground.opacity(if is_dark { 0.11 } else { 0.14 }))
            .shadow_2xl()
            .on_click(|_, _, cx| cx.stop_propagation())
            .when_some(games_pane, |d, rail| d.child(rail))
            .when_some(mods_pane, |d, pane| d.child(pane))
            .when_some(confirm_el, |d, modal| d.child(modal));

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

    fn render_mod_browser_pane(
        &self,
        ms: &ModStoreState,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_dark = c.background.l < 0.5;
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
                        d.child(
                            h_flex()
                                .id("bp-mods-change-game-btn")
                                .role(Role::Button)
                                .h(rems(2.1))
                                .px_2p5()
                                .gap_1()
                                .items_center()
                                .rounded(rems(0.55))
                                .bg(c.foreground.opacity(0.08))
                                .border_1()
                                .border_color(c.border)
                                .cursor_pointer()
                                .text_xs()
                                .font_semibold()
                                .text_color(c.foreground)
                                .child(Icon::new(IconName::ArrowLeft).xsmall())
                                .child(t("bigpicture.mods.change_game"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    if let Some(ms) = &mut this.mod_store {
                                        ms.focus = ModStoreFocus::Games;
                                    }
                                    this.emit_cue(Cue::Back, cx);
                                    this.focus.focus(window, cx);
                                    cx.notify();
                                })),
                        )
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
                                div()
                                    .text_xl()
                                    .font_bold()
                                    .text_color(c.foreground)
                                    .min_w_0()
                                    .truncate()
                                    .child(
                                        cur_game
                                            .map(|g| SharedString::from(g.title.clone()))
                                            .unwrap_or_else(|| t("bigpicture.drawer.mods")),
                                    ),
                            )
                            .when_some(cur_game, |d, g| {
                                d.child(
                                    h_flex()
                                        .gap_1p5()
                                        .items_center()
                                        .text_xs()
                                        .text_color(c.muted_foreground)
                                        .when_some(StoreLogo::of_runner(g.runner()), |h, logo| {
                                            h.child(
                                                logo.icon().xsmall().text_color(c.muted_foreground),
                                            )
                                        })
                                        .child(store_name(g.runner())),
                                )
                            }),
                    ),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .gap_2()
                    .items_center()
                    .when(ms.tab != ModSourceTab::Installed, |d| {
                        d.child(
                            h_flex()
                                .id("bp-mods-sort-btn")
                                .role(Role::Button)
                                .h(rems(2.1))
                                .px_2p5()
                                .gap_1p5()
                                .items_center()
                                .rounded(rems(0.6))
                                .bg(c.foreground.opacity(0.07))
                                .border_1()
                                .border_color(c.foreground.opacity(0.10))
                                .cursor_pointer()
                                .hover(|s| s.bg(c.foreground.opacity(0.12)))
                                .text_xs()
                                .font_semibold()
                                .text_color(c.foreground)
                                .child(Icon::new(IconName::ArrowDownUp).xsmall())
                                .child(sort_label(ms.sort))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.cycle_mod_store_sort(cx);
                                    this.focus.focus(window, cx);
                                })),
                        )
                    })
                    .child(
                        h_flex()
                            .id("bp-mods-search-btn")
                            .role(Role::Button)
                            .h(rems(2.1))
                            .px_2p5()
                            .gap_1p5()
                            .items_center()
                            .rounded(rems(0.6))
                            .bg(if ms.query.is_empty() {
                                c.foreground.opacity(0.07)
                            } else {
                                c.primary.opacity(0.22)
                            })
                            .border_1()
                            .border_color(if ms.query.is_empty() {
                                c.foreground.opacity(0.10)
                            } else {
                                c.primary.opacity(0.65)
                            })
                            .cursor_pointer()
                            .hover(|s| s.bg(c.foreground.opacity(0.12)))
                            .text_xs()
                            .font_semibold()
                            .text_color(c.foreground)
                            .when(mods_focused, |d| {
                                d.child(glyph(GamepadInput::Search, kind, c, cx))
                            })
                            .child(Icon::new(IconName::Search).xsmall())
                            .child(if ms.query.is_empty() {
                                t("bigpicture.hint.search")
                            } else {
                                SharedString::from(format!("\"{}\"", ms.query))
                            })
                            .on_click(cx.listener(|this, _, window, cx| {
                                if let Some(ms) = &mut this.mod_store {
                                    ms.focus = ModStoreFocus::Mods;
                                    ms.osk_for_games = false;
                                    ms.osk = Some(OskState::default());
                                }
                                this.emit_cue(Cue::KeyboardOpen, cx);
                                this.focus.focus(window, cx);
                                cx.notify();
                            })),
                    )
                    .when(ms.loading, |d| d.child(Spinner::new())),
            );

        let tabs = ModSourceTab::visible_for_game(is_steam);
        let tab_rail = h_flex()
            .id("bp-mods-tabs")
            .role(Role::TabList)
            .w_full()
            .p_1()
            .gap_1()
            .items_center()
            .rounded(rems(0.75))
            .bg(c.foreground.opacity(if is_dark { 0.055 } else { 0.045 }))
            .border_1()
            .border_color(c.foreground.opacity(0.08))
            .child(
                div()
                    .px_1()
                    .flex_shrink_0()
                    .child(glyph(GamepadInput::PrevPage, kind, c, cx)),
            )
            .children(tabs.iter().copied().map(|tab| {
                let active = ms.tab == tab;
                let badge = (tab == ModSourceTab::Installed && installed_count > 0)
                    .then_some(installed_count);
                h_flex()
                    .id(SharedString::from(format!("bp-mod-tab-{tab:?}")))
                    .role(Role::Tab)
                    .aria_selected(active)
                    .flex_1()
                    .w_0()
                    .h(rems(2.05))
                    .px_2()
                    .gap_1p5()
                    .justify_center()
                    .items_center()
                    .rounded(rems(0.55))
                    .border_1()
                    .cursor_pointer()
                    .text_sm()
                    .map(|d| {
                        if active {
                            d.bg(c.primary.opacity(if is_dark { 0.24 } else { 0.18 }))
                                .border_color(c.primary.opacity(0.65))
                                .font_semibold()
                                .text_color(c.foreground)
                        } else {
                            d.border_color(gpui_kit::transparent_black())
                                .text_color(c.muted_foreground)
                                .hover(|s| s.bg(c.foreground.opacity(0.08)))
                        }
                    })
                    .child(div().min_w_0().truncate().child(tab.label()))
                    .when_some(badge, |d, count| {
                        d.child(
                            div()
                                .px_1p5()
                                .rounded(rems(0.4))
                                .bg(c.primary.opacity(0.24))
                                .text_xs()
                                .font_semibold()
                                .text_color(c.foreground)
                                .child(count.to_string()),
                        )
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(ms) = &mut this.mod_store {
                            ms.tab = tab;
                            ms.focus = ModStoreFocus::Mods;
                        }
                        this.emit_cue(Cue::Tab, cx);
                        this.reload_mod_store(cx);
                        this.focus.focus(window, cx);
                        cx.notify();
                    }))
            }))
            .child(
                div()
                    .px_1()
                    .flex_shrink_0()
                    .child(glyph(GamepadInput::NextPage, kind, c, cx)),
            );

        let content = self.render_mod_grid_content(ms, c, m, cx);

        v_flex()
            .id("bp-mods-browser-pane")
            .flex_1()
            .min_w_0()
            .h_full()
            .p_5()
            .gap_3()
            .child(header)
            .child(tab_rail)
            .when_some(ms.nexus_download.clone(), |d, (name, pct)| {
                d.child(self.render_nexus_progress(name, pct, c))
            })
            .when_some(ms.error.clone(), |d, err| {
                d.child(
                    h_flex()
                        .w_full()
                        .px_3()
                        .py_2()
                        .gap_2()
                        .items_center()
                        .rounded(rems(0.6))
                        .bg(c.danger.opacity(0.14))
                        .border_1()
                        .border_color(c.danger.opacity(0.45))
                        .text_sm()
                        .text_color(c.danger)
                        .child(Icon::new(IconName::CircleAlert).small())
                        .child(div().flex_1().min_w_0().child(err)),
                )
            })
            .child(content)
            .into_any_element()
    }

    fn render_nexus_progress(&self, name: String, pct: u8, c: Colors) -> AnyElement {
        let clamped = pct.min(100);
        v_flex()
            .w_full()
            .px_3p5()
            .py_2p5()
            .gap_1p5()
            .rounded(rems(0.7))
            .bg(c.primary.opacity(0.14))
            .border_1()
            .border_color(c.primary.opacity(0.5))
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .text_sm()
                    .font_semibold()
                    .child(div().min_w_0().truncate().child(name))
                    .child(format!("{clamped}%")),
            )
            .child(
                div()
                    .w_full()
                    .h(rems(0.32))
                    .rounded_full()
                    .overflow_hidden()
                    .bg(c.foreground.opacity(0.12))
                    .child(
                        div()
                            .h_full()
                            .rounded_full()
                            .bg(c.primary)
                            .w(gpui_kit::relative(f32::from(clamped) / 100.0)),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(c.muted_foreground)
                    .child(t("bigpicture.mods.nexus_pointer_hint")),
            )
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
            return self.render_empty_state(IconName::Gamepad2, t("bigpicture.mods.no_games"), c);
        }

        if ms.tab == ModSourceTab::Installed {
            let installed_indices = ms.filtered_installed_indices();
            if installed_indices.is_empty() && !ms.loading {
                return self.render_empty_state(
                    IconName::Layers,
                    t("bigpicture.mods.empty_installed"),
                    c,
                );
            }
            let row_count = installed_indices.len().div_ceil(cols);
            let indices_rc = std::rc::Rc::new(installed_indices);
            return gpui_kit::uniform_list(
                "bp-mod-store-list",
                row_count,
                cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                    let Some(ms) = this.mod_store.as_ref() else {
                        return Vec::new();
                    };
                    range
                        .map(|row_idx| {
                            let start = row_idx * cols;
                            let end = (start + cols).min(indices_rc.len());
                            let mut row = h_flex().w_full().pb_3().gap_3().items_stretch();
                            for (offset, &real_ix) in indices_rc
                                .get(start..end)
                                .unwrap_or_default()
                                .iter()
                                .enumerate()
                            {
                                if let Some(entry) = ms.installed_items.get(real_ix) {
                                    let item_ix = start + offset;
                                    let focused = mods_focused && ms.ix == item_ix;
                                    row =
                                        row.child(this.render_installed_card(
                                            entry, item_ix, focused, ms, c, cx,
                                        ));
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
            .into_any_element();
        }

        if ms.items.is_empty() && !ms.loading {
            return self.render_empty_state(IconName::Layers, t("bigpicture.mods.empty_mods"), c);
        }

        let grid_rows = ms.items.len().div_ceil(cols);
        let has_load_more = ms.has_more && !ms.items.is_empty();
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
                            return div()
                                .w_full()
                                .pb_3()
                                .child(
                                    h_flex()
                                        .id("bp-mods-load-more")
                                        .role(Role::Button)
                                        .w_full()
                                        .h(rems(2.8))
                                        .gap_2()
                                        .items_center()
                                        .justify_center()
                                        .rounded(rems(0.75))
                                        .border_1()
                                        .cursor_pointer()
                                        .text_sm()
                                        .font_semibold()
                                        .map(|d| {
                                            if focused {
                                                d.bg(c.primary)
                                                    .border_color(c.primary)
                                                    .text_color(c.primary_foreground)
                                            } else {
                                                d.bg(c.foreground.opacity(0.06))
                                                    .border_color(c.foreground.opacity(0.10))
                                                    .text_color(c.foreground)
                                                    .hover(|s| s.bg(c.foreground.opacity(0.10)))
                                            }
                                        })
                                        .when(ms.loading_more, |d| d.child(Spinner::new()))
                                        .child(t("bigpicture.mods.load_more"))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.emit_cue(Cue::Confirm, cx);
                                            this.load_more_mod_store(cx);
                                            this.focus.focus(window, cx);
                                        })),
                                )
                                .into_any_element();
                        }
                        let start = row_idx * cols;
                        let end = (start + cols).min(ms.items.len());
                        let mut row = h_flex().w_full().pb_3().gap_3().items_stretch();
                        for (offset, entry) in ms
                            .items
                            .get(start..end)
                            .unwrap_or_default()
                            .iter()
                            .enumerate()
                        {
                            let item_ix = start + offset;
                            let focused = mods_focused && ms.ix == item_ix;
                            row = row.child(
                                this.render_catalog_card(entry, item_ix, focused, ms, c, cx),
                            );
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

    fn render_empty_state(&self, icon: IconName, message: SharedString, c: Colors) -> AnyElement {
        v_flex()
            .flex_1()
            .w_full()
            .items_center()
            .justify_center()
            .gap_2p5()
            .text_base()
            .text_color(c.muted_foreground)
            .child(Icon::new(icon).large())
            .child(message)
            .into_any_element()
    }

    fn render_mod_remove_confirm(
        &self,
        entry: &InstalledModEntry,
        cur: usize,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_dark = c.background.l < 0.5;
        let remove_entry = entry.clone();
        let sheet = v_flex()
            .id("bp-mod-remove-confirm")
            .role(Role::AlertDialog)
            .w(rems(30.0))
            .p_6()
            .gap_4()
            .rounded(rems(1.05))
            .bg(c.popover.opacity(if is_dark { 0.97 } else { 0.98 }))
            .border_1()
            .border_color(c.foreground.opacity(0.14))
            .shadow_2xl()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .text_xl()
                    .font_bold()
                    .text_color(c.foreground)
                    .child(t_args(
                        "bigpicture.mods.confirm_remove_title",
                        &[("name", entry.title())],
                    )),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(c.muted_foreground)
                    .child(t("bigpicture.mods.confirm_remove_body")),
            )
            .child(
                h_flex()
                    .w_full()
                    .gap_2p5()
                    .child(
                        h_flex()
                            .id("bp-mod-remove-cancel")
                            .role(Role::Button)
                            .flex_1()
                            .h(rems(2.7))
                            .items_center()
                            .justify_center()
                            .rounded(rems(0.65))
                            .border_1()
                            .cursor_pointer()
                            .font_semibold()
                            .map(|d| {
                                if cur == 0 {
                                    d.bg(c.primary)
                                        .border_color(c.primary)
                                        .text_color(c.primary_foreground)
                                } else {
                                    d.bg(c.foreground.opacity(0.06))
                                        .border_color(c.border)
                                        .text_color(c.foreground)
                                }
                            })
                            .child(t("bigpicture.overlay.cancel"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                if let Some(ms) = &mut this.mod_store {
                                    ms.confirm_remove = None;
                                }
                                this.emit_cue(Cue::Back, cx);
                                this.focus.focus(window, cx);
                                cx.notify();
                            })),
                    )
                    .child(
                        h_flex()
                            .id("bp-mod-remove-confirm-btn")
                            .role(Role::Button)
                            .flex_1()
                            .h(rems(2.7))
                            .items_center()
                            .justify_center()
                            .rounded(rems(0.65))
                            .border_1()
                            .cursor_pointer()
                            .font_semibold()
                            .map(|d| {
                                if cur == 1 {
                                    d.bg(c.danger)
                                        .border_color(c.danger)
                                        .text_color(c.primary_foreground)
                                } else {
                                    d.bg(c.danger.opacity(0.14))
                                        .border_color(c.danger.opacity(0.45))
                                        .text_color(c.danger)
                                }
                            })
                            .child(t("bigpicture.mods.remove"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.emit_cue(Cue::Confirm, cx);
                                this.remove_installed_mod(remove_entry.clone(), window, cx);
                                this.focus.focus(window, cx);
                            })),
                    ),
            );

        div()
            .absolute()
            .inset_0()
            .bg(c.background.opacity(0.62))
            .flex()
            .items_center()
            .justify_center()
            .child(fade_in("bp-mod-remove-in", sheet))
            .into_any_element()
    }
}
