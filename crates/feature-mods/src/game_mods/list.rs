//! The load order: one row per mod, dragged (or moved with the arrows) into
//! place, with its switch and what it wins or loses against other mods.

use std::ops::Range;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
    v_virtual_list,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, ElementId, InteractiveElement as _, IntoElement,
    ObjectFit, ParentElement, StatefulInteractiveElement as _, Styled, StyledImage as _, Window,
    div, rems,
};
use irori_mods::ModEntry;
use irori_services_mods::ModsView;
use irori_ui::components::{DraggedItem, Pill, PillTone, art_img_path, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::danger_menu_item;
use irori_ui::surface::surface_box;
use irori_ui::theme::UiColors;

use super::{ModsPanel, muted_xs, source_label, vlist_sizes};

/// Height of one row, in rems.
const ROW_REMS: f32 = 3.5;
/// Rows shown at full height; longer lists scroll inside their box so the
/// virtual list stays small (the page itself scrolls below this).
const VISIBLE_ROWS: usize = 50;

/// The pills after a mod's name: where its plugins load among the mods'
/// plugins, and what it wins or loses against other mods.
fn row_tags(view: &ModsView, m: &ModEntry) -> Vec<AnyElement> {
    let mut tags = Vec::new();
    if let Some(&(first, last)) = view.plugin_numbers.get(&m.id) {
        tags.push(Pill::neutral(if first == last {
            t_args("game.mods.plugin_one", &[("n", &first.to_string())])
        } else {
            t_args(
                "game.mods.plugin_range",
                &[("first", &first.to_string()), ("last", &last.to_string())],
            )
        }));
    }
    match view.conflicts.of(&m.id) {
        _ if !m.enabled => {}
        Some(c) if c.hidden => {
            tags.push(Pill::tonal(t("game.mods.overridden"), PillTone::Warning));
        }
        Some(c) if !c.loses_to.is_empty() || !c.wins_over.is_empty() => {
            let (lost, won): (usize, usize) =
                (c.loses_to.values().sum(), c.wins_over.values().sum());
            tags.push(Pill::neutral(t_args(
                "game.mods.conflict_counts",
                &[("won", &won.to_string()), ("lost", &lost.to_string())],
            )));
        }
        _ => {}
    }
    tags.into_iter()
        .map(IntoElement::into_any_element)
        .collect()
}

pub(crate) struct GameModDrag;

/// A mod being dragged to a new place.
pub(crate) type DraggedMod = DraggedItem<GameModDrag>;

fn render_row_icon(icon_img: Option<gpui_kit::Img>, cx: &gpui_kit::App) -> gpui_kit::Div {
    let c = UiColors::of(cx);
    let icon_box = div()
        .size(rems(2.))
        .flex_shrink_0()
        .rounded(cx.theme().radius)
        .overflow_hidden();
    match icon_img {
        Some(img) => icon_box.child(img.size_full().object_fit(ObjectFit::Cover)),
        None => icon_box
            .bg(c.secondary)
            .flex()
            .items_center()
            .justify_center()
            .child(Icon::new(IconName::Puzzle).small().text_color(c.muted)),
    }
}

impl ModsPanel {
    pub(super) fn render_list(
        &mut self,
        view: &Arc<ModsView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let count = view.list.mods.len();
        let row_h = window.rem_size() * ROW_REMS;
        if self.sized_for != (count, row_h) {
            self.sizes = vlist_sizes(count, ROW_REMS, window);
            self.sized_for = (count, row_h);
        }
        let rows = v_virtual_list(
            cx.entity(),
            "mods-rows",
            self.sizes.clone(),
            |this, range, window, cx| this.render_rows(range, window, cx),
        )
        .size_full();
        v_flex()
            .gap_1()
            .child(
                h_flex()
                    .gap_2()
                    .px_1()
                    .text_xs()
                    .text_color(UiColors::of(cx).muted)
                    .child(div().flex_1().min_w_0().child(t("game.mods.load_order")))
                    .child(div().flex_shrink_0().child(t("game.mods.later_wins"))),
            )
            .child(
                surface_box(cx)
                    .id("mods-list")
                    .w_full()
                    .h(rems(ROW_REMS * count.min(VISIBLE_ROWS) as f32))
                    .overflow_hidden()
                    .child(rows),
            )
            .children(self.render_bulk_dock(self.running(cx) || self.is_busy(), cx))
            .into_any_element()
    }

    fn render_row_leading(
        &self,
        ix: usize,
        mod_id: String,
        locked: bool,
        can_drag: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.bulk_selection.is_active() {
            let is_bulk_selected = self.bulk_selection.contains(&mod_id);
            div()
                .flex_shrink_0()
                .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation()
                })
                .child(
                    Checkbox::new(("mod-bulk-cb", ix))
                        .checked(is_bulk_selected)
                        .disabled(locked)
                        .on_change(cx.listener(move |this, _: &bool, _, cx| {
                            this.handle_bulk_row_click(&mod_id, false, true, cx);
                        })),
                )
                .into_any_element()
        } else {
            let muted = UiColors::of(cx).muted;
            div()
                .flex_shrink_0()
                .when(!can_drag, |d| d.opacity(0.4))
                .child(Icon::new(IconName::GripVertical).small().text_color(muted))
                .into_any_element()
        }
    }

    fn render_rows(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(view) = self.view().cloned() else {
            return Vec::new();
        };
        let locked = self.running(cx) || self.is_busy();
        let count = view.list.mods.len();
        let selected = self.selected.clone();
        let icon_px = physical_width(rems(2.), window);
        let bulk_active = self.bulk_selection.is_active();
        let can_drag_base = !locked && count > 1 && !bulk_active;
        range
            .filter_map(|ix| {
                let m = view.list.mods.get(ix)?.clone();
                let is_bulk_selected = bulk_active && self.bulk_selection.contains(&m.id);
                let is_selected = is_bulk_selected
                    || (!bulk_active && selected.as_deref() == Some(m.id.as_str()));
                let meta = [
                    m.version.clone().map(|v| format!("v{v}")),
                    m.author.clone(),
                    Some(source_label(&m.source).to_string()),
                ]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" · ");
                let icon = render_row_icon(
                    view.icons
                        .get(&m.id)
                        .and_then(|path| art_img_path(path, icon_px, true, cx)),
                    cx,
                );
                let c = UiColors::of(cx);
                let accent = cx.theme().accent;
                let can_drag = can_drag_base;
                let (select_id, toggle_id, menu_id) = (m.id.clone(), m.id.clone(), m.id.clone());
                let leading = self.render_row_leading(ix, m.id.clone(), locked, can_drag, cx);
                let entity = cx.entity();
                let name = m.name.clone();
                let move_btn = |key: &'static str, icon, tip, dis, to| {
                    let mid = m.id.clone();
                    Button::new((key, ix))
                        .xsmall()
                        .ghost()
                        .icon(icon)
                        .tooltip(tip)
                        .disabled(dis)
                        .on_click(cx.listener(move |this, _, w, cx| this.move_mod(&mid, to, w, cx)))
                };
                Some(
                    h_flex()
                        .id(ElementId::Name(format!("mod-row-{}", m.id).into()))
                        .w_full()
                        .h(rems(ROW_REMS))
                        .px_2()
                        .gap_2()
                        .items_center()
                        .when(ix > 0, |r| r.border_t_1().border_color(c.hairline))
                        .when(is_selected, |r| r.bg(accent))
                        .hover(move |s| s.bg(c.muted_bg))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, ev: &gpui_kit::ClickEvent, _, cx| {
                            let mods = ev.modifiers();
                            if this.handle_bulk_row_click(
                                &select_id,
                                mods.shift,
                                mods.control || mods.platform,
                                cx,
                            ) {
                                return;
                            }
                            this.selected = (this.selected.as_deref() != Some(select_id.as_str()))
                                .then(|| select_id.clone());
                            cx.notify();
                        }))
                        .when(can_drag, |r| {
                            let dragged = DraggedMod::new(m.id.clone(), m.name.clone());
                            r.on_drag(dragged, |d, _, _, cx| cx.new(|_| d.clone()))
                                .drag_over::<DraggedMod>(|s, _, _, cx| s.bg(cx.theme().drop_target))
                                .on_drop(cx.listener(move |this, d: &DraggedMod, w, cx| {
                                    this.move_mod(&d.id, ix, w, cx)
                                }))
                        })
                        .child(leading)
                        .child(
                            muted_xs(format!("{}", ix + 1), cx)
                                .w(rems(1.5))
                                .flex_shrink_0(),
                        )
                        .child(icon)
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_0p5()
                                .child(
                                    div()
                                        .truncate()
                                        .text_sm()
                                        .font_medium()
                                        .when(!m.enabled, |d| d.text_color(c.muted))
                                        .child(m.name.clone()),
                                )
                                .child(muted_xs(meta, cx).truncate()),
                        )
                        .children(row_tags(&view, &m))
                        .child(move_btn(
                            "mod-up",
                            IconName::ArrowUp,
                            t("game.mods.load_earlier"),
                            locked || ix == 0,
                            ix.saturating_sub(1),
                        ))
                        .child(move_btn(
                            "mod-down",
                            IconName::ArrowDown,
                            t("game.mods.load_later"),
                            locked || ix + 1 >= count,
                            ix + 1,
                        ))
                        .child(
                            Switch::new(("mod-enabled", ix))
                                .small()
                                .checked(m.enabled)
                                .accessibility_label(t_args(
                                    "game.mods.enable_mod",
                                    &[("name", &name)],
                                ))
                                .disabled(locked)
                                .on_change(cx.listener(move |this, on: &bool, w, cx| {
                                    this.set_enabled(toggle_id.clone(), *on, w, cx)
                                })),
                        )
                        .child(
                            Button::new(("mod-more", ix))
                                .xsmall()
                                .ghost()
                                .icon(IconName::EllipsisVertical)
                                .tooltip(t("game.mods.more"))
                                .dropdown_menu(move |menu, _, _| {
                                    let move_item = |label, icon, dis, to| {
                                        let (e, mid) = (entity.clone(), menu_id.clone());
                                        PopupMenuItem::new(label).icon(icon).disabled(dis).on_click(
                                            move |_, w, cx| {
                                                e.update(cx, |p, cx| p.move_mod(&mid, to, w, cx))
                                            },
                                        )
                                    };
                                    let (rm_e, rm_id) = (entity.clone(), menu_id.clone());
                                    let page =
                                        m.source.page_url().and_then(|u| irori_ui::web_url(&u));
                                    menu.item(move_item(
                                        t("game.mods.move_first"),
                                        IconName::ChevronsUp,
                                        locked || ix == 0,
                                        0,
                                    ))
                                    .item(move_item(
                                        t("game.mods.move_last"),
                                        IconName::ChevronsDown,
                                        locked || ix + 1 >= count,
                                        count,
                                    ))
                                    .when_some(page, |menu, url| {
                                        menu.item(
                                            PopupMenuItem::new(t("game.mods.open_page"))
                                                .icon(IconName::ExternalLink)
                                                .on_click(move |_, _, cx| cx.open_url(&url)),
                                        )
                                    })
                                    .separator()
                                    .item(
                                        danger_menu_item(
                                            t("game.mods.remove"),
                                            IconName::Trash,
                                            locked,
                                        )
                                        .on_click(
                                            move |_, w, cx| {
                                                rm_e.update(cx, |p, cx| {
                                                    p.confirm_remove(rm_id.clone(), w, cx)
                                                })
                                            },
                                        ),
                                    )
                                }),
                        )
                        .into_any_element(),
                )
            })
            .collect()
    }
}
