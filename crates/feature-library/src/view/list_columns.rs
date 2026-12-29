//! Persisted column order and sizing. Column indices match grid::LIST_COLUMNS.
use super::{Item, LibraryView, persist_ui};
use crate::grid;
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Empty, InteractiveElement as _, IntoElement,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, div, px, rems,
};
use irori_core::settings::LibraryLayout;
use irori_ui::i18n::t;
const LABELS: [&str; 7] = [
    "library.list.store",
    "library.list.size",
    "library.list.playtime",
    "library.list.last_played",
    "library.list.status",
    "library.list.compat",
    "library.list.score",
];

pub(super) fn order(saved: &[usize]) -> [usize; 7] {
    let mut out = [0; 7];
    let mut used = 0;
    for i in saved.iter().copied().chain(0..7) {
        if i < 7 && !out[..used].contains(&i) {
            out[used] = i;
            used += 1;
        }
    }
    out
}
pub(super) fn adjust_widths(
    widths: &mut [f32; 8],
    visible: [bool; 8],
    available: f32,
    thumb: f32,
    steps: &[i8],
    night: bool,
) {
    let mut free = available - thumb - 12.;
    for i in 0..8 {
        if visible[i] {
            free -= widths[i] + 1.;
        }
    }
    // Preserve manual widths and the minimum title area. The status text
    // must not change width as rows scroll past.
    if night && visible[grid::COL_STATUS] && steps.iter().all(|&step| step == 0) {
        let need = (10.25 - widths[grid::COL_STATUS]).max(0.);
        let extra = need.min(free.max(0.));
        // At the minimum window size, trade only the date column's
        // padding for alert text. Keep the title and action hit areas.
        let date = &mut widths[grid::COL_LAST_PLAYED];
        let spare = if visible[grid::COL_LAST_PLAYED] {
            (*date - 6.25).max(0.).min(need - extra)
        } else {
            0.
        };
        *date -= spare;
        widths[grid::COL_STATUS] += extra + spare;
        return;
    }
    for sign in [-1., 1.] {
        for (i, step) in steps.iter().take(7).enumerate() {
            let delta = f32::from((*step).clamp(-6, 24)) * 0.5;
            if !visible[i] || delta * sign <= 0. {
                continue;
            }
            let applied = delta.max(3.0 - widths[i]).min(free.max(0.));
            widths[i] += applied;
            free -= applied;
        }
    }
}
pub(super) fn columns_menu(mut menu: PopupMenu, cx: &App) -> PopupMenu {
    let c = irori_ui::models(cx)
        .settings
        .read(cx)
        .app
        .ui
        .library_list_columns;
    for (i, checked) in [
        c.store,
        c.size,
        c.playtime,
        c.last_played,
        c.status,
        c.compat,
        c.score,
    ]
    .into_iter()
    .enumerate()
    {
        menu = menu.item(PopupMenuItem::new(t(LABELS[i])).checked(checked).on_click(
            move |_, _, cx| {
                persist_ui(cx, move |u| {
                    let c = &mut u.library_list_columns;
                    let flag = match i {
                        0 => &mut c.store,
                        1 => &mut c.size,
                        2 => &mut c.playtime,
                        3 => &mut c.last_played,
                        4 => &mut c.status,
                        5 => &mut c.compat,
                        _ => &mut c.score,
                    };
                    *flag = !*flag;
                })
            },
        ));
    }
    menu.separator().item(
        PopupMenuItem::new(t("library.look.reset")).on_click(|_, _, cx| {
            persist_ui(cx, |u| {
                u.library_column_order.clear();
                u.library_column_widths.clear();
                u.library_list_columns = Default::default();
            })
        }),
    )
}
#[derive(Clone)]
struct Column(usize);
pub(super) fn header_cell(i: usize, key: &'static str, w: f32, label: AnyElement) -> AnyElement {
    div()
        .id(("library-column", i))
        .flex_none()
        .w(rems(w))
        .child(label)
        .on_drag(Column(i), |_, _, _, cx| cx.new(|_| Empty))
        .on_drop(move |src: &Column, _, cx| {
            let from = src.0;
            persist_ui(cx, move |u| {
                let mut cols = order(&u.library_column_order).to_vec();
                if let (Some(a), Some(b)) = (
                    cols.iter().position(|x| *x == from),
                    cols.iter().position(|x| *x == i),
                ) {
                    let v = cols.remove(a);
                    cols.insert(b, v);
                    u.library_column_order = cols;
                }
            });
        })
        .context_menu(move |mut menu, _, cx| {
            for (text, step) in [("−", -2), ("+", 2), ("←", -1), ("→", 1)] {
                menu = menu.item(PopupMenuItem::new(format!("{text}  {}", t(key))).on_click(
                    move |_, _, cx| {
                        persist_ui(cx, move |u| {
                            if step == 2 || step == -2 {
                                u.library_column_widths.resize(7, 0);
                                u.library_column_widths[i] = u.library_column_widths[i]
                                    .saturating_add(step)
                                    .clamp(-6, 24);
                            } else {
                                let mut cols = order(&u.library_column_order);
                                if let Some(a) = cols.iter().position(|x| *x == i) {
                                    cols.swap(a, a.saturating_add_signed(step as isize).min(6));
                                    u.library_column_order = cols.to_vec();
                                }
                            }
                        })
                    },
                ));
            }
            columns_menu(menu.separator(), cx)
        })
        .into_any_element()
}
impl LibraryView {
    pub(super) fn sticky_columns(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.layout != LibraryLayout::List {
            return None;
        }
        let ix = self
            .frame
            .items
            .iter()
            .position(|i| matches!(i, Item::ListHeader))?;
        let top = self.frame.sizes[..ix]
            .iter()
            .fold(px(0.), |y, s| y + s.height);
        let min = if self.frame.toolbar_in_list {
            self.toolbar.height
        } else {
            px(0.)
        };
        let offset = super::helpers::clamped_scroll_offset(
            self.scroll.offset().y,
            self.frame.content_height,
            self.scroll.bounds().size.height,
        );
        Some(
            div()
                .absolute()
                .left_0()
                .right_0()
                .top((top - offset).max(min))
                .child(self.render_list_header(cx))
                .into_any_element(),
        )
    }
}
#[cfg(test)]
#[path = "list_columns_tests.rs"]
mod tests;
