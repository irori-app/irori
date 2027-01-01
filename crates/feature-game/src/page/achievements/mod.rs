//! The achievements tab: a Big Picture-inspired summary with clickable rarity
//! tier filters (`Ultra rare / Rare / Uncommon / Common`), points and hardcore
//! counts, pill state filters (`All / Unlocked / Locked`), spoiler-safe search
//! and sort, hidden achievement reveal, and a virtualized list of rounded
//! achievement cards grouped by store set when present.

mod model;
mod render;
mod rows;
#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::{ActiveTheme as _, VirtualListScrollHandle};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    InteractiveElement as _, IntoElement, ParentElement, Pixels, Size, Styled, div, px, rems, size,
};
use irori_core::Achievement;
use irori_core::achievement_sets::{SetProgress, sets};

pub use model::{
    AchievementFilter, AchievementSort, ListView, RarityTier, Row, Summary, latest_unlocked,
    next_up_achievement, rows,
};
#[cfg(test)]
pub(super) use model::{arrange, arrange_view};

/// Height of one rounded achievement card row (including vertical gap), in rems.
pub(super) const ROW_REMS: f32 = 4.75;
/// Height of a set's heading row, in rems.
pub(super) const SET_REMS: f32 = 3.1;
/// Rows visible before the list scrolls on its own.
pub(super) const VISIBLE_ROWS: usize = 8;

/// What the rows were arranged for: the view, the list, the rem size and
/// the hidden achievements revealed (a search may find them then).
type RowsKey = (ListView, usize, Pixels, (bool, usize));

/// Arranged rows and their measurements, rebuilt only when the list, the
/// view, the revealed achievements or the rem size change.
pub(crate) struct RowsCache {
    key: Option<RowsKey>,
    pub(super) sets: Rc<Vec<SetProgress>>,
    pub(super) rows: Rc<Vec<Row>>,
    pub(super) sizes: Rc<Vec<Size<Pixels>>>,
    /// Height of the rows shown before the list scrolls, in rems.
    pub(super) visible_rems: f32,
    pub(super) scroll: VirtualListScrollHandle,
}

impl Default for RowsCache {
    fn default() -> Self {
        Self {
            key: None,
            sets: Rc::default(),
            rows: Rc::default(),
            sizes: Rc::default(),
            visible_rems: 0.0,
            scroll: VirtualListScrollHandle::new(),
        }
    }
}

impl RowsCache {
    pub(super) fn sync(
        &mut self,
        list: &Arc<Vec<Achievement>>,
        view: &ListView,
        reveal: &Reveal,
        rem: Pixels,
    ) {
        let key = (
            view.clone(),
            Arc::as_ptr(list) as usize,
            rem,
            (reveal.all, reveal.ids.len()),
        );
        if self.key.as_ref() == Some(&key) {
            return;
        }
        let view_changed = self.key.as_ref().is_some_and(|k| k.0 != *view);
        let list_changed = self.key.as_ref().is_none_or(|k| k.1 != key.1);
        if list_changed {
            self.sets = Rc::new(sets(list));
        }
        let built = rows(list, view, &self.sets, |a| reveal.shows(a));
        let height = |row: &Row| match row {
            Row::Set(_) => SET_REMS,
            Row::Item(_) => ROW_REMS,
        };
        self.visible_rems = built.iter().take(VISIBLE_ROWS).map(height).sum();
        self.sizes = Rc::new(
            built
                .iter()
                .map(|r| size(px(0.), rem * height(r)))
                .collect(),
        );
        self.rows = Rc::new(built);
        self.key = Some(key);
        if view_changed {
            self.scroll.scroll_to_item(0, gpui_kit::ScrollStrategy::Top);
        }
    }
}

/// Which hidden achievements the user chose to see.
#[derive(Debug, Default)]
pub(crate) struct Reveal {
    pub all: bool,
    pub ids: HashSet<String>,
}

impl Reveal {
    pub(super) fn shows(&self, a: &Achievement) -> bool {
        a.visible || a.is_unlocked() || self.all || self.ids.contains(&a.id)
    }
}

/// Frame holding the virtualized achievement rows. When the list overflows its
/// viewport (`scrollable`), stop wheel events from bubbling up to the outer
/// `game-page-scroll` container so scrolling achievements does not scroll the
/// entire game page with it.
pub(super) fn achievement_list_frame(
    list_rems: f32,
    scrollable: bool,
    rows: impl IntoElement,
    cx: &gpui_kit::App,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let _ = cx.theme();
    div()
        .id("achievement-list")
        .w_full()
        .h(rems(list_rems))
        .overflow_hidden()
        .when(scrollable, |d| {
            d.on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        })
        .child(rows)
}

impl super::GamePage {
    pub(crate) fn has_achievements(&self) -> bool {
        self.achievements.ready().is_some_and(|a| !a.is_empty())
    }

    pub(super) fn refresh_achievement_answer(
        &mut self,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        let b = irori_ui::backend(cx);
        if let Some(list) = b.published_achievements(&self.id, &b.settings.app().ui_language) {
            self.achievement_request = self.achievement_request.wrapping_add(1);
            self.accept_achievements(crate::load::Load::Ready(list));
        } else {
            self.load_achievements(window, cx);
        }
    }

    pub(super) fn load_achievements(
        &mut self,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        self.achievement_request = self.achievement_request.wrapping_add(1);
        let request = self.achievement_request;
        let b = irori_ui::backend(cx);
        // Added games have achievements only in their files.
        if self.id.runner == irori_core::Runner::Sideload && !b.settings.app().file_achievements {
            self.accept_achievements(crate::load::Load::Idle);
            return;
        }
        if !matches!(self.achievements, crate::load::Load::Ready(_)) {
            self.achievements = crate::load::Load::Loading;
        }
        let (id, language) = (self.id.clone(), b.settings.app().ui_language.clone());
        let task = irori_ui::run(cx, async move {
            if b.store(&id.runner).is_none() {
                return Err(crate::i18n::store_unavailable(id.runner));
            }
            b.achievements(&id, &language).await
        });
        self.spawn_task(
            task,
            move |this, result, _, _| {
                if request != this.achievement_request
                    || (result.is_err() && this.achievements.ready().is_some())
                {
                    return;
                }
                this.accept_achievements(crate::load::Load::from_result(result));
            },
            window,
            cx,
        );
    }

    fn accept_achievements(
        &mut self,
        value: crate::load::Load<std::sync::Arc<Vec<irori_core::Achievement>>>,
    ) {
        // Count once per response. Partial results have no known denominator.
        self.badge_progress = value.ready().filter(|a| !a.is_empty()).map(|items| {
            let total = (!irori_core::Achievement::partial_list(items)).then_some(items.len());
            (items.iter().filter(|a| a.is_unlocked()).count(), total)
        });
        self.achievements = value;
        if !self.has_achievements() {
            if self.tab == super::InfoTab::Achievements {
                self.tab = super::InfoTab::About;
            }
            if self.pending_tab == Some(super::InfoTab::Achievements) {
                self.pending_tab = None;
            }
        }
    }
}
